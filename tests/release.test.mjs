import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtemp,mkdir,readdir,readFile,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

test('prepared builds share production files across cache, explicit Vite and automatic ZIP exports',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-release-'));
  t.after(()=>rm(root,{recursive:true,force:true,maxRetries:4}));
  // The HTML entry selects the project Vite engine even in automatic mode.
  const app=join(root,'app'),file=join(app,'src/bootstrap.tsx');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  await writeFile(join(app,'index.html'),'<script type="module" src="/src/bootstrap.tsx"></script>');
  await writeFile(join(app,'package.json'),'{"type":"module","scripts":{"dev":"vite"}}');
  await writeFile(join(app,'package-lock.json'),'{}');
  const config=join(app,'vite.config.mjs');
  await writeFile(config,'export default {}');
  const original=`import React from 'react';import {createRoot} from 'react-dom/client';
    createRoot(document.body).render(<h1>Before</h1>)`;
  await writeFile(file,original);
  const invoke=(args,env={})=>JSON.parse(execFileSync(bin,[...args,'--json'],{
    env:{...process.env,...env},encoding:'utf8',stdio:'pipe'
  }));
  const {path}=invoke(['cache',app,'--vite']);
  const zip=join(root,'dist.zip');
  const build=(args,env={PATH:''})=>invoke(['build',app,...args,'--zip',zip],env);
  build(['--cache',path],{});
  const first=await readFile(zip);
  assert.ok(first.includes('Before'));
  const cache=join(app,'.livepage/cache/vite-release');
  const sidecar=await readFile(cache);
  assert.ok(sidecar.includes('Before'));
  for(const marker of ['__lpValues','__lpComponents','__lpReady','lp:value','livepageCheck','/site/']){
    assert.ok(!first.includes(marker),marker);
    assert.ok(!sidecar.includes(marker),marker);
  }
  for(const args of [['--vite'],[],['--cache',path]])assert.equal(build(args).changed,0);
  for(const [path,source] of [
    [file,original.replace('Before','Edited')],
    [config,'export default {build:{minify:false}}'],
    [join(app,'package-lock.json'),'{"lockfileVersion":3}']
  ]){
    const bytes=await readFile(path);
    await writeFile(path,source);
    assert.throws(()=>build(['--vite']));
    await writeFile(path,bytes);
  }
  assert.throws(()=>build(['--cache',path,'--base','/assets/']));
  const dir=join(app,'.livepage/cache');
  const ref=join(dir,(await readdir(dir)).find(name=>name.endsWith('.ref')));
  const digest=await readFile(ref);
  await writeFile(ref,Buffer.alloc(32));
  assert.throws(()=>build(['--vite']));
  assert.equal(build(['--cache',path]).changed,0);
  await writeFile(ref,digest);
  const broken=sidecar;
  broken[broken.length-1]^=1;
  await writeFile(cache,broken);
  assert.throws(()=>build(['--cache',path]));
  assert.equal(build([],{}).changed,0);
  assert.equal(build(['--cache',path]).changed,0);
});
