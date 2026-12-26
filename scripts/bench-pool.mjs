// Node 24, Chrome, release binary. ROOT ENTRY MODULE UNIQUE_H1 [COUNT] [--files] [--paired]
import {openBrowser} from './headless.mjs';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {request} from 'node:http';
import {json} from 'node:stream/consumers';
import {tmpdir} from 'node:os';
import {mkdtemp, rm, readFile, writeFile, readdir, stat} from 'node:fs/promises';
import {resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import assert from 'node:assert/strict';
import {memory, physical} from './memory.mjs';

const [root, entry, path, heading, count = '1000'] = process.argv.slice(2);
const direct=process.argv.includes('--files');
const n = Number(count);
const concurrency = Math.min(n, 16);
const source = await readFile(resolve(root, path), 'utf8');
assert.equal(source.split(heading).length, 2);
const bin = resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'release/livepage');
const now = () => performance.now();
const round = value => Math.round(value * 1000) / 1000;
const report = {api:2,direct,n, sync:'full', concurrency, node:process.version, sourceBytes:Buffer.byteLength(source)};
// Same phase boundaries for wall time and process CPU. The load generator
// is measured separately, including HTTP and WebSocket verification.
function checkpoint(pool,browser){
  const [server,viewer]=memory(pool,browser);
  const {user,system}=process.cpuUsage();
  return {wall:now(),cpu:[server.cpuMs,viewer.cpuMs,Math.round((user+system)/1000)],tree:[server,viewer]};
}
function interval(a,b){
  const [server,browser,driver]=b.cpu.map((v,i)=>v-a.cpu[i]);
  return {wallMs:round(b.wall-a.wall),serverMs:server,browserMs:browser,driverMs:driver};
}
const workspaces = [], sockets = [], saved = [];

async function snapshot() {
  const dir = resolve(root, '.livepage-cache');
  const items = await readdir(dir).catch(e => {if (e.code === 'ENOENT') return []; throw e;});
  return Promise.all(items.sort().map(async file => {
    const {ino, size, mtimeMs} = await stat(resolve(dir, file));
    return {ino, size, mtimeMs};
  }));
}

async function batch(fn) {
  const start = now(), times = [];
  let next = 0;
  await Promise.all(Array.from({length:concurrency}, async () => {
    while (next < n) {
      const i = next++, t = now();
      await fn(i);
      times.push(now() - t);
    }
  }));
  const totalMs = round(now() - start);
  times.sort((a,b) => a - b);
  const pct = p => round(times[Math.ceil(n * p) - 1]);
  return {totalMs, p50Ms:pct(.5), p95Ms:pct(.95), p99Ms:pct(.99)};
}

async function api(workspace, route, method = 'GET', body) {
  const headers = route === 'template.json' ? {} : {
    authorization:'Bearer ' + workspace.token, 'content-type':'application/json',
  };
  // Reuse the control connection. Avoid retaining an HTTP pool for each origin.
  const req = request(workspace.url + (route!=='template.json'?'v2/':'') + route, {method, headers, agent:workspace.id ? false : undefined});
  const reply = once(req, 'response');
  req.end(body && JSON.stringify(body));
  const [res] = await reply;
  assert(res.statusCode >= 200 && res.statusCode < 300, route + ' failed: ' + res.statusCode);
  if (res.statusCode === 204) res.resume();
  else return json(res);
}

const label = i => 'Workspace-' + String(i).padStart(6, '0') + '-ready';
const receive = async socket => {
  const [event] = await once(socket, 'message', {signal:AbortSignal.timeout(30000)});
  return JSON.parse(event.data);
};

async function connect(i) {
  const {url} = workspaces[i];
  const socket = new WebSocket(url.replace('http:', 'ws:') + 'events', {headers:{Origin:new URL(url).origin}});
  sockets[i] = socket;
  const first = await receive(socket);
  assert(first.template);
  const frame = await api(workspaces[i], 'template.json');
  assert.equal(frame.revision, 0);
  assert(frame.changes[path].code.includes(heading));
  // Protocol clients confirm receipt only. Chrome below checks the rendered DOM.
  socket.send('{"revision":0}');
}

