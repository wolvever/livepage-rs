// Run in a dedicated cgroup v2 sandbox. One Chrome, 999 resident workspaces,
// and a stream of new workspaces, each with its own origin and app state.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtempSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {setTimeout as wait} from 'node:timers/promises';
import {pathToFileURL} from 'node:url';
import {request,rpc} from '../../tests/http.mjs';
import {elapsed,measure} from './sandbox-metrics.mjs';

const [fixture,app,bin,cache]=process.argv.slice(2);
if(!cache)throw Error('Expected FIXTURE APP LIVEPAGE CACHE');
const {file,label,selector,edit}=await import(pathToFileURL(resolve(fixture)));
const original=readFileSync(join(app,file),'utf8');
const rounds=Number(process.env.SAMPLES??20);
const gap=Number(process.env.GAP_MS??1000);
const prewarm=Number(process.env.PREWARM_MS??0);
assert(Number.isSafeInteger(prewarm)&&prewarm>=0);
const batch=process.env.BATCH==='1';
const firstShot=process.env.FIRST_SHOT==='1';
assert(Number.isSafeInteger(rounds)&&rounds>=0&&Number.isFinite(gap)&&gap>=0);
const store=mkdtempSync(join(tmpdir(),'lp-warm-'));
const now=()=>performance.now();
const log=(kind,n,metrics)=>console.log(JSON.stringify({kind,n,...metrics}));
let child,exit,admin,w;
async function inspect(text,base,screenshot=false){
  const page=await rpc(w,'preview',{sandbox:true,selector,expect:text,base,waitMs:5000,screenshot});
  assert(page.ok&&page.visible&&page.text===text&&page.bounds.width>0&&page.bounds.height>0);
  assert.equal(page.browserSession,'sandbox');
  assert.equal(page.revision,base);
  assert.equal(page.savedRevision,base);
  if(screenshot)assert.equal(Buffer.from(page.png,'base64').subarray(1,4).toString(),'PNG');
}
try{
  log('startup',0,await measure(async start=>{
    child=spawn(resolve(bin),['serve',resolve(app),'--pool','--cache',resolve(cache)],{
      env:{...process.env,LIVEPAGE_STORE:store,LIVEPAGE_BROWSER_WARM:'1',LIVEPAGE_BROWSER:process.env.LIVEPAGE_BROWSER??'chrome'},
      stdio:['ignore','pipe','inherit']
    });
    exit=once(child,'exit');
    const [line]=await once(child.stdout,'data',{signal:AbortSignal.timeout(20000)});
    admin=JSON.parse(line);
    const listenMs=elapsed(start);
    // Preserve the entire launch interval, even for a prewarmed control.
    if(prewarm)await wait(prewarm);
    const requestAtMs=elapsed(start);
    if(batch){
      const spaces=await rpc(admin,'workspaces',{count:1000});
      assert.equal(new Set(spaces.map(x=>x.id)).size,1000);
      assert.equal(new Set(spaces.map(x=>x.url)).size,1000);
      w=spaces[0];
    }else{
      w=await rpc(admin,'workspaces',{});
      const ids=new Set([w.id]);
      await Promise.all(Array.from({length:16},async(_,lane)=>{
        for(let i=lane;i<999;i+=16)ids.add((await rpc(admin,'workspaces',{})).id);
      }));
      assert.equal(ids.size,1000);
    }
    const poolMs=elapsed(start);
    while(!(await rpc(w,'preview',{})).inspectorReady){
      assert(now()-start<20000,'Chrome did not become ready');
      await wait(10);
    }
    return {listenMs,poolMs,batch,...(prewarm?{requestAtMs}: {})};
  }));
  log('initial',0,await measure(()=>inspect(label,0)));
  for(let n=1;n<=rounds;n++){
    const old=w.id;
    log('prepare',n,await measure(async start=>{
      assert.equal((await request(admin,'DELETE workspaces/'+old)).status,204);
      const closeMs=elapsed(start);
      if(gap)await wait(gap);
      return {gap,closeMs};
    }));
    log('first',n,await measure(async t=>{
      w=await rpc(admin,'workspaces',{});
      const createMs=elapsed(t);
      assert.notEqual(w.id,old);
      await inspect(label,0,firstShot);
      return {createMs,firstShot};
    }));
    log('inspect',n,await measure(async()=>{
      const times=[];
      for(let i=0;i<100;i++){
        const t=now();
        await inspect(label,0);
        times.push(elapsed(t));
      }
      return {times};
    }));
    log('capture',n,await measure(()=>inspect(label,0,true)));
    const {source,text}=edit(original,'text',n);
    log('edit',n,await measure(async start=>{
      const result=await rpc(w,'editor/draft',{base:0,changes:{[file]:source}});
      const ackMs=elapsed(start);
      assert.equal(result.savedRevision,1);
      await inspect(text,1);
      return {ackMs};
    }));
  }
}finally{
  if(child?.exitCode===null)child.kill();
  await exit;
  rmSync(store,{recursive:true,force:true,maxRetries:3});
}
