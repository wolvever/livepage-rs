import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFile,execFileSync,spawnSync} from 'node:child_process';
import {promisify} from 'node:util';
import {cp,mkdir,mkdtemp,readFile,readdir,realpath,rm,writeFile,symlink} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {setTimeout as delay} from 'node:timers/promises';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
async function fixture(t){
  const dir=await mkdtemp(join(tmpdir(),'lp-shared-'));
  const env={...process.env,LIVEPAGE_VITE_WARM:'0',LIVEPAGE_BROWSER_WARM:'0',PATH:dir+':'+process.env.PATH};
  delete env.LIVEPAGE_STORE;
  const options={cwd:dir,env,encoding:'utf8',stdio:'pipe',timeout:30000};
  const run=(...args)=>JSON.parse(execFileSync(bin,[...args,'--json'],options));
  t.after(async()=>{
    spawnSync(bin,['stop','app'],options);
    spawnSync(bin,['stop','other'],options);
    await rm(dir,{recursive:true,force:true,maxRetries:5});
  });
  return {dir,run,options};
}

for(const manager of ['npm','pnpm'])test(manager+' caches an install once for concurrent checkouts and rejects stale input',async t=>{
  const {dir,run,options}=await fixture(t);
  const lock=manager==='npm'?'package-lock.json':'pnpm-lock.yaml';
  await writeFile(join(dir,manager),`#!/bin/sh
if [ "$1" = "--version" ]; then echo 1.0.0; exit; fi
echo "$@" >> "${dir}/installs"
mkdir -p node_modules/a
echo 'shared' > node_modules/a/index.js
`,{mode:0o755});
  for(const name of ['x','y','z']){
    const root=join(dir,name);
    await mkdir(root);
    await writeFile(join(root,'package.json'),'{"dependencies":{"a":"1.0.0"}}');
    await writeFile(join(root,lock),name==='z'?'next':'first');
    await writeFile(join(root,'index.html'),'<h1>Ready</h1>');
  }
  const cache=async name=>JSON.parse((await promisify(execFile)(bin,['cache',name,'--deps','shared','--json'],options)).stdout);
  const pair=await Promise.all(['x','y'].map(cache));
  assert.deepEqual(pair.map(r=>r.dependencies.hit).sort(),[false,true]);
  const target=name=>realpath(join(dir,name,'node_modules/a'));
  assert.equal(await target('x'),await target('y'));
  run('dev','--template','x','app','-d');
  assert.equal(await target('app'),await target('x'));
  assert.equal((await cache('app')).dependencies.hit,true);
  assert.equal((await cache('x')).dependencies.hit,true);
  assert.equal((await cache('z')).dependencies.hit,false);
  assert.notEqual(await target('x'),await target('z'));
  const calls=(await readFile(join(dir,'installs'),'utf8')).trim().split('\n');
  assert.equal(calls.length,2);
  assert.match(calls[0],manager==='npm'?/^ci /:/--frozen-lockfile/);
  await writeFile(join(dir,'x',lock),'next');
  assert.throws(()=>run('cache','x','--deps','shared'));
  assert.equal(await target('x'),await target('y'));
});

