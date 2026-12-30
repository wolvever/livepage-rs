import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {mkdtemp,readdir,rm,writeFile} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {setTimeout as delay} from 'node:timers/promises';
import {chromium} from 'playwright-core';
import {rpc,request} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

async function service(t,extra=''){
  const dir=await mkdtemp(join(tmpdir(),'lp-inspect-'));
  await writeFile(join(dir,'main.ts'),`export default root=>{
    root.innerHTML='<h1>Ready</h1><button>Advance</button><div id="empty" hidden></div>';
    root.querySelector('button').onclick=()=>root.querySelector('h1').textContent='Changed';
    ${extra}
  }`);
  const child=spawn(bin,['serve',dir,'--pool','--entry','main.ts'],{
    stdio:['ignore','pipe','inherit'],
    env:{...process.env,TMPDIR:dir,LIVEPAGE_STORE:join(dir,'store'),LIVEPAGE_BROWSER_WARM:'0'}
  });
  const exited=once(child,'exit');
  const hasBrowser=async()=>(await readdir(dir)).some(name=>name.endsWith('.noindex'));
  t.after(async()=>{
    child.kill();
    await exited;
    for(let i=0;i<100&&await hasBrowser();i++)await delay(50);
    await rm(dir,{recursive:true,force:true,maxRetries:3});
  });
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  return {admin,workspace:await rpc(admin,'workspaces',{}),hasBrowser};
}

const advance={sandbox:true,selector:'h1',steps:[{click:'button'}],expect:'Changed'};
test('a rejected screenshot crop preserves the interactive sandbox page',async t=>{
  const {workspace:w}=await service(t);
  assert.equal((await rpc(w,'preview',advance)).text,'Changed');
  const crop=await request(w,'preview',{sandbox:true,selector:'#empty',screenshot:true});
  assert.equal(crop.status,409);
  assert.match(await crop.text(),/empty bounds/);
  assert.equal((await rpc(w,'preview',{sandbox:true,selector:'h1'})).text,'Changed');
});

test('closing an interactive workspace releases on-demand Chrome without the action timeout',async t=>{
  const {workspace:w,admin,hasBrowser}=await service(t);
  assert.equal((await rpc(w,'preview',advance)).text,'Changed');
  assert(await hasBrowser());
  assert.equal((await request(admin,'DELETE workspaces/'+w.id)).status,204);
  for(let i=0;i<80&&await hasBrowser();i++)await delay(50);
  assert.equal(await hasBrowser(),false);
});

test('a queued inspection of a closed workspace does not replace another active tab',async t=>{
  const {workspace:w,admin}=await service(t);
  const next=await rpc(admin,'workspaces',{});
  assert.equal((await rpc(w,'preview',advance)).text,'Changed');
  const checking=rpc(w,'preview',{sandbox:true,selector:'h1',waitMs:900});
  await delay(100);
  // Actions keep a completion receipt even if the workspace closes.
  const queued=request(next,'preview',advance);
  await delay(100);
  assert.equal((await request(admin,'DELETE workspaces/'+next.id)).status,204);
  assert.equal((await checking).text,'Changed');
  const res=await queued;
  assert.equal(res.status,409);
  assert.match(await res.text(),/workspace closed/);
  assert.equal((await rpc(w,'preview',{sandbox:true,selector:'h1'})).text,'Changed');
});

test('a control in a transparent ancestor cannot be inspected as visible or clicked',async t=>{
  const {workspace:w}=await service(t);
  const source=`export default root=>{
    root.innerHTML='<section style="opacity:0"><button>Hidden</button></section><h1>Ready</h1>';
    root.querySelector('button').onclick=()=>root.querySelector('h1').textContent='Changed';
  }`;
  await rpc(w,'editor/draft',{base:0,changes:{'main.ts':source}});
  const info=await rpc(w,'preview',{sandbox:true,selector:'button'});
  assert.equal(info.visible,false);
  const action=await rpc(w,'preview',{...advance,waitMs:0});
  assert.equal(action.started,false);
  assert.equal(action.completed,0);
  assert.match(action.error,/hidden or disabled/);
  assert.equal((await rpc(w,'preview',{sandbox:true,selector:'h1'})).text,'Ready');
});

