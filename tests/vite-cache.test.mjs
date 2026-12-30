import {test} from 'node:test';
import assert from 'node:assert/strict';
import {existsSync,mkdirSync,mkdtempSync,readFileSync,realpathSync,rmSync,statSync,symlinkSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {devSlot,customOptimizer} from '../scripts/vite-cache.mjs';
import {snapshot} from '../scripts/snapshot.mjs';

function setup(t){
  const dir=realpathSync(mkdtempSync(join(tmpdir(),'lp-slot-')));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  const shared=join(dir,'shared'),deps=join(dir,'packages');
  mkdirSync(join(deps,'vite'),{recursive:true});
  function app(name,managed=true){
    const root=join(dir,name),modules=join(root,'node_modules');
    mkdirSync(modules,{recursive:true});
    symlinkSync(join(deps,'vite'),join(modules,'vite'),'junction');
    if(managed)writeFileSync(join(modules,'.livepage-deps'),deps);
    return root;
  }
  return {shared,app};
}

test('a stable checkout shares only optimized dependencies across revisions',async t=>{
  const {shared,app}=setup(t);
  const a=app('a'),b=app('b'),files={'package.json':'{}','main.ts':'A','.env':'VITE_TITLE=private'};
  const slot=devSlot(a,files,shared);
  assert.ok(slot.root.startsWith(shared));
  assert.ok(!slot.root.includes('private'));
  await snapshot(files,[],async root=>{
    assert.equal(readFileSync(join(root,'main.ts'),'utf8'),'A');
    assert.equal(devSlot(b,files,shared),undefined);
    mkdirSync(slot.cache);
    writeFileSync(join(slot.cache,'deps'),'ok');
  },undefined,undefined,undefined,slot);
  assert.equal(existsSync(slot.root),false);
  assert.deepEqual(devSlot(b,{...files,'main.ts':'B'},shared),slot);
  assert.equal(readFileSync(join(slot.cache,'deps'),'utf8'),'ok');
  for(const key of ['.env','.env.development.local','vite.config.ts','package-lock.json','tsconfig.json'])
    assert.notEqual(devSlot(b,{...files,[key]:'different'},shared).cache,slot.cache);
});

test('unmanaged installations keep local output and collisions preserve existing files',t=>{
  const {shared,app}=setup(t);
  const dir=app('a',false);
  const slot=devSlot(dir,{},shared);
  assert.ok(slot.root.startsWith(dir));
  writeFileSync(join(slot.root,'original'),'keep');
  assert.equal(devSlot(dir,{},shared),undefined);
  assert.equal(readFileSync(join(slot.root,'original'),'utf8'),'keep');
});

test('custom optimizers cannot reuse another checkout’s prebundles',()=>{
  assert.equal(customOptimizer({}),false);
  for(const options of [{include:['./src/file.js']},{esbuildOptions:{plugins:[{}]}},{rolldownOptions:{plugins:[{}]}}])
    assert.equal(customOptimizer({optimizeDeps:options}),true);
});

test('two managed checkouts use the same Vite optimizer output with different app code',{timeout:20000},async t=>{
  const {spawn}=await import('node:child_process');
  const {once}=await import('node:events');
  const {resolve}=await import('node:path');
  const {shared,app}=setup(t);
  const deps=resolve('node_modules');
  async function visit(name){
    const cwd=app(name);
    const modules=join(cwd,'node_modules');
    rmSync(join(modules,'vite'));
    for(const key of ['vite','react'])symlinkSync(join(deps,key),join(modules,key),'junction');
    writeFileSync(join(modules,'.livepage-deps'),deps);
    const worker=spawn(process.execPath,[resolve('scripts/vite-dev.mjs'),'--worker'],{
      cwd,env:{...process.env,LIVEPAGE_CACHE_DIR:shared},stdio:['pipe','pipe','inherit']});
    const exit=once(worker,'exit');
    try{
      const ready=once(worker.stdout,'data',{signal:AbortSignal.timeout(8000)});
      worker.stdin.write(JSON.stringify({files:{
        'package.json':'{"type":"module"}',
        'vite.config.mjs':"export default {optimizeDeps:{include:['react']}}",
        'index.html':'<script type="module" src="/src/main.js"></script>',
        'src/main.js':'import React from "react";document.title=React.version+"'+name+'"'
      }})+'\n');
      const {output:port}=JSON.parse((await ready)[0]);
      const base='http://127.0.0.1:'+port;
      const source=await (await fetch(base+'/site/src/main.js')).text();
      assert.ok(source.includes(name));
      const url=source.match(/["']([^"']*\/deps\/react\.js\?v=[a-f0-9]+)["']/)?.[1];
      assert.ok(url);
      const response=await fetch(new URL(url,base));
      assert.equal(response.status,200);
      await response.arrayBuffer();
      // The first request can use a temporary browser hash until Vite
      // commits the prebundle. Compare the dependency on disk instead.
      const path=new URL(url,base).pathname.slice('/site/@fs'.length);
      const {ino,mtimeNs}=statSync(decodeURIComponent(path),{bigint:true});
      return {path,ino,mtimeNs};
    }finally{
      worker.stdin.end();
      await exit;
    }
  }
  const first=await visit('first-project');
  assert.ok(first.path.includes('/optimizer/'));
  assert.deepEqual(await visit('second-project'),first);
});
