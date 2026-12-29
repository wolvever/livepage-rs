import assert from 'node:assert/strict';
import test from 'node:test';

// Each tool worker owns one graph. Use a new module instance for each test
// and pass the complete source tree on every call, including unchanged files.
let serial=0;
const worker=()=>import(`../scripts/site.mjs?worker=${++serial}`);
async function project(t,entry,sources){
  let site=await worker();
  t.after(async()=>{await site.closeBuilder()});
  let files={
    'package.json':'{"type":"module"}',
    'index.html':`<div id="app"></div><script type="module" src="/src/${entry}"></script>`,
    ...sources
  };
  const restart=Symbol('restart');
  const build=()=>site.buildSite(files,'./',false,[],false,'owner',restart);
  async function edit(changes={},recover=false){
    files={...files,...changes};
    let result=await build();
    // A syntax error can discard the graph and request a fresh tool worker.
    if(recover&&result===restart){
      await site.closeBuilder();
      site=await worker();
      result=await build();
    }
    assert.notEqual(result,restart,'unexpected worker restart');
    assert.ok(site.hasBuilder(),'expected a retained production builder');
    return result;
  }
  async function compareClean(output){
    await site.closeBuilder();
    assert.equal(site.hasBuilder(),false);
    const clean=await site.buildSite(files);
    assert.deepEqual(Object.keys(output).sort(),Object.keys(clean).sort());
    for(const name in clean)assert.ok(output[name]===clean[name],'different production bytes in '+name);
  }
  return {edit,compareClean};
}
const text=output=>Object.values(output).join('\n');

test('Vite rebuild replaces lazy JS and CSS assets after an import change',async t=>{
  const main=id=>`import('./${id}.js').then(m=>document.title=m.default)`;
  const {edit,compareClean}=await project(t,'main.js',{
    'src/main.js':main('first'),
    'src/first.js':"import './first.css';export default 'first-screen'",
    'src/first.css':'.first-layout{display:flex}',
    'src/second.js':"import './second.css';export default 'second-screen'",
    'src/second.css':'.second-layout{display:grid}'
  });
  const first=await edit();
  assert.match(text(first),/first-screen/);
  assert.match(text(first),/first-layout/);
  const next=await edit({'src/main.js':main('second')});
  assert.match(text(next),/second-screen/);
  assert.match(text(next),/second-layout/);
  assert.doesNotMatch(text(next),/first-screen|first-layout/);
  for(const [name,body] of Object.entries(first)){
    if(/first-screen|first-layout/.test(body))assert.ok(!Object.hasOwn(next,name),'stale '+name);
  }
  assert.deepEqual(await edit(),next);
  await compareClean(next);
});

test('Vite React rebuild updates a TS dependency and a TSX component in one edit',async t=>{
  const card=label=>`import React from 'react';import {price} from './price';
    export default function Card(){return <p>${label} {price}</p>}`;
  const {edit,compareClean}=await project(t,'main.tsx',{
    'src/main.tsx':"import React from 'react';import {createRoot} from 'react-dom/client';import Card from './Card';createRoot(document.getElementById('app')).render(<Card/>)",
    'src/Card.tsx':card('Original-card'),
    'src/price.ts':"export const price:string='price-one'"
  });
  const initial=await edit();
  assert.match(text(initial),/Original-card/);
  assert.match(text(initial),/price-one/);
  const single=await edit({'src/price.ts':"export const price:string='price-two'"});
  assert.match(text(single),/price-two/);
  assert.doesNotMatch(text(single),/price-one/);
  const next=await edit({'src/Card.tsx':card('Edited-card'),'src/price.ts':"export const price:string='price-three'"});
  assert.match(text(next),/Edited-card/);
  assert.match(text(next),/price-three/);
  assert.doesNotMatch(text(next),/Original-card|price-two/);
  await compareClean(next);
});

