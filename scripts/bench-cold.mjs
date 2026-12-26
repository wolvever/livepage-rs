// One established Chrome process. Every measurement uses a new page,
// a new Livepage process and a new project with no database or sources.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {chromium} from 'playwright-core';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const rounds=Number(process.argv[2]??5);
assert(Number.isSafeInteger(rounds)&&rounds>0);
const fixtures=[
  ['react','App.tsx','export default () => <h1>Ready</h1>'],
  ['vue','App.vue','<template><h1>Ready</h1></template>'],
  ['setup','App.vue',await readFile(new URL('../examples/vue/App.vue',import.meta.url),'utf8')],
  ['html','index.html','<h1>Ready</h1>'],
];
const browser=await chromium.launch({channel:'chrome'});
const now=()=>performance.now();
const elapsed=start=>Number((now()-start).toFixed(2));

async function trial([mode,name,source],open){
  const page=await browser.newPage({viewport:{width:1280,height:720}});
  const cwd=await mkdtemp(join(tmpdir(),'lp-cold-'));
  const result={mode,open};
  let start,finish,timer;
  const done=new Promise(resolve=>finish=resolve);
  await page.route('**/*',r=>new URL(r.request().url()).hostname==='127.0.0.1'?r.continue():r.abort());
  await page.exposeFunction('measured',frame=>{
    if(!frame)result.dom=elapsed(start);
    else {result.frames=elapsed(start);finish()}
  });
  await page.addInitScript(heading=>{
    const observer=new MutationObserver(()=>{
      if(document.querySelector('h1')?.textContent.trim()!==heading)return;
      observer.disconnect();
      window.measured(false);
      requestAnimationFrame(()=>requestAnimationFrame(()=>window.measured(true)));
    });
    observer.observe(document,{subtree:true,childList:true,characterData:true});
  },mode==='setup'?'Vue preview':'Ready');
  const launch=now();
  const server=spawn(bin,['dev','--json'],{cwd,stdio:['ignore','pipe','inherit']});
  try{
    const [data]=await once(server.stdout,'data',{signal:AbortSignal.timeout(10000)});
    const [{url,waiting}]=JSON.parse(data);
    assert(waiting);
    result.url=elapsed(launch);
    if(open){
      await page.goto(url);
      await page.waitForFunction(()=>document.querySelector('[data-livepage-toolbar]'));
      await delay(150);
    }
    start=now();
    await Promise.all([writeFile(join(cwd,name),source),
      open?null:page.goto(url,{waitUntil:'domcontentloaded'})]);
    await Promise.race([done,new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error(mode+' did not mount')),10000)})]);
    if(!open)result.launchToFrames=elapsed(launch);
    // The first local checkpoint may still be flushing after a direct write.
    const mounted=await page.evaluate(()=>window.livepageInspect());
    assert(mounted.ok&&mounted.displayed>0);
    let session;
    for(let attempt=0;!session;attempt++){
      try{session=JSON.parse(await readFile(join(cwd,'.livepage/session.json'),'utf8'))}
      catch(e){if(e.code!=='ENOENT'||attempt>=100)throw e;await delay(10)}
    }
    const signal=AbortSignal.timeout(10000);
    while(true){
      const response=await fetch(session.url+'state',{headers:{authorization:'Bearer '+session.token},signal});
      const state=await response.json();
      assert.equal(state.error,null);
      if(state.savedRevision===mounted.displayed)break;
      await delay(25);
    }
    return result;
  }finally{
    clearTimeout(timer);
    if(server.exitCode===null){const exited=once(server,'exit');server.kill();await exited}
    await page.close();
    await rm(cwd,{recursive:true,force:true});
  }
}

try{
  const samples=[];
  for(let i=0;i<rounds;i++){
    for(const open of [false,true]){
      for(let j=0;j<fixtures.length;j++){
        samples.push(await trial(fixtures[(i+j)%fixtures.length],open));
      }
    }
  }
  console.log(JSON.stringify({chrome:browser.version(),rounds,samples}));
}finally{await browser.close()}
