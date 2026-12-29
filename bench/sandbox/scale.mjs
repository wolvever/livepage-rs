// Run on an installed, disposable checkout. See README.md for the fixture.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
import {once} from 'node:events';
import {mkdtempSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {setTimeout as wait} from 'node:timers/promises';
import {pathToFileURL} from 'node:url';
import {memory} from '../../scripts/memory.mjs';
import {request,rpc} from '../../tests/http.mjs';

const [fixture,root,bin,cache,...sizes]=process.argv.slice(2);
if(!cache)throw Error('Expected FIXTURE APP LIVEPAGE CACHE [WORKSPACE_COUNTS...]');
const {file,selector,edit}=await import(pathToFileURL(resolve(fixture)));
const original=readFileSync(join(root,file),'utf8');
const samples=Number(process.env.SAMPLES??20);
assert(Number.isSafeInteger(samples)&&samples>0);
const now=()=>performance.now();
const elapsed=t=>+(now()-t).toFixed(3);
let digest;
async function one(size){
  assert(Number.isSafeInteger(size)&&size>0);
  const dir=mkdtempSync(join(tmpdir(),'lp-scale-'));
  const started=now();
  const pool=spawn(resolve(bin),['serve',resolve(root),'--pool','--cache',resolve(cache)],{
    env:{...process.env,LIVEPAGE_STORE:dir,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_CACHE_DIR:join(dir,'cache')},
    stdio:['ignore','pipe','inherit']
  });
  const exit=once(pool,'exit');
  const report=data=>console.log(JSON.stringify({size,...data}));
  const usage=()=>{
    // A renderer may exit while the process tree is sampled.
    for(let i=0;;i++){
      try{return memory(pool.pid)[0]}
      catch(e){if(i>=3||!e.stderr?.toString().includes('ProcessLookupError'))throw e}
    }
  };
  const spaces=[];
  const phase=async(kind,count,parallel,job)=>{
    const before=usage(),times=[],busy=[];
    const started=now();
    await Promise.all(Array.from({length:parallel},async(_,lane)=>{
      for(let n=lane;n<count;n+=parallel){
        const t=now();
        const ok=await job(n,lane);
        (ok===false?busy:times).push(elapsed(t));
      }
    }));
    const ms=elapsed(started),after=usage();
    assert.equal(times.length+busy.length,count);
    assert(times.length>0);
    report({kind,count:times.length,busy,parallel,ms,cpuMs:kind==='close'||after.cpuMs<before.cpuMs?null:after.cpuMs-before.cpuMs,processes:after.n,
      mib:after.physicalMiB??after.rssMiB,times});
  };
  try{
    const [line]=await Promise.race([once(pool.stdout,'data',{signal:AbortSignal.timeout(20000)}),
      exit.then(()=>{throw Error('Pool exited')})]);
    const admin=JSON.parse(line);
    report({kind:'empty',readyMs:elapsed(started),...usage()});
    const width=Math.min(16,size);
    await phase('create',size,width,async i=>{
      spaces[i]={...await rpc(admin,'workspaces',{}),rev:0};
    });
    assert.equal(new Set(spaces.map(w=>w.id)).size,size);
    await wait(150);
    report({kind:'idle',...usage()});
    await phase('status',Math.max(128,size),8,async i=>{
      const v=await rpc(spaces[i%size],'preview',{});
      assert.equal(v.savedRevision,0);
      assert.equal(v.engine,'vite');
    });
    for(const parallel of [1,4]){
      await phase('download',20,parallel,async i=>{
        const res=await request(spaces[i%size],'build',{base:0},{accept:'application/zip'});
        assert.equal(res.status,200);
        const data=Buffer.from(await res.arrayBuffer());
        assert.equal(data.readUInt32LE(0),0x04034b50);
        const hash=createHash('sha256').update(data).digest('hex');
        digest??=hash;
        assert.equal(hash,digest);
      });
    }
    let version=0;
    async function save(w,stress=false){
      const seq=++version;
      const {source,text}=edit(original,'text',seq);
      const response=await request(w,'editor/draft',{base:w.rev,changes:{[file]:source}});
      if(stress&&response.status===503){
        await response.arrayBuffer();
        return false;
      }
      assert.equal(response.status,200);
      const v=await response.json();
      w.version=seq;
      assert.equal(v.savedRevision,++w.rev);
      assert(!v.error);
      w.text=text;
      return text;
    }
    // Touch every private overlay once before measuring repeated saves.
    await phase('fanout',size,width,async i=>save(spaces[i]));
    const widths=size>=1000?[1,2,4,8,16,32,64,128]:[1,8,32];
    for(const parallel of widths.filter(n=>n<=size)){
      await phase('save',size>=1000?Math.max(256,8*parallel):128,parallel,async(_,lane)=>save(spaces[lane],true));
    }
    const current=spaces[0];
    const inspect=async text=>{
      const v=await rpc(current,'preview',{sandbox:true,selector,expect:text,waitMs:5000});
      assert(v.ok&&v.text===text,'Chrome text mismatch');
      assert.equal(v.savedRevision,current.rev);
    };
    await phase('firstChrome',1,1,()=>inspect(current.text));
    await phase('inspect',samples,1,()=>inspect(current.text));
    await phase('visibleSave',samples,1,async()=>inspect(await save(current)));
    await phase('close',size,width,async i=>{
      assert.equal((await request(admin,'DELETE workspaces/'+spaces[i].id)).status,204);
    });
    await wait(350);
    report({kind:'closed',...usage()});
    // Reopen both ends of the pool. Check the entire source, even when
    // the API returns only its first 16,000 characters.
    for(const i of new Set([0,size-1])){
      const item=spaces[i];
      const w=await rpc(admin,'workspaces',{id:item.id});
      const state=await rpc(w,'preview',{});
      assert.equal(state.savedRevision,item.rev);
      const {sha256}=await rpc(w,'GET source',{path:file});
      const {source}=edit(original,'text',item.version);
      assert.equal(sha256,createHash('sha256').update(source).digest('hex'));
      assert.equal((await request(admin,'DELETE workspaces/'+w.id)).status,204);
    }
  }finally{
    if(pool.exitCode===null&&pool.signalCode===null)pool.kill();
    await exit;
    rmSync(dir,{recursive:true,force:true,maxRetries:4});
  }
}
for(const size of sizes.length?sizes.map(Number):[1,10,100,1000])await one(size);
