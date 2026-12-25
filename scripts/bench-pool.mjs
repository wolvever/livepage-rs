// Node 24, Chrome, release binary. ROOT ENTRY MODULE UNIQUE_H1 [COUNT]
import {chromium} from 'playwright-core';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {request} from 'node:http';
import {json} from 'node:stream/consumers';
import {readFile, readdir, stat} from 'node:fs/promises';
import {resolve} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';
import assert from 'node:assert/strict';
import {memory, physical} from './memory.mjs';

const [root, entry, path, heading, count = '1000'] = process.argv.slice(2);
const n = Number(count);
const concurrency = Math.min(n, 16);
const source = await readFile(resolve(root, path), 'utf8');
assert.equal(source.split(heading).length, 2);
const bin = resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'release/livepage');
const now = () => performance.now();
const round = value => Math.round(value * 1000) / 1000;
const report = {n, concurrency, node:process.version, sourceBytes:Buffer.byteLength(source)};
const workspaces = [], sockets = [];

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
  const req = request(workspace.url + route, {method, headers, agent:workspace.id ? false : undefined});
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
  const response = await api(workspaces[i], 'edit', 'POST', {
    base:0, changes:{[path]:source.replace(heading, label(i))},
  });
  assert.equal(response.error, null);
  const patch = await next;
  assert.equal(patch.revision, 1);
  assert.deepEqual(Object.keys(patch.changes), [path]);
  assert(patch.changes[path].code.includes(label(i)));
  assert.equal(patch.css, null);
  sockets[i].send('{"revision":1}');
}

report.cache = await snapshot();
const start = now();
const pool = spawn(bin, ['pool', root, entry], {stdio:['ignore','pipe','inherit']});
let browser;
try {
  const [data] = await Promise.race([
    once(pool.stdout, 'data', {signal:AbortSignal.timeout(60000)}),
    once(pool, 'exit').then(([code]) => assert.fail('pool exited with code ' + code)),
  ]);
  const admin = JSON.parse(data);
  report.startupMs = round(now() - start);
  report.create = await batch(async i => {
    workspaces[i] = await api(admin, 'workspaces', 'POST');
  });
  report.spawnToAllCreatedMs = round(now() - start);
  assert.equal(new Set(workspaces.map(w => w.url)).size, n);
  report.verify = await batch(async i => {
    const state = await api(workspaces[i], 'state');
    assert.equal(state.revision, 0);
    assert.equal(state.error, null);
  });
  report.spawnToAllVerifiedMs = round(now() - start);
  [report.afterStartup] = memory(pool.pid);
  await delay(2200); // let the optional Node worker exit
  [report.idle] = memory(pool.pid);

  browser = await chromium.launch({channel:'chrome'});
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
  await page.goto(workspaces[0].url);
  await page.waitForFunction(h => window.frameMs && document.querySelector('h1').textContent.trim() === h, heading);
  report.page = await page.evaluate(() => ({
    domMs:window.domMs, twoFramesMs:window.frameMs,
    font:getComputedStyle(document.querySelector('h1')).fontSize,
    icons:document.querySelectorAll('svg').length, inputs:document.querySelectorAll('input').length,
  }));
  await delay(400);
  report.oneTab = memory(pool.pid, pid);
  report.connect = await batch(connect);
  report.connected = memory(pool.pid, pid);
  report.editToPatch = await batch(edit);
  await page.waitForFunction(h => document.querySelector('h1').textContent.trim() === h, label(0));
  await batch(async i => {
    const state = await api(workspaces[i], 'state');
    assert.equal(state.revision, 1);
    assert.equal(state.clients, i === 0 ? 2 : 1);
    assert.equal(state.displayed, 1);
    assert.equal(state.error, null);
  });
  report.edited = memory(pool.pid, pid);
  report.driverPhysicalMiB = physical(String(process.pid));
  report.driverRssMiB = round(process.memoryUsage().rss / 1048576);
  await browser.close();
  browser = undefined;
  const closed = Promise.all(sockets.map(s => once(s, 'close', {signal:AbortSignal.timeout(30000)})));
  report.remove = await batch(i => api(admin, 'workspaces/' + workspaces[i].id, 'DELETE'));
  await closed;
  await delay(400);
  [report.released] = memory(pool.pid);
  assert.deepEqual(await snapshot(), report.cache);
  console.log(JSON.stringify(report));
} finally {
  await browser?.close();
  pool.kill();
}