for(const manager of ['npm','pnpm'])test(manager+' resolves a stale lock in private staging and reuses it',async t=>{
  const {dir,options}=await fixture(t);
  const npm=manager==='npm',lock=npm?'package-lock.json':'pnpm-lock.yaml';
  const mismatch=npm?'npm error code EUSAGE\\nnpm error npm ci can only install packages when your package.json and package-lock.json or npm-shrinkwrap.json are in sync.':'ERR_PNPM_OUTDATED_LOCKFILE Cannot install with "frozen-lockfile" because pnpm-lock.yaml is not up to date with package.json';
  await writeFile(join(dir,manager),`#!/bin/sh
if [ "$1" = "--version" ]; then echo 10; exit; fi
echo "$@" >> "${dir}/installs"
test "$npm_config_ignore_scripts" = true || exit 5
${npm?'':'test -f pnpm-workspace.yaml || exit 6'}
if [ "$1" = ci ] || [ "$2" = --frozen-lockfile ]; then
  echo partial > tmp
  printf '%b\\n' '${mismatch}' ${npm?'>&2':''}
  exit 1
fi
test ! -e tmp || exit 7
echo resolved > ${lock}
mkdir -p node_modules/demo
`,{mode:0o755});
  const manifest='{"dependencies":{"demo":"1.0.0"}}';
  for(const name of ['x','y']){
    const app=join(dir,name);
    await mkdir(app);
    await writeFile(join(app,'package.json'),manifest);
    await writeFile(join(app,lock),'original');
    if(!npm)await writeFile(join(app,'pnpm-workspace.yaml'),'packages: []');
    await writeFile(join(app,'index.html'),'<h1>Ready</h1>');
  }
  options.env.npm_config_ignore_scripts='true';
  const cache=name=>promisify(execFile)(bin,['cache',name,'--deps','shared','--json'],options);
  const pair=(await Promise.all(['x','y'].map(cache))).map(r=>JSON.parse(r.stdout).dependencies);
  assert.deepEqual(pair.map(r=>r.hit).sort(),[false,true]);
  assert.ok(pair.every(r=>r.reconciled && r.key===pair[0].key));
  for(const name of ['x','y']){
    assert.equal(await readFile(join(dir,name,lock),'utf8'),'original');
    assert.equal(await readFile(join(dir,name,'package.json'),'utf8'),manifest);
  }
  const result=execFileSync(bin,['cache','x','--deps','shared'],options);
  assert.match(result,/out of sync/);
  const calls=(await readFile(join(dir,'installs'),'utf8')).trim().split('\n');
  assert.equal(calls.length,2);
  assert.match(calls[0],npm?/^ci /:/--frozen-lockfile/);
  assert.match(calls[1],npm?/^install /:/--no-prefer-frozen-lockfile/);
});

test('install failures outside manifest drift never relax the lock',async t=>{
  const {dir,options}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(app);
  await writeFile(join(app,'package.json'),'{}');
  await writeFile(join(app,'index.html'),'<h1>Ready</h1>');
  for(const [manager,lock,error] of [
    ['npm','package-lock.json','npm error code EUSAGE: npm ci requires an existing lock'],
    ['pnpm','pnpm-lock.yaml','ERR_PNPM_TARBALL_INTEGRITY checksum mismatch']
  ]){
    await writeFile(join(app,lock),'original');
    await writeFile(join(dir,manager),`#!/bin/sh
if [ "$1" = "--version" ]; then echo 10; exit; fi
echo "$@" >> "${dir}/${manager}.log"
echo '${error}' >&2
exit 1
`,{mode:0o755});
    const r=spawnSync(bin,['cache','app','--deps','shared','--json'],options);
    assert.equal(r.status,1);
    assert.ok(JSON.parse(r.stdout).error.includes(error));
    assert.equal((await readFile(join(dir,manager+'.log'),'utf8')).trim().split('\n').length,1);
    await rm(join(app,lock));
  }
  assert.ok((await readdir(join(dir,'shared'))).every(n=>n.endsWith('.lock')));
  await assert.rejects(realpath(join(app,'node_modules')));
});

test('wait once per browser action without replaying earlier events',async t=>{
  const {dir,run}=await fixture(t);
  await mkdir(join(dir,'app'));
  await writeFile(join(dir,'app/index.html'),`<button onclick="this.textContent=++count;setTimeout(ready,120)">Open</button>
    <section></section><script>let count=0;function ready(){document.querySelector('section').innerHTML='<input aria-label="Name"><button onclick="document.querySelector(\\'output\\').textContent=count">Save</button><output></output>'}</script>`);
  run('dev','app','-d');
  const steps=[{click:'role:button=Open'},{fill:'role:textbox=Name',value:'New'},{click:'role:button=Save'}];
  const result=run('-C','app','preview','output','--steps',JSON.stringify(steps),'--expect','1','--wait','1500');
  assert.equal(result.completed,3);
  assert.equal(result.text,'1');
});