test('Vite Vue rebuild keeps scoped CSS in sync across script and style edits',async t=>{
  const app=(title,tone)=>`<script setup lang="ts">const label:string='${title}'</script>
    <template><p class="lp-card">{{label}}</p></template>
    <style scoped>.lp-card{--tone:${tone}}</style>`;
  const {edit,compareClean}=await project(t,'main.ts',{
    'vite.config.mjs':"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}",
    'src/main.ts':"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#app')",
    'src/App.vue':app('label-one','tone-one')
  });
  function verify(output,title,tone){
    const sheets=Object.keys(output).filter(name=>name.endsWith('.css'));
    assert.equal(sheets.length,1);
    const css=output[sheets[0]];
    const id=css.match(/\.lp-card\[(data-v-[\da-f]+)\]/)?.[1];
    const js=Object.entries(output).filter(([name])=>name.endsWith('.js')).map(([,body])=>body).join('\n');
    assert.ok(id&&js.includes(id),'Vue and stylesheet scopes must match');
    assert.ok(js.includes(title)&&css.includes(tone));
  }
  const first=await edit();
  verify(first,'label-one','tone-one');
  const script=await edit({'src/App.vue':app('label-two','tone-one')});
  verify(script,'label-two','tone-one');
  assert.doesNotMatch(text(script),/label-one/);
  const style=await edit({'src/App.vue':app('label-two','tone-two')});
  verify(style,'label-two','tone-two');
  assert.doesNotMatch(text(style),/tone-one/);
  assert.deepEqual(await edit(),style);
  await compareClean(style);
});

test('Vite rejects invalid TypeScript and recovers without serving the last good build',async t=>{
  const {edit,compareClean}=await project(t,'main.ts',{
    'src/main.ts':"document.title='before-error'"
  });
  assert.match(text(await edit()),/before-error/);
  await assert.rejects(edit({'src/main.ts':'const broken: string = ;'}),/main\.ts|unexpected|syntax/i);
  const fixed=await edit({'src/main.ts':"document.title='after-repair'"},true);
  assert.match(text(fixed),/after-repair/);
  assert.doesNotMatch(text(fixed),/before-error/);
  await compareClean(fixed);
});

test('an output event cannot certify a partial or stale production rebuild',async()=>{
  const {productionGraph}=await import('../scripts/incremental.mjs');
  const {EventEmitter}=await import('node:events');
  const {resolve}=await import('node:path');
  const vite={version:'8.4.0',rolldownVersion:'1.3.4'};
  const root=resolve('.');
  const original={'src/a.js':'old','src/b.js':'old'};
  const graph=productionGraph(vite,root,original);
  const [inputs,assets]=graph.hooks;
  const options={rolldownOptions:{},write:false};
  const env={name:'client',config:{build:options}};
  const watcher=new EventEmitter();
  let closed=false,starts=0;
  watcher.close=async()=>{closed=true};
  const builder={async build(){
    starts++;
    assert.equal(options.watch.skipWrite,true);
    assert.equal(options.rolldownOptions.experimental.incrementalBuild,true);
    return watcher;
  }};
  async function publish(edits,observed,html){
    const task=graph.build(builder,env,edits,({output})=>({'index.html':output[0].source}));
    await new Promise(resolve=>setImmediate(resolve));
    watcher.emit('event',{code:'BUNDLE_START'});
    for(const [name,text]of Object.entries(observed))
      inputs.transform.handler(text,resolve(root,name));
    assets.generateBundle.handler({},[{source:html}]);
    watcher.emit('event',{code:'BUNDLE_END'});
    return task;
  }
  assert.equal((await publish(undefined,original,'initial'))['index.html'],'initial');
  const next={'src/a.js':'new a','src/b.js':'new b'};
  assert.equal((await publish(next,next,'new'))['index.html'],'new');
  assert.equal(await publish(original,{'src/a.js':'old','src/b.js':'new b'},'partial'),undefined);
  await graph.close();
  assert.equal(closed,true);
  assert.equal(starts,1);
  assert.equal(options.watch,undefined);
  assert.equal(options.rolldownOptions.experimental,undefined);
});

test('single input or output hooks stay in normal Vite production mode',async()=>{
  const {productionGraph}=await import('../scripts/incremental.mjs');
  const hook={name:'custom-output',generateBundle(){}};
  for(const options of [{plugins:hook},{output:{plugins:[hook]}},{plugins:Promise.resolve(hook)}]){
    const graph=productionGraph({version:'8.4.0',rolldownVersion:'1.3.4'},process.cwd(),{});
    const env={name:'client',config:{build:{rolldownOptions:options}}};
    await graph.build({build(){assert.fail('unexpected watch')}},env);
  }
});

test('a project watch setting cannot turn a single export into a watcher',async t=>{
  const {edit,compareClean}=await project(t,'main.js',{
    'src/main.js':"document.title='single-export'",
    'vite.config.mjs':"export default {build:{watch:{buildDelay:1000}}}"
  });
  const output=await edit();
  assert.match(text(output),/single-export/);
  await compareClean(output);
});

