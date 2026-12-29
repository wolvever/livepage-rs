// Read one pre-uploaded, digest-pinned workspace. The cloud object stays read-only.
import assert from 'node:assert/strict';
import {execFile,execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdir,mkdtemp,rm,symlink} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {promisify} from 'node:util';
import {chromium} from 'playwright-core';

const uri=process.env.BENCH_URI;
const digest=process.env.LIVEPAGE_CACHE_DIGEST;
const label=process.env.BENCH_HEADING;
assert(uri&&/^[0-9a-f]{64}$/.test(digest)&&label,'Set BENCH_URI, LIVEPAGE_CACHE_DIGEST and BENCH_HEADING');
const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const root=await mkdtemp(join(tmpdir(),'lp-remote-'));
const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_CACHE_DIR:join(root,'cache'),LIVEPAGE_STORE:join(root,'store')};
function command(...args){
  try{return JSON.parse(execFileSync(bin,[...args,'--json'],{env,cwd:root,stdio:'pipe',timeout:90000}))}
  catch(e){throw Error('livepage '+args[0]+' failed ('+(e.status??e.code??'invalid JSON')+')')}
}
const elapsed=t=>Math.round((performance.now()-t)*10)/10;
let browser;
try{
  browser=await chromium.launch({channel:'chrome'});
  await symlink(resolve('node_modules'),join(root,'node_modules'),'junction');
  await mkdir(env.LIVEPAGE_CACHE_DIR);
  for(let i=0;i<3;i++){
    if(i)await rm(join(env.LIVEPAGE_CACHE_DIR,digest+'.lp'));
    const t=performance.now();
    const first=command('cache','--from',uri);
    const coldMs=elapsed(t);
    assert(!first.hit&&first.digest===digest);
    console.log(JSON.stringify({iteration:i,coldMs,bytes:first.bytes}));
  }
  if(/^(?:bos:|s3:)/.test(uri)){
    // Four independent processes open the same digest on an empty node.
    await rm(join(env.LIVEPAGE_CACHE_DIR,digest+'.lp'));
    const run=promisify(execFile);
    const t=performance.now();
    const reads=await Promise.all(Array.from({length:4},async()=>{
      try{
        const {stdout}=await run(bin,['cache','--from',uri,'--json'],{env,cwd:root,timeout:90000});
        return JSON.parse(stdout);
      }catch{throw Error('concurrent import failed')}
    }));
    const concurrentMs=elapsed(t);
    assert(reads.every(result=>result.digest===digest));
    const misses=reads.filter(result=>!result.hit).length;
    assert.equal(misses,1);
    console.log(JSON.stringify({clients:reads.length,misses,concurrentMs}));
  }
  // Removing the provider from PATH makes any unexpected second GET fail.
  const tools=join(root,'.tools');
  await mkdir(tools);
  await symlink(process.execPath,join(tools,'node'));
  env.PATH=tools;
  for(let i=0;i<10;i++){
    const t=performance.now();
    const pinned=command('cache','--from',uri);
    const hitMs=elapsed(t);
    assert(pinned.hit&&pinned.digest===digest);
    const page=await browser.newPage();
    const start=performance.now();
    const server=spawn(bin,['serve','--cache',uri],{cwd:root,env,stdio:['ignore','pipe','pipe']});
    const done=once(server,'exit');
    try{
      const lines=createInterface({input:server.stdout});
      const [line]=await Promise.race([once(lines,'line',{signal:AbortSignal.timeout(15000)}),done.then(()=>{throw Error('serve exited before ready')})]);
      const {workspace}=JSON.parse(line);
      await page.goto(workspace.url,{waitUntil:'domcontentloaded'});
      await page.frameLocator('iframe[data-livepage]').getByRole('heading',{name:label,exact:true}).waitFor({timeout:10000});
      const visibleMs=elapsed(start);
      const build=performance.now();
      const zip=command('build','--cache',uri,'--zip','app.zip');
      const zipMs=elapsed(build);
      assert.equal(zip.source,'cache');
      assert(execFileSync('unzip',['-p',join(root,'app.zip'),'*.js']).includes(label));
      console.log(JSON.stringify({iteration:i,hitMs,visibleMs,zipMs}));
    }finally{
      await page.close();
      server.kill();
      await done;
    }
  }
}finally{
  await browser?.close();
  await rm(root,{recursive:true,force:true,maxRetries:5});
}
