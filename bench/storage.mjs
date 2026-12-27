// Run inside the target pod with the same dependency image and durable volume.
// Runtime and Chrome descendants are included in the pod's cgroup measurements.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {createReadStream,readFileSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {pipeline} from 'node:stream/promises';
import {parseArgs} from 'node:util';
import {rpc,request} from '../tests/http.mjs';

const {positionals:[root,snapshot],values:{runs,pipe,inspect,change}}=parseArgs({allowPositionals:true,options:{
  runs:{type:'string',default:'20'},pipe:{type:'boolean'},inspect:{type:'string'},change:{type:'string'}
}});
const count=Number(runs);
if(!root||!Number.isInteger(count)||count<1||pipe&&!snapshot)throw Error('storage.mjs APP [SNAPSHOT] [--pipe] [--inspect TEXT] [--runs N] [--change EDIT.json]');
const bin=process.env.LIVEPAGE_BIN??resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const changes=change?JSON.parse(readFileSync(change,'utf8')):null;
const now=()=>performance.now();
const elapsed=start=>+(now()-start).toFixed(1);
function counter(name){
  try{return readFileSync(join('/sys/fs/cgroup',name),'utf8').trim()}catch{return null}
}
function pod(){
  const values={};
  for(const field of ['memory.current','memory.peak','memory.high','memory.max','cpu.max','cpu.stat','memory.events','io.stat']){
    const value=counter(field);
    if(value!==null)values[field]=value;
  }
  return Object.keys(values).length?values:null;
}
async function trial(){
  const start=now();
  const child=spawn(bin,['serve',resolve(root),'--template','--json',...(snapshot?['--snapshot',pipe?'-':resolve(snapshot)]:[])],{
    env:{...process.env,LIVEPAGE_BROWSER_WARM:inspect?'1':'0'},stdio:[pipe?'pipe':'ignore','pipe','inherit']
  });
  const exit=once(child,'exit');
  try{
    const line=once(createInterface({input:child.stdout}),'line',{signal:AbortSignal.timeout(90000)});
    const ready=Promise.race([line,exit.then(()=>{throw Error('pool exited before it was ready')})]);
    const [[data]]=await Promise.all([ready,pipe?pipeline(createReadStream(snapshot),child.stdin):null]);
    const admin=JSON.parse(data);
    if(!admin.url)throw Error(admin.error??'missing service address');
    const sample={ready:elapsed(start)};
    const workspace=await rpc(admin,'workspaces',{});
    sample.workspace=elapsed(start);
    if(inspect){
      const view=await rpc(workspace,'preview',{sandbox:true,expect:inspect,waitMs:5000});
      if(view.error||view.ok===false||view.revision!==0)throw Error(view.error??'inspection failed');
      sample.visible=elapsed(start);
    }
    // The default new file exercises a graph membership change and full sync.
    const save=now();
    const reply=await rpc(workspace,'editor/draft',{base:0,changes:changes??{['src/lp-storage-'+workspace.id+'.ts']:'export const example = 7 * 6;'}});
    if(reply.savedRevision!==1)throw Error('save failed');
    sample.save=elapsed(save);
    if(!(await request(admin,'DELETE workspaces/'+workspace.id)).ok)throw Error('close failed');
    return sample;
  }finally{
    if(child.exitCode===null&&child.signalCode===null)child.kill();
    await exit;
  }
}
const samples=[],before=pod();
const first=await trial();
for(let i=0;i<count;i++)samples.push(await trial());
const p95={};
for(const field of Object.keys(first)){
  const sorted=samples.map(s=>s[field]).sort((a,b)=>a-b);
  if(count>=20)p95[field]=sorted[Math.ceil(.95*count)-1];
}
console.log(JSON.stringify({mode:pipe?'pipe':snapshot?'file':'checkout',before,after:pod(),first,p95,samples}));
