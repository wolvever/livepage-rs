import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';

test('prepared bindings load only the parsers needed by the current module',async()=>{
  const require=createRequire(import.meta.url);
  const loaded=id=>Boolean(require.cache[require.resolve(id)]);
  const {bindings,vueComponents}=await import('../scripts/bindings.mjs');
  const files={
    'src/main.ts':'console.log(1)',
    'src/App.tsx':'export default function App(){return <h1>Hello</h1>}',
    'src/Panel.vue':'<script setup>const n=1</script><template><h1>Hello</h1></template>'
  };
  const packages=[];
  const project=id=>{
    packages.push(id);
    return {version:id.startsWith('react/')?'18':'3'};
  };
  const hooks=bindings(resolve(),files,project);
  vueComponents(resolve(),files);
  hooks.load(resolve('src/main.ts'));
  assert.equal(loaded('@babel/parser'),false);
  assert.match(hooks.load(resolve('src/App.tsx')).code,/livepage:react/);
  assert.equal(loaded('@vue/compiler-sfc'),false);
  assert.deepEqual(packages,['react/package.json']);
  assert.match(hooks.load(resolve('src/Panel.vue')).code,/livepage:vue/);
  assert.equal(loaded('@vue/compiler-sfc'),true);
});

test('Vue bindings reuse a loaded project compiler only at the pinned version',async t=>{
  const {mkdtempSync,mkdirSync,writeFileSync,rmSync}=await import('node:fs');
  const {tmpdir}=await import('node:os');
  const {bindings,vueComponents}=await import('../scripts/bindings.mjs');
  const require=createRequire(import.meta.url);
  const root=mkdtempSync(resolve(tmpdir(),'lp-compiler-'));
  t.after(()=>rmSync(root,{recursive:true,force:true}));
  const entry=resolve(root,'node_modules/vue/compiler-sfc.js');
  mkdirSync(resolve(root,'node_modules/vue'),{recursive:true});
  writeFileSync(entry,'module.exports={}');
  const project=require(entry);
  const compiler=require('@vue/compiler-sfc');
  let parsed=0;
  Object.assign(project,compiler,{parse(...args){parsed++;return compiler.parse(...args)}});
  const files={'src/App.vue':'<script setup>const n=1</script><template><h1>Hello</h1></template>'};
  const id=resolve(root,'src/App.vue');
  const load=()=>bindings(root,files,()=>({version:'3'})).load(id);
  assert.match(load().code,/livepage:vue/);
  const post=vueComponents(root,files).transform('export default {}',id);
  assert.match(post.code,/__LpVue/);
  assert.equal(parsed,2);
  project.version='3.0.0';
  assert.match(load().code,/livepage:vue/);
  assert.equal(parsed,2);
});

test('large Vite previews separate static dependencies and leave lazy imports alone',async()=>{
  const {bindings}=await import('../scripts/bindings.mjs');
  const files={'index.html':'<div id="root"></div>'};
  for(let n=0;n<16;n++)files['src/components/ui/Control'+n+'.tsx']='export default ()=>null';
  const project=id=>({version:id==='vite/package.json'?'8.3.8':'18.3.1'});
  const hooks=bindings(resolve(),files,project);
  const groups=hooks.config({}).build.rolldownOptions.output.codeSplitting.groups;
  const entry='/app/index.html', math='/app/node_modules/katex/dist/katex.mjs';
  const markdown='/app/node_modules/streamdown/index.js',lazy='/app/node_modules/@sentry/react/index.js';
  hooks.buildEnd.call({meta:{rolldownVersion:'1.2.19'},getModuleIds:()=>[entry,markdown,math,lazy],
    getModuleInfo:id=>({importedIds:id===entry?[markdown]:id===markdown?[math]:[]})});
  const group=id=>groups.find(g=>g.test(id))?.name;
  assert.equal(group(entry),'lp-start');
  assert.ok(group(math)&&group(markdown));
  assert.notEqual(group(math),group(markdown));
  assert.notEqual(group(entry),group(markdown));
  assert.equal(group(lazy),undefined);
  const custom=bindings(resolve(),files,project);
  assert.equal(custom.config({build:{rollupOptions:{output:{}}}}).build.rolldownOptions,undefined);
});