async function viewer(t){
  const {workspace:w}=await service(t);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(w.previewUrl);
  await page.waitForSelector('h1',{timeout:5000});
  for(let n=0;n<100;n++){
    const {viewers}=await rpc(w,'preview',{});
    if(viewers.length===1)return {w,id:viewers[0],page};
    await delay(20);
  }
  assert.fail('no viewer');
}

test('large escaped diagnostics retain the newest issue within the report budget',async t=>{
  const {w,id,page}=await viewer(t);
  await page.evaluate(()=>{
    for(let i=0;i<8;i++)console.error('issue-'+i+String.fromCharCode(0).repeat(480));
  });
  for(let n=0;n<80;n++){
    const report=(await rpc(w,'preview',{})).diagnostics?.[id];
    if(report?.issues.at(-1)?.startsWith('issue-7')){
      assert(Buffer.byteLength(JSON.stringify(report))<=16384);
      return;
    }
    await delay(25);
  }
  assert.fail('latest error was dropped');
});

test('a canceled inspection leaves the connected viewer available for the next query',async t=>{
  const {w,id,page}=await viewer(t);
  await page.evaluate(()=>{
    const inspect=window.livepageInspect;
    window.livepageInspect=query=>{
      if(query?.expect==='Late')window.pendingCheck=true;
      return inspect(query);
    };
  });
  const cancel=new AbortController();
  const pending=fetch(w.url+'v2/preview',{
    method:'POST',headers:{authorization:'Bearer '+w.token,'content-type':'application/json'},
    body:JSON.stringify({selector:'h1',viewer:id,expect:'Late',waitMs:5000}),signal:cancel.signal
  });
  await page.waitForFunction(()=>window.pendingCheck,null,{timeout:3000});
  cancel.abort();
  await assert.rejects(pending,{name:'AbortError'});
  await delay(100);
  await page.locator('h1').evaluate(el=>el.textContent='Late');
  const result=await rpc(w,'preview',{selector:'h1',viewer:id});
  assert.equal(result.text,'Late');
});

test('a pending web font does not block a fresh screenshot or the next action',async t=>{
  const server=createServer(()=>{});
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  t.after(()=>{server.closeAllConnections();server.close()});
  const {workspace:w}=await service(t,`
    const font=new FontFace('Pending','url(http://127.0.0.1:${server.address().port}/pending.woff2)');
    document.fonts.add(font);
    font.load().catch(()=>{});
  `);
  const shot=await rpc(w,'preview',{sandbox:true,selector:'h1',screenshot:true});
  assert.equal(shot.fontsPending,true);
  assert.equal(Buffer.from(shot.png,'base64').subarray(1,4).toString(),'PNG');
  assert.equal((await rpc(w,'preview',advance)).text,'Changed');
});

test('screenshots distinguish pending font styles from a completed swap',async t=>{
  const {workspace:w}=await service(t,`
    const sheet=document.createElement('link');
    sheet.rel='stylesheet';
    sheet.media='print';
    sheet.dataset.lpFont='';
    document.head.append(sheet);
    root.querySelector('button').onclick=()=>sheet.media='all';
  `);
  const shot={sandbox:true,selector:'h1',screenshot:true};
  assert.equal((await rpc(w,'preview',shot)).fontsPending,true);
  assert(!(await rpc(w,'preview',{...shot,steps:[{click:'button'}]})).fontsPending);
});

test('a resized viewport and an element crop keep their exact pixel sizes',async t=>{
  const {workspace:w}=await service(t,`
    root.querySelector('h1').style.cssText='margin:0;width:144px;height:48px';
  `);
  const size=async selector=>{
    const shot=await rpc(w,'preview',{sandbox:true,viewport:[720,480],screenshot:true,selector});
    const png=Buffer.from(shot.png,'base64');
    return [png.readUInt32BE(16),png.readUInt32BE(20)];
  };
  assert.deepEqual(await size(),[720,480]);
  assert.deepEqual(await size('h1'),[144,48]);
});
