import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,readdir,rm,writeFile} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {setTimeout as delay} from 'node:timers/promises';
import {rpc,request} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
async function service(t,env={},source){
  const dir=await mkdtemp(join(tmpdir(),'lp-sandbox-'));
  await writeFile(join(dir,'main.ts'),source??`export default (root:HTMLElement)=>{
    root.innerHTML='<h1>'+(localStorage.seen?'leak':'clean')+'</h1>';
    localStorage.seen='yes';
    setTimeout(()=>{root.querySelector('h1').textContent='live'},500);
  }`);
  const child=spawn(bin,['serve',dir,'--pool','--entry','main.ts'],{
    stdio:['ignore','pipe','inherit'],
    env:{...process.env,TMPDIR:dir,PATH:dir,LIVEPAGE_STORE:join(dir,'store'),LIVEPAGE_MAX_WORKSPACES:'2',...env}
  });
  t.after(async()=>{
    if(child.exitCode===null&&!child.killed){const done=once(child,'exit');child.kill();await done}
    try{
      for(let i=0;(await readdir(dir)).some(name=>name.startsWith('.tmp'));i++){
        assert(i<100,'browser profile survived service shutdown');
        await delay(50);
      }
    }finally{await rm(dir,{recursive:true,force:true})}
  });
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  return {...admin,hasBrowser:async()=>(await readdir(dir)).some(name=>name.startsWith('.tmp'))};
}

test('one prewarmed inspector reads live DOM, applies edits and isolates workspaces without Node',async t=>{
  const admin=await service(t);
  const a=await rpc(admin,'workspaces',{});
  const b=await rpc(admin,'workspaces',{});
  const query={sandbox:true,selector:'h1'};
  for(let i=0;!(await rpc(a,'preview',{})).inspectorReady;i++){
    assert(i<600,'inspector did not prewarm');
    await delay(50);
  }
  assert.equal(await admin.hasBrowser(),true);
  assert.equal((await rpc(b,'preview',{})).inspectorReady,undefined);
  // A mounted template runs timers before the first DOM query.
  await delay(600);
  assert.equal((await rpc(a,'preview',query)).text,'live');
  await rpc(a,'editor/draft',{base:0,changes:{'main.ts':"export default el=>{el.innerHTML='<h1>Changed</h1>'}"}});
  assert.equal((await rpc(a,'preview',{})).inspectorReady,undefined);
  const changed=await rpc(a,'preview',query);
  assert.equal((await rpc(a,'preview',{})).inspectorReady,true);
  assert.equal(changed.text,'Changed');
  assert.equal(changed.revision,1);
  assert.equal((await rpc(b,'preview',query)).text,'clean');
  const shot=await rpc(a,'preview',{...query,screenshot:true});
  assert.equal(Buffer.from(shot.png,'base64').subarray(1,4).toString(),'PNG');
  assert.equal((await rpc(a,'preview',{})).clients,0);
});

test('workspace budget rejects excess creation and returns a slot on close',async t=>{
  const admin=await service(t);
  const [a,b]=await Promise.all([rpc(admin,'workspaces',{}),rpc(admin,'workspaces',{})]);
  assert.equal((await request(admin,'workspaces',{})).status,503);
  assert.equal((await request(admin,'DELETE workspaces/'+a.id)).status,204);
  assert.notEqual((await rpc(admin,'workspaces',{})).id,b.id);
});

test('on-demand mode skips startup and releases the browser after use',async t=>{
  const admin=await service(t,{LIVEPAGE_BROWSER_WARM:'0'});
  const a=await rpc(admin,'workspaces',{});
  assert.equal(await admin.hasBrowser(),false);
  assert.equal((await rpc(a,'preview',{selector:'h1',sandbox:true})).text,'clean');
  assert.equal(await admin.hasBrowser(),true);
  for(let i=0;await admin.hasBrowser();i++){
    assert(i<140,'idle browser did not exit');
    await delay(50);
  }
  assert.equal((await rpc(a,'preview',{})).inspectorReady,undefined);
});

