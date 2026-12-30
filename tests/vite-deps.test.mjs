import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {createServer} from 'vite';
import {dependencyMap} from '../scripts/vite-warm.mjs';

test('early external maps only apply to immutable optimized client modules',()=>{
  const code='x'.repeat(128*1024);
  const dep='/app/.livepage/vite/deps/library.js?v=02fa8cde';
  function transform(id,body=code,name='client'){
    const depsOptimizer={isOptimizedDepFile:id=>id.startsWith('/app/.livepage/vite/deps/')};
    return dependencyMap.handler.call({environment:{name,depsOptimizer}},body,id);
  }
  assert.deepEqual(transform(dep),{code:code+'\n//# sourceMappingURL=library.js.map?v=02fa8cde',map:{mappings:''}});
  for(const id of ['/app/src/deps/library.js?v=ab','/app/.livepage/vite/deps/library.js',dep+'&raw',dep+'\ninjected'])
    assert.equal(transform(id),undefined);
  assert.equal(transform(dep,code,'ssr'),undefined);
  assert.equal(transform(dep,'export const x=1'),undefined);
  assert.equal(transform(dep,code+'\n//# sourceMappingURL=custom.map'),undefined);
});

test('Vite retains its resolver, serves the optimizer map and omits it from the live graph',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-dep-maps-'));
  t.after(()=>rm(root,{recursive:true,force:true,maxRetries:4}));
  await symlink(resolve('node_modules'),join(root,'node_modules'),'junction');
  await writeFile(join(root,'index.html'),'<script type="module" src="/entry.js"></script>');
  await writeFile(join(root,'entry.js'),'import {createRoot} from "react-dom/client";console.log(createRoot)');
  const server=await createServer({root,configFile:false,cacheDir:join(root,'.cache'),
    plugins:[{name:'test-dep-maps',enforce:'post',transform:dependencyMap}],
    server:{port:0,host:'127.0.0.1',watch:null},logLevel:'error'});
  t.after(()=>server.close());
  await server.listen();
  const origin=server.resolvedUrls.local[0];
  const entry=await (await fetch(new URL('/entry.js',origin))).text();
  const path=entry.match(/["']([^"']*\/deps\/react-dom_client\.js\?v=[a-f0-9]+)["']/)?.[1];
  assert(path);
  const url=new URL(path,origin);
  const response=await fetch(url);
  const code=await response.text();
  assert(code.endsWith('//# sourceMappingURL=react-dom_client.js.map'+url.search));
  const mod=await server.environments.client.moduleGraph.getModuleByUrl(path);
  assert.deepEqual(mod.transformResult.map,{mappings:''});
  const map=await (await fetch(new URL('react-dom_client.js.map'+url.search,url))).json();
  assert(map.sources.length>0&&map.mappings.length>0);
});
