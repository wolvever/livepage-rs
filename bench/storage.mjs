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

const {positionals:[root,cacheFile],values:{runs,pipe,inspect,change,workspace:immediate}}=parseArgs({allowPositionals:true,options:{
  workspace:{type:'boolean'},runs:{type:'string',default:'20'},pipe:{type:'boolean'},inspect:{type:'string'},change:{type:'string'}
}});
const count=Number(runs);
if(!root||!Number.isInteger(count)||count<1||pipe&&!cacheFile)throw Error('storage.mjs APP [CACHE_FILE] [--workspace] [--pipe] [--inspect TEXT] [--runs N] [--change EDIT.json]');
const bin=process.env.LIVEPAGE_BIN??resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const profile=process.env.LIVEPAGE_NFS_ROOT;
if(profile&&pipe)throw Error('Use a file for the NFS mock. The parent reads stdin outside LivePage.');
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
const args=['serve',resolve(root),'--json'];
if(!immediate)args.push('--pool');
else if(!cacheFile)args.push('--workspace');
if(cacheFile)args.push('--cache',pipe?'-':resolve(cacheFile));

async function trial(){
  const start=now();
  const child=spawn(bin,args,{
    env:{...process.env,LIVEPAGE_BROWSER_WARM:inspect?'1':'0'},stdio:[pipe?'pipe':'ignore','pipe',profile?'pipe':'inherit']
  });
  const exit=once(child,profile?'close':'exit');
  const io={};
  if(profile)createInterface({input:child.stderr}).on('line',line=>{
    if(!line.startsWith('livepage-io '))return console.error(line);
    const {stage,...counts}=JSON.parse(line.slice('livepage-io '.length));
    io[stage]=counts;
  });
  try{
    const line=once(createInterface({input:child.stdout}),'line',{signal:AbortSignal.timeout(profile?900000:90000)});
    const ready=Promise.race([line,exit.then(()=>{throw Error('pool exited before it was ready')})]);
    const [[data]]=await Promise.all([ready,pipe?pipeline(createReadStream(cacheFile),child.stdin):null]);
    const admin=JSON.parse(data);
    if(!admin.url)throw Error(admin.error??'missing service address');
    const sample={ready:elapsed(start)};
    const workspace=immediate?admin.workspace:await rpc(admin,'workspaces',{});
    if(!workspace?.previewUrl)throw Error('missing workspace');
    sample.workspace=elapsed(start);
    if(inspect){
      const view=await rpc(workspace,'preview',{sandbox:true,expect:inspect,waitMs:5000});
      if(view.error||view.ok===false||view.revision!==0)throw Error(view.error??'inspection failed');
      sample.visible=elapsed(start);
    }
    // A standalone source addition should commit without starting Vite.
    const save=now();
    const reply=await rpc(workspace,'editor/draft',{base:0,changes:changes??{['src/lp-storage-'+workspace.id+'.ts']:'export const example = 7 * 6;'}});
    if(reply.savedRevision!==1)throw Error('save failed');
    sample.save=elapsed(save);
    if(!(await request(admin,'DELETE workspaces/'+workspace.id)).ok)throw Error('close failed');
    if(profile)sample.io=io;
    return sample;
  }finally{
    if(child.exitCode===null&&child.signalCode===null)child.kill();
    await exit;
  }
}
async function measure(){
  const sample=await trial();
  if(profile&&(!sample.io.cache||!sample.io.edit))
    throw Error('Missing NFS counters. Build livepage with --features bench-nfs.');
  return sample;
}
const samples=[],before=pod();
const first=await measure();
for(let i=0;i<count;i++)samples.push(await measure());
const p95={};
for(const field of Object.keys(first)){
  if(field==='io')continue;
  const sorted=samples.map(s=>s[field]).sort((a,b)=>a-b);
  if(count>=20)p95[field]=sorted[Math.ceil(.95*count)-1];
}
console.log(JSON.stringify({mode:pipe?'pipe':cacheFile?'file':'checkout',before,after:pod(),first,p95,samples}));