test('prewarming waits for a deferred first render and settled reads see later changes',async t=>{
  const admin=await service(t,{},`export default root=>{
    setTimeout(()=>{root.innerHTML='<h1>Mounted</h1><button>Change</button>';
      root.querySelector('button').onclick=()=>setTimeout(()=>{root.querySelector('h1').textContent='Updated'},100);
    },120);
  }`);
  const w=await rpc(admin,'workspaces',{});
  for(let i=0;!(await rpc(w,'preview',{})).inspectorReady;i++){
    assert(i<600,'inspector did not prewarm');
    await delay(25);
  }
  const query={sandbox:true,selector:'h1'};
  assert.equal((await rpc(w,'preview',query)).text,'Mounted');
  const other=await rpc(admin,'workspaces',{});
  assert.equal((await request(admin,'DELETE workspaces/'+other.id)).status,204);
  assert.equal((await rpc(w,'preview',{})).inspectorReady,true);
  await rpc(w,'preview',{...query,steps:[{click:'button'}]});
  assert.equal((await rpc(w,'preview',{...query,expect:'Updated',waitMs:2000})).text,'Updated');
  assert.equal((await rpc(w,'preview',query)).text,'Updated');
});

test('the next sandbox gets a clean preloaded origin after an inspected lease',async t=>{
  const admin=await service(t);
  // The inspector follows its owner even when other workspaces stay open.
  await rpc(admin,'workspaces',{id:'resident'});
  for(let i=0;i<2;i++){
    const a=await rpc(admin,'workspaces',{});
    for(let j=0;!(await rpc(a,'preview',{})).inspectorReady;j++){
      assert(j<300,'new inspector did not prewarm');
      await delay(50);
    }
    const view=await rpc(a,'preview',{selector:'h1',sandbox:true});
    assert(['clean','live'].includes(view.text));
    assert.equal((await request(admin,'DELETE workspaces/'+a.id)).status,204);
  }
});

test('idle warm pool hands its mounted page to the first writable workspace',async t=>{
  const admin=await service(t);
  // Outlive the old 15 s idle expiry. The template increments its timer
  // while waiting. A freshly created origin would still read "clean".
  await delay(16500);
  const w=await rpc(admin,'workspaces',{files:['main.ts']});
  assert.ok(w.directory);
  assert.equal((await rpc(w,'preview',{})).inspectorReady,true);
  assert.equal((await rpc(w,'preview',{sandbox:true,selector:'h1'})).text,'live');
  assert.ok((await request(admin,'DELETE workspaces/'+w.id)).ok);
});

test('a rejected writable workspace leaves the next origin eligible for warmup',async t=>{
  const admin=await service(t);
  assert.equal((await request(admin,'workspaces',{files:['../escape.ts']})).status,400);
  const next=await rpc(admin,'workspaces',{});
  for(let i=0;!(await rpc(next,'preview',{})).inspectorReady;i++){
    assert(i<300,'rejected checkout blocked the next warmup');
    await delay(50);
  }
  const view=await rpc(next,'preview',{sandbox:true,selector:'h1'});
  assert(['clean','live'].includes(view.text));
});

test('immediate replacements see fresh content without polling for readiness',async t=>{
  const admin=await service(t,{},`export default root=>{
    root.innerHTML='<h1>fresh</h1><button>change</button>';
    root.querySelector('button').onclick=()=>root.querySelector('h1').textContent='private';
  }`);
  const [first,resident]=await rpc(admin,'workspaces',{count:2});
  const query={sandbox:true,selector:'h1',expect:'fresh',waitMs:3000};
  for(let i=0;i<5;i++){
    const w=i===0?first:await rpc(admin,'workspaces',{});
    assert.equal((await rpc(w,'preview',query)).text,'fresh');
    const changed=await rpc(w,'preview',{...query,steps:[{click:'button'}],expect:'private'});
    assert.equal(changed.text,'private');
    assert.equal((await request(admin,'DELETE workspaces/'+w.id)).status,204);
  }
  assert.equal((await rpc(resident,'preview',query)).text,'fresh');
});
