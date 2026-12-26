import {exampleCopy} from '../scripts/example.mjs';
// Exercise the released executable through the same stdio protocol as an agent.
import {chromium} from 'playwright-core';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import assert from 'node:assert/strict';
import {resolve} from 'node:path';

const bin = resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'release/livepage');
const fixture=await exampleCopy('examples/react');
const server = spawn(bin,['serve',fixture.root,'App.tsx'], {stdio:['ignore','pipe','inherit']});
let agent, browser;
try {
  const {url, token} = JSON.parse((await once(server.stdout,'data'))[0]);
  agent = spawn(bin,['mcp'],{env:{LIVEPAGE_URL:url,LIVEPAGE_TOKEN:token},stdio:['pipe','pipe','inherit']});
  const lines = createInterface({input:agent.stdout})[Symbol.asyncIterator]();
  let seq = 0;
  async function rpc(method,params) {
    const id = ++seq;
    agent.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');
    const response = JSON.parse((await lines.next()).value);
    assert.equal(response.id,id);
    assert(!response.error && !response.result.isError, JSON.stringify(response));
    return response.result;
  }
  await rpc('initialize',{protocolVersion:'2025-11-25',capabilities:{},clientInfo:{name:'bench',version:'1'}});
  agent.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
  async function call(name,input = {}) {
    return JSON.parse((await rpc('tools/call',{name,arguments:input})).content[0].text);
  }
  async function measure(name, fn) {
    const times = [];
    for (let i = 0; i < 50; i++) {
      const start = performance.now();
      await fn(i);
      times.push(performance.now()-start);
    }
    times.sort((a,b)=>a-b);
    console.log(JSON.stringify({name,n:times.length,p50Ms:+times[24].toFixed(3),p95Ms:+times[47].toFixed(3)}));
  }
  const {entry} = await call('inspect');
  await measure('inspect', async () => assert((await call('inspect',{path:entry})).source.includes('React preview')));
  let {revision:base, sha256} = await call('inspect',{path:entry});
  let find = 'React preview';
  async function edit(replace) {
    const state = await call('edit',{path:entry, old:find, new:replace, if_sha256:sha256});
    assert.equal(state.replacements,1);
    sha256 = state.sha256;
    assert.equal(state.revision,base + 1);
    base = state.revision;
    find = replace;
  }
  await measure('edit',i => edit('Heading ' + i));
  browser = await chromium.launch({channel:'chrome'});
  const page = await browser.newPage();
  await page.goto((await call('preview')).url);
  assert((await call('preview',{waitMs:5000})).ready);
  await measure('editToHeading', async i => {
    await edit('Browser ' + i);
    const receipt = await call('preview',{waitMs:2000});
    assert(receipt.ready && receipt.heading === find);
  });
  const built = await call('build',{base});
  assert.equal(Object.keys(built.files).length,4);
  await measure('downloadZip', async () => {
    const response = await fetch(built.downloadUrl);
    assert.equal(response.status,200);
    assert((await response.arrayBuffer()).byteLength > built.files['vendor.js'].bytes);
  });
  const hashes = files => Object.fromEntries(Object.entries(files).map(([name,a]) => [name,a.hash]));
  let known = hashes(built.files);
  await measure('unchangedBuild',async () => {
    assert.deepEqual((await call('build',{base,known})).changed, []);
  });
  await measure('editAndBuild',async i => {
    await edit('Build ' + i);
    const result = await call('build',{base,known});
    assert.deepEqual(result.changed, ['app.js']);
    known = hashes(result.files);
    if (i === 49) {
      const sizes = Object.values(result.files).map(f=>f.bytes);
      console.log(JSON.stringify({staticBytes:sizes.reduce((a,b)=>a+b,0),changedBytes:result.files['app.js'].bytes}));
    }
  });
} finally {
  await browser?.close();
  agent?.kill();
  server.kill();
  await fixture.remove();
}
