// ROOT ENTRY UNIQUE_H1 [RUNS] [--pool] [--edit RELATIVE_FILE]
// Run with a prepared template. Only the external load driver needs Node.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve,join} from 'node:path';
import assert from 'node:assert/strict';
import {setTimeout as delay} from 'node:timers/promises';
import {memory} from './memory.mjs';
import {rpc} from '../tests/http.mjs';

const [root,entry,heading,runs='20']=process.argv.slice(2);
const workspaces=process.argv.includes('--pool')?1000:1;
const edit=process.argv.includes('--edit')?process.argv[process.argv.indexOf('--edit')+1]:null;
const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const now=()=>performance.now();
const ms=t=>+(now()-t).toFixed(2);
for(let i=0;i<Number(runs);i++){
  const store=await mkdtemp(join(tmpdir(),'livepage-inspector-'));
  const start=now();
  const child=spawn(bin,['serve',root,'--template','--entry',entry],{
    stdio:['ignore','pipe','inherit'],env:{...process.env,LIVEPAGE_STORE:store,PATH:store}});
  try{
    const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(30000)}))[0]);
    const w=await rpc(admin,'workspaces',{});
    let other,next=1;
    await Promise.all(Array.from({length:Math.min(workspaces-1,16)},async()=>{
      while(next++<workspaces){
        const created=await rpc(admin,'workspaces',{});
        other??=created;
      }
    }));
    const readyMs=ms(start);
    while(!(await rpc(w,'preview',{})).inspectorReady){
      assert(now()-start<30000,'inspector did not become ready');
      await delay(10);
    }
    const preparedMs=ms(start);
    const query={selector:'h1',sandbox:true};
    let label=heading,revision=0;
    async function check(session,expected,base){
      const t=now();
      const page=await rpc(session,'preview',{...query,base});
      const elapsed=ms(t);
      assert.equal(page.text,expected);
      assert.equal(page.revision,base);
      assert.equal(page.ok,true,JSON.stringify(page.issues));
      assert.equal(page.browserSession,'sandbox');
      return {elapsed,page};
    }
    const {elapsed:first,page}=await check(w,label,revision);
    const [active]=memory(child.pid);
    const repeat=[],changes=[];
    for(let j=0;j<50;j++)repeat.push((await check(w,label,revision)).elapsed);
    const [inspected]=memory(child.pid);
    if(edit)for(let j=0;j<10;j++){
      const updated='Revision '+(j+1);
      const t=now();
      const saved=await rpc(w,'PATCH source',{path:edit,old:label,new:updated});
      label=updated;
      assert.equal(saved.savedRevision,++revision);
      await check(w,label,revision);
      changes.push(ms(t));
    }
    let pngMs=null;
    if(process.platform!=='darwin'||process.env.LIVEPAGE_BROWSER!=='shell'){
      const t=now();
      const capture=await rpc(w,'preview',{...query,screenshot:true,base:revision});
      pngMs=ms(t);
      assert.equal(capture.text,label);
      assert.equal(Buffer.from(capture.png,'base64').subarray(1,4).toString(),'PNG');
    }
    await delay(2300);
    const [idle]=memory(child.pid);
    const resume=(await check(w,label,revision)).elapsed;
    const switched=other?(await check(other,heading,0)).elapsed:null;
    let parked;
    if(process.argv.includes('--park')){
      await delay(4300);
      [parked]=memory(child.pid);
    }
    console.log(JSON.stringify({workspaces,parked,readyMs,preparedMs,first,repeat,changes,pngMs,resume,switched,
      browser:page.browser,font:page.style.fontSize,active,idle,repeatCpuMs:inspected.cpuMs-active.cpuMs}));
  }finally{
    const exit=once(child,'exit');
    child.kill();
    await exit;
    await rm(store,{recursive:true,force:true});
  }
}
