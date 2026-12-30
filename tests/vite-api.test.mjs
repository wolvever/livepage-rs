import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {createRequire} from 'node:module';
import {projectVite} from '../scripts/vite-api.mjs';

for(const [file,body] of [
  ['index.cjs','const api={build(){},createServer(){}}; module.exports=Object.assign({},api)'],
  ['index.mjs','export function build(){} export function createServer(){}']
])test('load project Vite server and build from '+file,async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-vite-'));
  t.after(()=>rm(root,{recursive:true,force:true}));
  const dir=join(root,'node_modules/vite');
  await mkdir(dir,{recursive:true});
  await writeFile(join(dir,'package.json'),JSON.stringify({main:file}));
  await writeFile(join(dir,file),body);
  const vite=await projectVite(createRequire(join(root,'package.json')));
  assert.equal(typeof vite.createServer,'function');
  assert.equal(typeof vite.build,'function');
});

import {externalMap,generatedAtBoot,sourceCache,warmGraph,profileHooks} from '../scripts/vite-warm.mjs';
import {snapshot} from '../scripts/snapshot.mjs';
import {readFile,access} from 'node:fs/promises';
test('warmup follows resolved imports once and respects its budget',async()=>{
  const graph={'/main':['/one','/two','/node_modules/foo'],'/one':['/main','/three'],'/two':['/four']};
  const visits=[];
  const env={async transformRequest(url){visits.push(url)},moduleGraph:{
    async getModuleByUrl(url){return {importedModules:(graph[url]??[]).map(url=>({url}))}}
  }};
  assert.equal(await warmGraph({environments:{client:env}},['/main'],3),3);
  assert.deepEqual(visits,['/main','/one','/two']);
});
test('memory reads use exact source ids, discard deletes and bypass queries',()=>{
  const {update,hook}=sourceCache('/app');
  update({'main.ts':'initial','image.png':'bytes','../bad.ts':'no'});
  assert.equal(hook.load('/app/main.ts'),'initial');
  assert.equal(hook.load('/app/main.ts?raw'),undefined);
  assert.equal(hook.load('/app/image.png'),undefined);
  assert.equal(hook.load('/bad.ts'),undefined);
  update({'main.ts':null});
  assert.equal(hook.load('/app/main.ts'),undefined);
});
test('hook profiling preserves context, order and async errors',async()=>{
  const ext={name:'custom',transform:{order:'post',handler(s){return this.prefix+s}},async load(){throw Error('failure')}};
  profileHooks({plugins:[ext]});
  assert.equal(ext.transform.order,'post');
  assert.equal(ext.transform.handler.call({prefix:'a'},'b'),'ab');
  await assert.rejects(ext.load(),/failure/);
});
test('leased snapshot replaces only the private files and clears generated outputs',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'lp-layers-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
  const layer=join(dir,'base'),slot=join(dir,'slot');
  await mkdir(layer);await mkdir(slot);
  await writeFile(join(layer,'entry.ts'),'base');
  await writeFile(join(layer,'old.ts'),'old');
  await writeFile(join(layer,'.livepage-layer'),'private');
  const original=process.cwd();
  for(const value of ['one','two']){
    await snapshot({'entry.ts':value,'old.ts':null},[],async (root,sync)=>{
      assert.equal(await readFile(join(root,'entry.ts'),'utf8'),value);
      await assert.rejects(access(join(root,'old.ts')));
      await assert.rejects(access(join(root,'generated.ts')));
      await assert.rejects(access(join(root,'.livepage-layer')));
      sync({'generated.ts':'private'},[]);
    },undefined,{layer,slot});
    assert.equal(process.cwd(),original);
    assert.equal(await readFile(join(layer,'entry.ts'),'utf8'),'base');
    await assert.rejects(access(join(slot,'app')));
  }
});
test('stylesheet watches and dynamic imports never warm build-time code',async()=>{
  const visits=[];
  const modules={
    '/entry.ts':{staticImportedUrls:new Set(['/page.css','/view.ts']),importedModules:[
      {url:'/page.css'},{url:'/view.ts'},{url:'/lazy.ts'}]},
    '/page.css':{importedModules:[{url:'/vite.config.ts'},{url:'/build-tools.ts'}]},
    '/view.ts':{importedModules:[{url:'/postcss.config.js'},{url:'/vite-env.d.ts'}]}
  };
  const server={async transformRequest(url){visits.push(url)},moduleGraph:{
    async getModuleByUrl(url){return modules[url]}
  }};
  await warmGraph(server,['/entry.ts']);
  assert.deepEqual(visits,['/entry.ts','/page.css','/view.ts']);
});

test('large optimized dependencies defer inline maps to the Vite map route',()=>{
  const body='export const n=42;\n//# sourceMappingURL=data:application/json;base64,'+'A'.repeat(70000);
  assert.equal(externalMap('/site/@fs/dir/deps/chunk-AB.js?v=ff12',body),
    'export const n=42;\n//# sourceMappingURL=chunk-AB.js.map?v=ff12');
  for(const url of ['/site/main.js','/site/deps/item.js?raw','/site/deps/item.js?v=aa\ninjected'])
    assert.equal(externalMap(url,body),body);
  assert.equal(externalMap('/site/deps/test.js?v=a','tiny'),'tiny');
});

test('initial font assets and type declarations do not count as private source changes',()=>{
  assert(generatedAtBoot('addDir','public/assets/fonts'));
  assert(generatedAtBoot('add','public/fonts/display-3ae9491f.woff2'));
  assert(generatedAtBoot('change','src/routes.d.ts'));
  assert(!generatedAtBoot('change','src/routes.ts'));
  assert(!generatedAtBoot('add','public/config.js'));
  assert(!generatedAtBoot('unlink','src/routes.d.ts'));
  assert(!generatedAtBoot('change','public/fonts/display.woff2'));
});

test('Vite client pretransforms own the import walk after the entry',async()=>{
  const visits=[];
  const client={config:{dev:{preTransformRequests:true}},
    async transformRequest(url){visits.push(url)},
    moduleGraph:{async getModuleByUrl(){return {importedModules:[{url:'/nested'}]}}}};
  await warmGraph({environments:{client}},['/entry.ts']);
  assert.deepEqual(visits,['/entry.ts']);
});

test('a slow sibling cannot block the next static import during warmup',async()=>{
  const visits=[];
  const slow=Promise.withResolvers();
  const graph={'/main':['/slow.css','/component'],'/component':['/child']};
  const env={async transformRequest(url){
    visits.push(url);
    if(url==='/slow.css')await slow.promise;
  },moduleGraph:{
    async getModuleByUrl(url){return {importedModules:(graph[url]??[]).map(url=>({url}))}}
  }};
  const work=warmGraph(env,['/main']);
  await new Promise(resolve=>setImmediate(resolve));
  const beforeRelease=[...visits];
  slow.resolve();
  assert.equal(await work,4);
  assert(beforeRelease.includes('/child'));
});

test('explicit HMR and exported React components keep their update path',async()=>{
  const {bootstrapReload}=await import('../scripts/vite-warm.mjs');
  const client={config:{plugins:[{name:'vite:react-refresh'}]}};
  const url='/main.tsx',mod={url,isSelfAccepting:true};
  for(const source of ['export const App = () => null','if (import.meta.hot) import.meta.hot.accept()'])
    assert.equal(bootstrapReload(client,[url],[mod],1,source),false);
  assert.equal(bootstrapReload(client,['/other.js'],[mod],1,'render()'),false);
  assert.equal(bootstrapReload({config:{plugins:[]}},[url],[mod],1,'render()'),false);
});