test('prepared React runs a new precompiled package import without a Vite server',async t=>{
  const {dir,run}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  const manifest={type:'module',livepage:{imports:{'react-dom':['flushSync']}}};
  await writeFile(join(app,'package.json'),JSON.stringify(manifest));
  await writeFile(join(app,'package-lock.json'),'{}');
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  await writeFile(join(app,'src/main.tsx'),"import {createRoot} from 'react-dom/client';import Page from './Page';createRoot(document.getElementById('root')).render(<Page/>);");
  const file=join(app,'src/Page.tsx');
  await writeFile(file,"export default function Page(){return <h1>Initial</h1>}");
  run('cache','app','--vite');
  const other=join(dir,'other');
  await cp(app,other,{recursive:true,verbatimSymlinks:true});
  run('cache','other','--vite');
  const sessions=run('dev','app','other','--vite','-d');
  assert.ok(sessions.every(s=>s.prepared));
  const check=(...args)=>run('-C','app','preview','h1','--sandbox',...args,'--wait','3000');
  assert.equal(check('--expect','Initial').engine,'vite');
  const journal=async root=>(await readdir(join(root,'.livepage'))).some(f=>f.endsWith('.sqlite-wal'));
  async function opened(root){
    for(let i=0;i<100;i++){
      if(await journal(root))return;
      await delay(20);
    }
    assert.fail('journal did not open for '+root);
  }
  await opened(app);
  assert.equal(await journal(other),false);
  await writeFile(file,"import {flushSync} from 'react-dom';export default function Page(){return <h1>{typeof flushSync}</h1>}");
  const first=check('--after','src/Page.tsx','--expect','function');
  assert.equal(first.engine,'vite');
  assert.equal(first.savedRevision,first.revision);
  assert.equal(check('--reload','--expect','function').text,'function');
  await writeFile(file,"import {flushSync as flush} from 'react-dom';export default function Page(){return <h1><em>{typeof flush} changed</em></h1>}");
  const updated=run('-C','app','preview','--sandbox','--role','emphasis','--after','src/Page.tsx','--expect','function changed');
  assert.equal(updated.engine,'vite');
  assert.equal(updated.text,'function changed');
  run('-C','other','preview','h1','--sandbox','--expect','Initial');
  await opened(other);
  await writeFile(file,"import {createPortal} from 'react-dom';export default function Page(){return <h1>{typeof createPortal} loaded</h1>}");
  assert.equal(check('--after','src/Page.tsx','--expect','function loaded').engine,'vite-dev');
});

test('failed installs stay private and do not replace a user install',async t=>{
  const {dir,options,run}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(app);
  await writeFile(join(app,'package.json'),'{}');
  await writeFile(join(app,'package-lock.json'),'{}');
  await writeFile(join(app,'index.html'),'<h1>Ready</h1>');
  await writeFile(join(app,'.npmrc'),'audit=false');
  await writeFile(join(dir,'npm'),`#!/bin/sh
if [ "$1" = "--version" ]; then echo 10; exit; fi
mkdir -p node_modules/demo
test -f "${dir}/success"
`,{mode:0o755});
  const args=['cache','app','--deps','shared'];
  assert.equal(spawnSync(bin,args,options).status,1);
  await assert.rejects(realpath(join(app,'node_modules')));
  assert.ok((await readdir(join(dir,'shared'))).every(n=>n.endsWith('.lock')));
  await writeFile(join(dir,'success'),'');
  const {dependencies}=run(...args);
  assert.equal(dependencies.hit,false);
  assert.deepEqual(await readdir(join(dir,'shared',dependencies.key)),['node_modules']);
  await writeFile(join(app,'.npmrc'),'audit=true');
  assert.throws(()=>run(...args));
  await rm(join(app,'node_modules'),{recursive:true});
  await mkdir(join(app,'node_modules'));
  await writeFile(join(app,'node_modules','local'),'keep');
  assert.throws(()=>run(...args));
  assert.equal(await readFile(join(app,'node_modules','local'),'utf8'),'keep');
});