async function edit(i) {
  const next = receive(sockets[i]);
  const text=source.replace(heading,label(i));
  if(direct) {
    await writeFile(resolve(workspaces[i].directory,path),text);
  }else{
    const response=await api(workspaces[i],'editor/draft','POST',{base:0,changes:{[path]:text}});
    assert.equal(response.error,null);
    assert.equal(response.savedRevision,1);
  }
  const patch = await next;
  // An ordinary file save can briefly expose a truncated file. That invalid
  // draft consumes a revision but must never appear as a patch or checkpoint.
  if(direct)assert(Number.isSafeInteger(patch.revision)&&patch.revision>=1);
  else assert.equal(patch.revision,1);
  saved[i]=patch.revision;
  assert.deepEqual(Object.keys(patch.changes), [path]);
  assert(patch.changes[path].code.includes(label(i)));
  assert.equal(patch.css, null);
  sockets[i].send(JSON.stringify({revision:saved[i]}));
}

report.cache = await snapshot();
const store=await mkdtemp(resolve(tmpdir(),'livepage-pool-'));
const launch=()=>spawn(bin,['serve',root,'--template','--entry',entry],{env:{...process.env,LIVEPAGE_STORE:store},stdio:['ignore','pipe','inherit']});
const start = now();
let pool=launch();
let browser;
try {
  const [data] = await Promise.race([
    once(pool.stdout, 'data', {signal:AbortSignal.timeout(60000)}),
    once(pool, 'exit').then(([code]) => assert.fail('pool exited with code ' + code)),
  ]);
  const admin = JSON.parse(data);
  report.startupMs = round(now() - start);
  report.create = await batch(async i => {
    workspaces[i] = await api(admin, 'workspaces', 'POST', direct?{files:[path]}:undefined);
  });
  report.spawnToAllCreatedMs = round(now() - start);
  assert.equal(new Set(workspaces.map(w => w.url)).size, n);
  report.verify = await batch(async i => {
    const state = await api(workspaces[i], 'preview','POST',{});
    if(direct)assert.equal(await readFile(resolve(workspaces[i].directory,path),'utf8'),source);
    assert.equal(state.revision, 0);
    assert.equal(state.error, null);
  });
  report.spawnToAllVerifiedMs = round(now() - start);
  [report.afterStartup] = memory(pool.pid);
  await delay(2200); // let the optional Node worker exit
  [report.idle] = memory(pool.pid);

  browser = await openBrowser();
  report.chrome = browser.version();
  const system = await browser.newBrowserCDPSession();
  const pid = (await system.send('SystemInfo.getProcessInfo')).processInfo.find(p => p.type === 'browser').id;
  const page = await browser.newPage({viewport:{width:1280,height:720}});
  await page.route('**/*', r => new URL(r.request().url()).hostname === '127.0.0.1' ? r.continue() : r.abort());
  await page.addInitScript(() => {
    const observer = new MutationObserver(() => {
      if (!document.querySelector('h1')?.textContent.trim()) return;
      observer.disconnect();
      window.domMs = performance.now();
      requestAnimationFrame(() => requestAnimationFrame(() => { window.frameMs = performance.now(); }));
    });
    observer.observe(document, {subtree:true, childList:true, characterData:true});
  });
  const pair=process.argv.includes('--paired')?await api(workspaces[0],'viewers','POST',{}):null;
  await page.goto(pair?.url??workspaces[0].url);
  // Some headless shells do not schedule animation frames. Never substitute a timer for paint.
  await page.waitForFunction(h => window.domMs && (window.frameMs || performance.now()-window.domMs>500) &&
    document.querySelector('h1')?.textContent.trim() === h, heading, {polling:20});
  report.page = await page.evaluate(() => ({
    domMs:window.domMs, twoFramesMs:window.frameMs??null,
    font:getComputedStyle(document.querySelector('h1')).fontSize,
    icons:document.querySelectorAll('svg').length, inputs:document.querySelectorAll('input').length,
  }));
  await delay(400);
  report.oneTab = memory(pool.pid, pid);
  report.connect = await batch(connect);
  const connected=checkpoint(pool.pid,pid);
  report.connected = connected.tree;
  report.editToPatch = await batch(edit);
  await page.waitForFunction(h => document.querySelector('h1').textContent.trim() === h, label(0), {polling:20});
  await batch(async i => {
    const state = await api(workspaces[i], 'preview','POST',{});
    assert.equal(state.savedRevision,saved[i]);
    assert.equal(state.revision,saved[i]);
    assert.equal(state.clients, i === 0 ? 2 : 1);
    assert.equal(state.displayed,saved[i]);
    assert.equal(state.error, null);
  });
  report.intermediateRevisions=saved.reduce((sum,rev)=>sum+rev-1,0);
  const edited=checkpoint(pool.pid,pid);
  report.edited = edited.tree;
  report.saveAndVerifyCpu=interval(connected,edited);
  if(direct) report.checkoutBytes=Buffer.byteLength(source.replace(heading,label(0)))*n;
  report.driverAfterSavesMiB=physical(String(process.pid));
  const journal = async () => (await Promise.all((await readdir(store)).filter(f=>f.includes('.sqlite')&&!f.endsWith('-shm')).sort().map(async name=>{
    const {size,mtimeMs}=await stat(resolve(store,name));
    return {name,size,mtimeMs};
  })));
  if(pair){
    const samples=[];
    for(let i=0;i<30;i++){
      const start=now();
      const result=await api(workspaces[0],'preview','POST',{viewer:pair.viewer,selector:'h1'});
      samples.push(now()-start);
      assert.equal(result.text,label(0));
    }
    samples.sort((a,b)=>a-b);
    const status=await api(workspaces[0],'preview','POST',{});
    const diagnostics=status.diagnostics?.[pair.viewer];
    report.paired={p50Ms:round(samples[14]),p95Ms:round(samples[28]),
      version:diagnostics?.environment.version,issues:diagnostics?.issues.length};
  }
  const beforeDraft = await journal();
  report.draftToPatch=await batch(async i=>{
    const next=receive(sockets[i]);
    const result=await api(workspaces[i],'editor/draft','POST',{
      base:saved[i],changes:{[path]:{append:'\n/* transient',tail:' */'}}
    });
    assert.equal(result.revision,saved[i]+1);
    assert.equal(result.savedRevision,saved[i]);
    assert.equal(result.error,null);
    const patch=await next;
    assert.equal(patch.revision,result.revision);
    assert.equal(patch.incomplete,true);
    sockets[i].send(JSON.stringify({revision:result.revision}));
  });
  assert.deepEqual(await journal(),beforeDraft);
  const drafting=checkpoint(pool.pid,pid);
  report.drafting=drafting.tree;
  report.draftCpu=interval(edited,drafting);
  report.poolPeakMiB=physical('--peak', String(pool.pid));
  report.driverPhysicalMiB = physical(String(process.pid));
  report.driverRssMiB = round(process.memoryUsage().rss / 1048576);
  await browser.close();
  browser = undefined;
  const closed = Promise.all(sockets.map(s => once(s, 'close', {signal:AbortSignal.timeout(30000)})));
  report.remove = await batch(i => api(admin, 'workspaces/' + workspaces[i].id, 'DELETE'));
  await closed;
  await delay(400);
  [report.released] = memory(pool.pid);
  const stopped=once(pool,'exit');
  pool.kill('SIGKILL');
  await stopped;
  report.storeBytes=(await Promise.all((await readdir(store)).filter(f=>f.includes('.sqlite')).map(async name=>(await stat(resolve(store,name))).size))).reduce((a,b)=>a+b,0);
  const resumeStart=now();
  pool=launch();
  const restarted=JSON.parse((await once(pool.stdout,'data',{signal:AbortSignal.timeout(60000)}))[0]);
  report.restartMs=round(now()-resumeStart);
  report.reopen=await batch(async i=>{
    const workspace=await api(restarted,'workspaces','POST',{id:workspaces[i].id});
    workspaces[i]=workspace;
  });
  report.restartToAllReopenedMs=round(now()-resumeStart);
  report.recoveredCheck=await batch(async i=>{
    const inspected=await api(workspaces[i],'source?'+new URLSearchParams({path}));
    assert.equal(inspected.compiledRevision,saved[i]);
    assert.equal(inspected.source,source.replace(heading,label(i)));
  });
  [report.recovered]=memory(pool.pid);
  assert.deepEqual(await snapshot(), report.cache);
  console.log(JSON.stringify(report));
} finally {
  await browser?.close();
  if(pool.exitCode===null&&!pool.killed){const ended=once(pool,'exit');pool.kill();await ended;}
  await rm(store,{recursive:true,force:true});
}
