// One established Chrome process. Every measurement uses a new page,
// a new Livepage process and a new project with no database or sources.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import {openBrowser} from './headless.mjs';
import {checkpoint} from './bench-checkpoint.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const rounds=Number(process.argv[2]??5);
assert(Number.isSafeInteger(rounds)&&rounds>0);
const fixtures=[
  ['react','App.tsx','export default () => <h1>Ready</h1>'],
  ['vue','App.vue','<template><h1>Ready</h1></template>'],
  ['setup','App.vue',await readFile(new URL('../examples/vue/App.vue',import.meta.url),'utf8')],
  ['html','index.html','<h1>Ready</h1>'],
];
const api=process.argv.includes('--api');
const browser=await openBrowser('chrome');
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
  const server=spawn(bin,api?['serve','.']:['dev','--json'],{cwd,stdio:['ignore','pipe','inherit']});
  try{
    const [data]=await once(server.stdout,'data',{signal:AbortSignal.timeout(10000)});
    const control=JSON.parse(data);
    const url=api?control.previewUrl:control[0].url;
    if(!api)assert(control[0].waiting);
    result.url=elapsed(launch);
    if(open){
      await page.goto(url);
      await page.waitForFunction(()=>document.querySelector('[data-livepage-toolbar]'));
      await delay(150);
    }
    const post=async(path,input)=>{
      const r=await fetch(control.url+'v2/editor/draft',{
        method:path==='save'?'PUT':'POST',headers:{authorization:'Bearer '+control.token,'content-type':'application/json'},
        body:JSON.stringify(input),signal:AbortSignal.timeout(10000),
      });
      assert.equal(r.status,200);
      const body=await r.json();
      assert.equal(body.error,null);
      return body;
    };
    const edit=async()=>{
      const draft=await post('edit',{base:0,changes:{[name]:source},draft:true});
      assert.equal(draft.savedRevision,0);
      const t=now();
      const saved=await post('save',{base:draft.revision});
      result.save=elapsed(t);
      result.checkpoint=elapsed(start);
      assert.equal(saved.savedRevision,1);
      assert.equal(await readFile(join(cwd,name),'utf8'),source);
    };
    const direct=async()=>{
      await writeFile(join(cwd,name),source);
      result.write=elapsed(start);
      const revision=await checkpoint(cwd);
      result.checkpoint=elapsed(start);
      return revision;
    };
    start=now();
    const [revision]=await Promise.all([api?edit():direct(),
      open?null:page.goto(url,{waitUntil:'domcontentloaded'}),
      Promise.race([done,new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error(mode+' did not mount')),10000)})])]);
    if(!open)result.launchToFrames=Number((start-launch+result.frames).toFixed(2));
    const mounted=await page.evaluate(()=>window.livepageInspect());
    assert(mounted.ok&&mounted.displayed===(api?1:revision));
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
  console.log(JSON.stringify({chrome:browser.version(),api,rounds,samples}));
}finally{await browser.close()}