test('prepared React discovers UI imports and keeps new helpers and CSS live',async t=>{
  const {dir,run}=await fixture(t);
  const root=join(dir,'app');
  const put=(name,text)=>writeFile(join(root,'src',name),text);
  await mkdir(join(root,'src/components/ui'),{recursive:true});
  await symlink(resolve('node_modules'),join(root,'node_modules'));
  await writeFile(join(root,'package.json'),'{"type":"module","dependencies":{"scheduler":"*"}}');
  await writeFile(join(root,'package-lock.json'),'{}');
  await writeFile(join(root,'index.html'),'<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  await writeFile(join(root,'vite.config.js'),"import path from 'node:path';export default {resolve:{alias:{'@':path.resolve('src')}}}");
  await put('main.tsx',"import {createRoot} from 'react-dom/client';import Page from './Page';createRoot(document.getElementById('root')).render(<Page/>);");
  await put('Page.tsx',"export default function Page(){return <h1>Initial</h1>}");
  await put('components/ui/title.tsx',"export {unstable_NormalPriority} from 'scheduler';export const Title=({children})=><h1 className='title'>{children}</h1>");
  run('cache','app','--vite');
  run('dev','app','--vite','-d');
  const check=(file,expect,...args)=>run('-C','app','preview','--sandbox','h1','--after','src/'+file,'--expect',expect,'--wait','4000',...args);
  await put('data.ts',"export const caption:string='Page';");
  assert.equal(check('data.ts','Initial').engine,'vite');
  await put('count.ts',"import {useState} from 'react';export function useCount(){return useState(4)[0]}");
  await put('page.css','.title {color: rgb(1, 2, 3)}');
  const page="import {unstable_NormalPriority} from 'scheduler';import {Title} from '@/components/ui/title';import {caption} from '@/data';import {useCount} from './count';import './page.css';export default function Page(){return <><Title>{unstable_NormalPriority>0&&caption} {useCount()}</Title><input id='note' placeholder='Type'/></>}";
  await put('Page.tsx',page);
  const first=check('Page.tsx','Page 4');
  assert.equal(first.engine,'vite');
  assert.equal(first.savedRevision,first.revision);
  assert.equal(first.style.color,'rgb(1, 2, 3)');
  run('-C','app','preview','--steps','[{"fill":"#note","value":"unsaved"}]');
  await put('page.css','.title {color: rgb(4, 5, 6)}');
  const styled=check('page.css','Page 4');
  assert.equal(styled.engine,'vite');
  assert.equal(styled.style.color,'rgb(4, 5, 6)');
  assert.equal(run('-C','app','preview','--sandbox','#note:not(:placeholder-shown)').matches,1);
  await put('data.ts',"export const caption:string='New';");
  assert.equal(check('data.ts','New 4').engine,'vite');
  assert.equal(check('data.ts','New 4','--reload').style.color,'rgb(4, 5, 6)');
  await put('more.css',".title{color:green}");
  await put('page.css',"@import './more.css';");
  assert.equal(check('page.css','New 4').engine,'vite-dev');
});

test('unused broken UI dependencies do not prevent preparing a working page',async t=>{
  const {dir,run}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(join(app,'src/components/ui'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  await writeFile(join(app,'package.json'),'{"type":"module"}');
  await writeFile(join(app,'package-lock.json'),'{}');
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  await writeFile(join(app,'src/main.tsx'),"import {createRoot} from 'react-dom/client';import Page from './Page';createRoot(document.getElementById('root')).render(<Page/>);");
  await writeFile(join(app,'src/Page.tsx'),"export default function Page(){return <h1>Working</h1>}");
  await writeFile(join(app,'src/components/ui/unused.tsx'),"export {Missing} from './does-not-exist'");
  assert.equal(run('cache','app','--vite').vendor,'vite');
  assert.equal(run('cache','app','--vite').hit,true);
});

test('a plain stylesheet already in the React cache updates in place',async t=>{
  const {dir,run}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  await writeFile(join(app,'package.json'),'{"type":"module"}');
  await writeFile(join(app,'package-lock.json'),'{}');
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  await writeFile(join(app,'src/main.tsx'),"import {createRoot} from 'react-dom/client';import Page from './Page';import './card.css';createRoot(document.getElementById('root')).render(<Page/>);");
  await writeFile(join(app,'src/Page.tsx'),"export default function Page(){return <><input placeholder='type'/><h1>Card</h1></>}");
  const css=join(app,'src/card.css');
  await writeFile(css,'h1 { color: red; }');
  run('cache','app','--vite');
  run('dev','app','--vite','-d');
  const check=(...args)=>run('-C','app','preview','--sandbox','h1','--after','src/card.css','--expect','Card','--wait','4000',...args);
  assert.equal(check().style.color,'rgb(255, 0, 0)');
  run('-C','app','preview','--steps','[{"fill":"input","value":"unsaved"}]');
  for(const color of [15,30]){
    await writeFile(css,'h1 { color: rgb('+color+', 2, 3); }');
    const result=check();
    assert.equal(result.engine,'vite');
    assert.equal(result.style.color,'rgb('+color+', 2, 3)');
    assert.equal(run('-C','app','preview','--sandbox','input:not(:placeholder-shown)').matches,1);
  }
  assert.equal(check('--reload').style.color,'rgb(30, 2, 3)');
});

for(const gap of [18,85])test(`staggered helpers, CSS and their importer form one durable revision with ${gap} ms gaps`,async t=>{
  const {dir,run}=await fixture(t);
  const root=join(dir,'app');
  const put=(name,text)=>writeFile(join(root,'src',name),text);
  await mkdir(join(root,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(root,'node_modules'));
  await writeFile(join(root,'package.json'),'{"type":"module"}');
  await writeFile(join(root,'package-lock.json'),'{}');
  await writeFile(join(root,'index.html'),'<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  await put('main.tsx',"import {createRoot} from 'react-dom/client';import Page from './Page';createRoot(document.getElementById('root')).render(<Page/>);");
  const original='export default function Page(){return <h1>Before</h1>}';
  await put('Page.tsx',original);
  run('cache','app','--vite');
  const [session]=run('dev','app','--vite','-d');
  const check=()=>run('-C','app','preview','--sandbox','h1','--after','src/Page.tsx','--expect','Notes 7','--wait','4000');
  await put('title.ts',"export const title='Notes';");
  await delay(gap);
  await put('count.ts','export const count=7;');
  await delay(gap);
  await put('page.css','h1 {color:rgb(1, 2, 3)}');
  await delay(gap);
  await put('Page.tsx',"import {title} from './title';import {count} from './count';import './page.css';export default function Page(){return <h1>{title} {count}</h1>}");
  const result=check();
  assert.equal(result.engine,'vite');
  assert.equal(result.style.color,'rgb(1, 2, 3)');
  assert.equal(result.savedRevision,1);
  assert.equal(result.revision,1);
  process.kill(session.pid,'SIGKILL');
  for(let i=0;i<100;i++){
    try{process.kill(session.pid,0)}catch{break}
    await delay(10);
  }
  run('dev','app','--vite','-d');
  const {rpc}=await import('./http.mjs');
  const restarted=JSON.parse(await readFile(join(root,'.livepage/session.json'),'utf8'));
  assert.equal((await rpc(restarted,'preview')).savedRevision,1);
  await rpc(restarted,'DELETE editor/draft',{base:1,revision:0});
  assert.equal(await readFile(join(root,'src/Page.tsx'),'utf8'),original);
  for(const name of ['title.ts','count.ts','page.css'])
    await assert.rejects(readFile(join(root,'src',name)),{code:'ENOENT'});
});

for(const [kind,config,expr] of [
  ['define','define:{MULTIPLIER:7}','MULTIPLIER'],
  ['transform',`plugins:[{name:'number',transform(code,id){if(id.endsWith('Page.tsx'))return code.replace('RATE','7')}}]`,'RATE']
])test('prepared React edits retain Vite '+kind,async t=>{
  const {dir,run}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  await writeFile(join(app,'package.json'),'{"type":"module"}');
  await writeFile(join(app,'package-lock.json'),'{}');
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  await writeFile(join(app,'vite.config.mjs'),'export default {'+config+'}');
  await writeFile(join(app,'src/main.tsx'),"import {createRoot} from 'react-dom/client';import Page from './Page';createRoot(document.getElementById('root')).render(<Page/>);");
  const file=join(app,'src/Page.tsx');
  const source=n=>'export default function Page(){return <h1>Cost {'+expr+'*'+n+'}</h1>}';
  await writeFile(file,source(2));
  run('cache','app','--vite');
  assert.equal(run('dev','app','--vite','-d')[0].prepared,true);
  const cost=n=>run('-C','app','preview','--sandbox','h1','--after','src/Page.tsx','--expect','Cost '+n,'--wait','5000');
  assert.equal(cost(14).text,'Cost 14');
  await writeFile(file,source(3));
  assert.equal(cost(21).text,'Cost 21');
  assert.equal(run('-C','app','preview').engine,'vite');
});

test('prepared React hydrates the original server node before attaching live text',async t=>{
  const {dir,run}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  await writeFile(join(app,'package.json'),'{"type":"module"}');
  await writeFile(join(app,'package-lock.json'),'{}');
  await writeFile(join(app,'index.html'),'<div id="root"><button>Begin</button></div><script type="module" src="/src/main.tsx"></script>');
  await writeFile(join(app,'src/main.tsx'),`import {hydrateRoot} from 'react-dom/client';import Page from './Page';
    const root=document.getElementById('root');
    window.original=root.firstChild;
    hydrateRoot(root,<Page/>);`);
  await writeFile(join(app,'src/Page.tsx'),`export default function Page(){
    return <button onClick={e=>e.currentTarget.textContent=e.currentTarget===window.original?'Hydrated':'Replaced'}>Begin</button>
  }`);
  run('cache','app','--vite');
  assert.equal(run('dev','app','--vite','-d')[0].prepared,true);
  const result=run('-C','app','preview','--sandbox','button','--steps','[{"click":"button"}]','--wait','3000');
  assert.equal(result.text,'Hydrated');
});

test('prepared Vue logic edits retain imported values and fall back for a new dependency',async t=>{
  const {dir,run}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  await writeFile(join(app,'package.json'),'{"type":"module"}');
  await writeFile(join(app,'package-lock.json'),'{}');
  await writeFile(join(app,'index.html'),'<div id="app"></div><script type="module" src="/src/main.ts"></script>');
  await writeFile(join(app,'vite.config.mjs'),"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}");
  await writeFile(join(app,'src/main.ts'),"import {createApp} from 'vue';import Page from './Page.vue';createApp(Page).mount('#app');");
  for(const [name,price] of [['base',3],['other',7]])
    await writeFile(join(app,'src',name+'.ts'),'export const price='+price);
  const file=join(app,'src/Page.vue');
  const source=(n,name='base')=>`<script setup lang="ts">
    import {ref} from 'vue';import {price} from './${name}';
    const units=ref(${n})
    </script><template><h1>Cost {{price*units}}</h1></template>`;
  await writeFile(file,source(2));
  run('cache','app','--vite');
  assert.equal(run('dev','app','--vite','-d')[0].prepared,true);
  const check=(value,...extra)=>run('-C','app','preview','--sandbox','h1','--after','src/Page.vue','--expect','Cost '+value,'--wait','5000',...extra);
  assert.equal(check(6).text,'Cost 6');
  for(const n of [3,4]){
    await writeFile(file,source(n));
    assert.equal(check(n*3).text,'Cost '+n*3);
    assert.equal(run('-C','app','preview').engine,'vite');
  }
  assert.equal(check(12,'--reload').text,'Cost 12');
  await writeFile(file,source(4,'other'));
  assert.equal(check(28).text,'Cost 28');
  assert.equal(run('-C','app','preview').engine,'vite-dev');
});

test('prepared Vue keeps a lazy dependency and CSS module, then resolves a different import through Vite',async t=>{
  const {dir,run}=await fixture(t);
  const app=join(dir,'app');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  const put=(name,text)=>writeFile(join(app,name),text);
  await put('package.json','{"type":"module"}');
  await put('package-lock.json','{}');
  await put('index.html','<div id="app"></div><script type="module" src="/src/main.ts"></script>');
  await put('vite.config.mjs',"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}");
  await put('src/main.ts',"import {createApp} from 'vue';import Page from './Page.vue';createApp(Page).mount('#app');");
  await put('src/level.ts','export default 6');
  await put('src/extra.ts','export default 20');
  const page=(factor,file='level')=>put('src/Page.vue',`<script setup lang="ts">
    import {ref,onMounted} from 'vue';
    const score=ref(0);
    onMounted(async()=>{score.value=(await import('./${file}')).default * ${factor}})
  </script><template><h1 :class="$style.level">Score {{score}}</h1></template>
  <style module>.level{color:#0c2238}</style>`);
  await page(2);
  run('cache','app','--vite');
  assert.equal(run('dev','app','--vite','-d')[0].prepared,true);
  const check=(value,engine)=>{
    const result=run('-C','app','preview','--sandbox','h1','--after','src/Page.vue','--expect','Score '+value,'--wait','5000');
    assert.equal(result.text,'Score '+value);
    assert.equal(result.style.color,'rgb(12, 34, 56)');
    assert.equal(run('-C','app','preview').engine,engine);
  };
  check(12,'vite');
  await page(3);
  check(18,'vite');
  await page(3,'extra');
  check(60,'vite-dev');
});

test('optional precompilation keeps named imports tree-shakable',async t=>{
  const {catalog}=await import('../scripts/precompile.mjs');
  const dir=await mkdtemp(join(tmpdir(),'lp-optional-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
  for(const name of ['lucide-react','date-fns'])await mkdir(join(dir,'node_modules',name),{recursive:true});
  const manifest=JSON.stringify({dependencies:{'lucide-react':'*','date-fns':'*'}});
  assert.equal(catalog(dir,{'src/routes.ts':'import(`./pages/${name}.ts`)'}),null);
  const code=src=>catalog(dir,{'package.json':manifest,'src/App.tsx':src}).code();
  assert.match(await code('export default ()=>null'),/import\("lucide-react"\)/);
  const initial=await code("import {Pencil as Edit} from 'lucide-react';export default ()=> <Edit/>");
  assert.doesNotMatch(initial,/import\("lucide-react"\)/);
  assert.match(initial,/import\("date-fns"\)/);
  for(const name of ['react-router','react-router-dom']){
    await mkdir(join(dir,'node_modules',name),{recursive:true});
    const modules=catalog(dir,{
      'package.json':JSON.stringify({dependencies:{[name]:'*'}}),
      'src/components/common/Guard.tsx':"import {Navigate} from '"+name+"';export default ()=> <Navigate/>"
    });
    const loaders=await modules.code();
    assert.ok(loaders.includes('import("/src/components/common/Guard.tsx")'));
    assert.ok(!loaders.includes('import("'+name+'")'));
  }
});

test('glob projects get an edit index without adding source files or optional imports',async t=>{
  const {catalog}=await import('../scripts/precompile.mjs');
  const dir=await mkdtemp(join(tmpdir(),'lp-globs-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
  await mkdir(join(dir,'src'));
  const index=catalog(dir,{
    'src/menu.ts':"export const pages=import.meta.glob('./pages/**/*.ts')",
    'src/components/ui/Panel.tsx':'export default ()=>null',
    'src/index.css':'@tailwind utilities'
  });
  index.configure({resolve:{alias:[{find:'@',replacement:join(dir,'src')}]}});
  assert.deepEqual(await readdir(join(dir,'src')),[]);
  assert.doesNotMatch(await index.code(),/import\(/);
  let received;
  index.emit({emitFile:file=>received=JSON.parse(file.source)});
  assert.deepEqual(received,{alias:true,tailwind:true,modules:[]});
});

test('automatic Lucide imports use its single-file distribution only when unused',async t=>{
  const {catalog}=await import('../scripts/precompile.mjs');
  const dir=await mkdtemp(join(tmpdir(),'lp-icons-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
  const dist=join(dir,'node_modules/lucide-react/dist');
  await mkdir(join(dist,'cjs'),{recursive:true});
  const entry=join(dist,'esm/lucide-react.mjs');
  const code=(src='',id=entry,livepage)=>catalog(dir,{
    'package.json':JSON.stringify({dependencies:{'lucide-react':'*'},livepage}),
    'src/App.tsx':src
  }).code({resolve:async()=>({id})});
  assert.match(await code(),/import\("lucide-react"\)/);
  await writeFile(join(dist,'cjs/lucide-react.js'),'exports.Pencil=1');
  assert.match(await code(),/dist\/cjs\/lucide-react\.js/);
  assert.match(await code('',join(dir,'alias.mjs')),/import\("lucide-react"\)/);
  assert.match(await code("import * as icons from 'lucide-react'"),/import\("lucide-react"\)/);
  assert.doesNotMatch(await code('',entry,{imports:{'lucide-react':['Pencil']}}),/lucide-react/);
});
