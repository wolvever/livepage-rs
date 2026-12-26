// Use a prepared template. Leave out --legacy for the new sandbox API.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve,join} from 'node:path';
import assert from 'node:assert/strict';
import {setTimeout as delay} from 'node:timers/promises';
import {memory} from './memory.mjs';
import {rpc} from '../tests/http.mjs';

const [root,entry,heading,runs='3']=process.argv.slice(2);
const workspaces=process.argv.includes('--pool')?1000:1;
const legacy=process.argv.includes('--legacy');
const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const warm=process.env.LIVEPAGE_BROWSER_WARM==='1';
for(let i=0;i<Number(runs);i++){
  const store=await mkdtemp(join(tmpdir(),'livepage-inspector-'));
  const start=performance.now();
  const child=spawn(bin,['serve',root,'--template','--entry',entry],{
    stdio:['ignore','pipe','inherit'],env:{...process.env,LIVEPAGE_STORE:store}});
  try{
    const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(30000)}))[0]);
    const w=await rpc(admin,'workspaces',{});
    let next=1;
    await Promise.all(Array.from({length:Math.min(workspaces-1,16)},async()=>{
      while(next++<workspaces)await rpc(admin,'workspaces',{});
    }));
    const readyMs=performance.now()-start;
    // A warm test explicitly pays for browser startup before sending the first request.
    async function waitReady(){
      const deadline=performance.now()+30000;
      while(!(await rpc(w,'preview',{})).inspectorReady){
        assert(performance.now()<deadline,'inspector did not become ready');
        await delay(20);
      }
    }
    if(warm)await waitReady();
    const prepMs=performance.now()-start-readyMs;
    const times=[];
    let page;
    for(let j=0;j<6;j++){
      const before=performance.now();
      page=await rpc(w,'preview',{selector:'h1',...(legacy?{}:{sandbox:true})});
      times.push(+(performance.now()-before).toFixed(2));
      assert.equal(page.text,heading);
      assert.equal(page.revision,0);
      if(!legacy)assert.equal(page.browserSession,'sandbox');
    }
    // Hold one more loaded page for a separate sample. Context disposal can
    // already be in progress by the time a normal request returns.
    const holding=rpc(w,'preview',{selector:'h1',waitMs:1800,...(legacy?{}:{sandbox:true})});
    await delay(1000);
    const [active]=memory(child.pid);
    assert.equal((await holding).text,heading);
    await delay(2200);
    const [idle]=memory(child.pid);
    console.log(JSON.stringify({warm,workspaces,readyMs:+readyMs.toFixed(2),prepMs:+prepMs.toFixed(2),browser:page.browser,
      first:times[0],repeat:times.slice(1),font:page.style.fontSize,issues:page.issues.length,active,idle}));
  }finally{
    const exit=once(child,'exit');
    child.kill();
    await exit;
    await rm(store,{recursive:true,force:true});
  }
}
