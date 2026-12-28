// Measure the agent HTTP path through LivePage's native Chrome pipe.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {rpc} from '../../tests/http.mjs';

const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const dir=await mkdtemp(join(tmpdir(),'lp-actions-'));
await writeFile(join(dir,'App.tsx'),`
  import {useState} from 'react';
  export default function App(){
    const [name,setName]=useState(''),[saved,setSaved]=useState('');
    return <main><h1>Editor</h1><input value={name} onChange={e=>setName(e.target.value)}/>
      <button id="save" onClick={()=>setSaved(name)}>Save</button>
      <output>{saved}</output>
      {Array.from({length:1500},(_,i)=><button key={i}>Row {i}</button>)}
    </main>;
  }`);
const proc=spawn(bin,['serve',dir,'--entry','App.tsx'],{
  env:{...process.env,LIVEPAGE_BROWSER:'chrome',LIVEPAGE_STORE:join(dir,'.livepage')},stdio:['ignore','pipe','inherit']});
const exit=once(proc,'exit');
try{
  const session=JSON.parse((await once(proc.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const inspect=async query=>{
    const result=await rpc(session,'preview',{sandbox:true,...query});
    assert.equal(result.ok,true,JSON.stringify(result.issues??result.error));
    return result;
  };
  const measure=async(name,run,n=40)=>{
    const times=[];
    for(let i=0;i<n;i++){
      const start=performance.now();
      await run(i);
      times.push(performance.now()-start);
    }
    times.sort((a,b)=>a-b);
    const pct=q=>+times[Math.ceil(q*n)-1].toFixed(2);
    console.log(JSON.stringify({name,n,p50:pct(.5),p95:pct(.95)}));
  };
  await inspect({selector:'h1',expect:'Editor'});
  await measure('read',()=>inspect({selector:'h1',expect:'Editor'}));
  await measure('controls',async()=>assert.equal((await inspect({selector:'main'})).controls.length,40));
  const [input,save]=(await inspect({selector:'main'})).controls;
  await measure('fill + click',async i=>{
    const value='Saved '+i;
    const result=await inspect({steps:[{fill:input.ref,value},{click:save.ref}],selector:'output',expect:value});
    assert.equal(result.completed,2);
    assert.equal(result.text,value);
  });
  await measure('screenshot',async()=>assert.ok((await inspect({selector:'h1',screenshot:true})).png?.startsWith('iVBOR')),10);
}finally{
  proc.kill();
  await exit;
  await rm(dir,{recursive:true,force:true});
}
