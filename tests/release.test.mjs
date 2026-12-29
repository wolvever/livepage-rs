import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {request,rpc} from './http.mjs';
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

test('a production-ready cache exports its original release on a new host without a previous build',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-prebuilt-'));
  t.after(()=>rm(root,{recursive:true,force:true,maxRetries:4}));
  const app=join(root,'app');
  await mkdir(app);
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  await writeFile(join(app,'index.html'),'<script type="module" src="/main.ts"></script>');
  await writeFile(join(app,'main.ts'),"document.title='Original'");
  await writeFile(join(app,'package.json'),'{"type":"module","scripts":{"dev":"vite"}}');
  await writeFile(join(app,'package-lock.json'),'{}');
  const run=(args,env={})=>JSON.parse(execFileSync(bin,[...args,'--json'],{
    env:{...process.env,...env},encoding:'utf8',stdio:'pipe'
  }));
  const initial=run(['cache',app,'--vite']);
  const args=['cache',app,'--vite','--build'];
  const prepared=run(args);
  assert.equal(prepared.build,true);
  assert.notEqual(initial.digest,prepared.digest);
  const empty={PATH:'',LIVEPAGE_CACHE_DIR:join(root,'fresh')};
  assert.equal(run(args,{PATH:''}).hit,true);
  const imported=run(['cache',app,'--from',prepared.path],empty);
  assert.equal(imported.build,true);
  assert.equal(imported.digest,prepared.digest);
  const pinned=['build',app,'--cache',prepared.path];
  const zip=join(root,'site.zip');
  assert.throws(()=>run(['build',app,'--cache',initial.path,'--zip',zip],empty));
  run([...pinned,'--zip',zip],empty);
  const bytes=await readFile(zip);
  assert.ok(bytes.includes('Original'));
  assert.ok(!bytes.includes('/site/'));
  assert.throws(()=>run([...pinned,'--base','/docs/','--zip',zip],empty));
  for(const flags of [[],['--vite']]){
    assert.equal(run(['build',app,...flags,'--zip',zip],{PATH:''}).changed,0);
  }
  const dir=join(app,'.livepage/cache');
  const child=spawn(bin,['serve',app,'--pool','--cache',dir],{
    env:{...process.env,...empty,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_STORE:join(root,'store')},
    stdio:['ignore','pipe','inherit']});
  try{
    const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(8000)}))[0]);
    const workspace=await rpc(admin,'workspaces',{});
    const response=await request(workspace,'build',{},{accept:'application/zip'});
    assert.equal(response.status,200);
    assert.deepEqual(Buffer.from(await response.arrayBuffer()),bytes);
  }finally{
    if(child.exitCode===null&&child.signalCode===null){
      const stopped=once(child,'exit');
      child.kill();
      await stopped;
    }
  }
  const cold=join(root,'cold.zip');
  run(['build',app,'--cache',initial.path,'--zip',cold]);
  assert.deepEqual(await readFile(cold),bytes);
  const [original]=(await readdir(dir)).filter(name=>name.endsWith('.ref'));
  await writeFile(join(app,'main.ts'),"document.title='Changed'");
  assert.throws(()=>run(['build',app,'--vite','--zip',zip],{PATH:''}));
  const changed=run(['cache',app,'--vite']);
  const next=join(dir,(await readdir(dir)).find(name=>name.endsWith('.ref')&&name!==original));
  // A valid pack for another checkout must not be accepted through a stale reference.
  await writeFile(next,Buffer.from(prepared.digest,'hex'));
  assert.throws(()=>run(['build',app,'--vite','--zip',zip],{PATH:''}));
  assert.throws(()=>run(args,{PATH:''}));
  await writeFile(next,Buffer.from(initial.digest,'hex'));
  const repaired=run(args);
  assert.notEqual(repaired.digest,changed.digest);
  assert.equal(run(args,{PATH:''}).hit,true);
  run(['build',app,'--cache',repaired.path,'--zip',cold],empty);
  assert.ok((await readFile(cold)).includes('Changed'));
  assert.equal(run([...pinned,'--zip',zip],empty).changed,0);
  await writeFile(join(app,'package-lock.json'),'{"changed":true}');
  assert.throws(()=>run([...pinned,'--zip',zip],empty));
});