test('an idle worker advances only the exact saved delta of the previous export',async t=>{
  const site=await worker();
  t.after(()=>site.closeBuilder());
  const files={
    'package.json':'{"type":"module"}',
    'index.html':'<script type="module" src="/src/main.js"></script>',
    'src/main.js':"document.title='initial'"
  };
  const restart=Symbol();
  const build=(delta,incremental=true)=>site.buildSite(delta,'./',false,[],false,'local',restart,incremental);
  await build(files,false);
  assert.equal(site.canAdvance(),true);
  const saved={'src/main.js':"document.title='saved-edit'"};
  await site.advanceSite('other',saved);
  assert.equal(site.canAdvance(),true);
  await site.advanceSite('local',{'src/unknown.js':'new file'});
  assert.equal(site.canAdvance(),true);
  await site.advanceSite('local',saved);
  assert.equal(site.canAdvance(),false);
  const output=await build(saved);
  assert.match(text(output),/saved-edit/);
  assert.doesNotMatch(text(output),/initial/);
  await site.advanceSite('local',{'src/main.js':"document.title='later'"});
  assert.equal(await build({'src/main.js':"document.title='newest'"}),restart);
});

test('literal hooks advance, side effects and changed utility sets require an explicit export',async()=>{
  const pure={
    'vite.config.mjs':`export default {plugins:[{name:'rewrite',
      resolveId(path){if(path==='virtual:cost')return '\\0cost'},
      load(path){if(path==='\\0cost')return 'export default 6'},
      transform(source,path){if(path.endsWith('main.js'))return source.replace('AMOUNT','7')}
    }]}`,
    'postcss.config.mjs':`export default {plugins:[{postcssPlugin:'replace',
      Declaration(node){if(node.value==='red')node.value='green'}
    }]}`,
    'src/style.css':'p{color:red}'
  };
  const tailwind={
    'postcss.config.mjs':"import tw from 'tailwindcss';export default {plugins:[tw({content:['./src/main.js']})]}",
    'src/style.css':'@tailwind utilities;'
  };
  const custom={'vite.config.mjs':`export default {plugins:[{name:'custom',transform(code,id){
    if(id.endsWith('main.js'))return code.replace('AMOUNT',String(this.meta.watchMode))
  }}]}`};
  const dynamic={'postcss.config.mjs':`export default {plugins:[{postcssPlugin:'replace',
    Declaration(node){if(node.value==='red')node.value=process.env.COLOR}
  }]}`};
  for(const spec of [pure,tailwind,custom,dynamic]){
    const accepts=spec===pure||spec===tailwind;
    const site=await worker(), restart=Symbol();
    const code=version=>`import './style.css';${spec===pure?"import cost from 'virtual:cost';document.title=String(cost);":''}
      document.body.className="pl-4";document.title+='AMOUNT' + ${version}`;
    const files={'package.json':'{"type":"module"}','index.html':'<script type="module" src="/src/main.js"></script>',
      'src/main.js':code(1),'src/style.css':'',...spec};
    const build=(delta,incremental=true)=>site.buildSite(delta,'./',false,[],false,'local',restart,incremental);
    try{
      const initial=await build(files,false);
      assert.equal(site.canAdvance(),accepts);
      const delta={'src/main.js':code(2)};
      await site.advanceSite('local',delta);
      assert.equal(site.canAdvance(),false);
      const next=await build(delta);
      assert.equal(site.canAdvance(),accepts);
      if(spec===tailwind){
        assert.equal(await build({'src/style.css':'@tailwind base;'}),restart);
        const changed={'src/main.js':code(3).replace('pl-4','p-8')};
        await site.advanceSite('local',changed);
        assert.equal(site.canAdvance(),true);
        assert.equal(await build(changed),restart);
      }
      await site.closeBuilder();
      assert.deepEqual(initial,await site.buildSite(files));
      assert.deepEqual(next,await site.buildSite({...files,...delta}));
    }finally{await site.closeBuilder()}
  }
});

test('Tailwind graph checks exclude content outside the private checkout',async()=>{
  const {productionGraph}=await import('../scripts/incremental.mjs');
  const vite=await import('vite');
  const check=path=>productionGraph(vite,process.cwd(),{
    'postcss.config.mjs':"import tw from 'tailwindcss';export default {plugins:[tw({content:["+JSON.stringify(path)+"]})]}"
  });
  assert.ok(check('./src/**/*.{js,tsx}'));
  for(const path of ['../shared/*.ts','/tmp/shared/*.js','src/../../shared/*.ts','src/{..,ui}/**/*.js'])
    assert.equal(check(path),undefined,path);
});
