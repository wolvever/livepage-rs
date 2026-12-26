import {exampleCopy} from '../scripts/example.mjs';
import {test, beforeEach, afterEach} from 'node:test';
import {execFileSync, spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {resolve} from 'node:path';
import {realpathSync} from 'node:fs';
import assert from 'node:assert/strict';

const bin = resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'release/livepage');
let child, env, url, token, fixture;

beforeEach(async () => {
  fixture=await exampleCopy('examples/react');
  child = spawn(bin, ['serve',fixture.root,'App.tsx'], {stdio:['ignore','pipe','inherit']});
  ({url, token} = JSON.parse((await once(child.stdout,'data'))[0]));
  env = {...process.env, LIVEPAGE_URL:url, LIVEPAGE_TOKEN:token};
});
afterEach(async () => {child.kill();await fixture.remove()});

function cli(name, input = {}) {
  try {
    return JSON.parse(execFileSync(bin,[name,JSON.stringify(input),'--json'],{env,stdio:'pipe'}));
  } catch(e) {
    const reply=JSON.parse(e.stdout);
    if(reply.revision!=null&&reply.error)return reply;
    throw e;
  }
}

test('inspection is scoped to one workspace and matches CLI and stdio MCP', async t => {
  assert.equal((await fetch(url+'inspect',{method:'POST',body:'{}'})).status,401);
  const info = cli('inspect');
  assert.equal(info.entry, 'App.tsx');
  assert(info.files.includes('style.css'));
  const file = cli('inspect',{path:info.entry});
  assert.match(file.source, /React preview/);
  assert.throws(() => cli('inspect',{path:'../Cargo.toml'}));
  const mcp = spawn(bin,['mcp'],{env});
  t.after(() => mcp.kill());
  const lines = createInterface({input:mcp.stdout})[Symbol.asyncIterator]();
  async function rpc(id, method, params = {}) {
    mcp.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');
    if (id === undefined) return;
    const response = JSON.parse((await lines.next()).value);
    assert.equal(response.id,id);
    return response.result;
  }
  assert((await rpc(1,'initialize',{protocolVersion:'2025-11-25'})).capabilities.tools);
  await rpc(undefined,'notifications/initialized');
  const names=(await rpc(2,'tools/list')).tools.map(tool=>tool.name);
  for(const name of ['inspect','check','page','files'])assert(names.includes(name));
  const result = await rpc(3,'tools/call',{name:'inspect',arguments:{path:info.entry}});
  assert.deepEqual(JSON.parse(result.content[0].text),file);
  assert((await rpc(4,'tools/call',{name:'inspect',arguments:{path:'missing.ts'}})).isError);
  const missing=await rpc(5,'tools/call',{name:'check',arguments:{tools:['eslint'],config:{eslint:'missing.js'}}});
  assert(missing.isError);
  assert.equal(JSON.parse(missing.content[0].text).failures[0].tool,'eslint');
  const files=await rpc(6,'tools/call',{name:'files',arguments:{paths:[info.entry]}});
  assert.equal(JSON.parse(files.content[0].text).directory,realpathSync(fixture.root));
  const image=await rpc(7,'tools/call',{name:'screenshot',arguments:{selector:'h1'}});
  assert.equal(image.content[0].type,'image');
  assert.equal(image.content[0].mimeType,'image/png');
  assert.equal(Buffer.from(image.content[0].data,'base64').subarray(1,4).toString(),'PNG');
});

test('targeted edits reject ambiguity, stale revisions and partial batches', () => {
  const replace = (base, find, replace) => cli('edit',{base,changes:{'App.tsx':{find,replace}}});
  assert.throws(() => replace(0,'count','x'));
  assert.throws(() => cli('edit',{base:0, changes:{'App.tsx':{find:'React preview',replace:'wrong'}, 'style.css':{find:'missing',replace:'bad'}}}));
  assert.equal(cli('state').revision,0);
  assert.equal(replace(0,'React preview','Updated').revision,1);
  assert.throws(() => replace(0,'Updated','stale'));
  assert.match(cli('inspect',{path:'App.tsx'}).source,/Updated/);
});

test('preview distinguishes no viewer, mounted revisions and compile errors', async t => {
  const initial = cli('preview');
  assert(!initial.ready);
  assert(!initial.url.includes(token));
  const {chromium} = await import('playwright-core');
  const browser = await chromium.launch({channel:'chrome'});
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.goto(initial.url);
  const check = () => cli('preview',{waitMs:2000});
  const first = check();
  assert(first.ready);
  assert.equal(first.heading,'React preview');
  cli('edit',{base:first.revision,changes:{'App.tsx':{find:'React preview',replace:'Mounted'}}});
  const next = check();
  assert(next.ready);
  assert.equal(next.heading,'Mounted');
  assert.equal(next.displayed,next.revision);
  const original = cli('inspect',{path:'App.tsx'}).source;
  cli('edit',{base:next.revision,changes:{'App.tsx':'export default () => <'}});
  const bad = check();
  assert(!bad.ready);
  assert.match(bad.error,/App.tsx/);
  assert.equal(await page.locator('h1').textContent(),'Mounted');
  cli('edit',{base:bad.revision,changes:{'App.tsx':original}});
  assert(check().ready);
});

test('browser download contains the requested static revision and stays pinned after edits', async t => {
  const {mkdtemp,rm,readFile} = await import('node:fs/promises');
  const {tmpdir} = await import('node:os');
  const dir = await mkdtemp(resolve(tmpdir(),'livepage-zip-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const {revision:base} = cli('state');
  const result = cli('build',{base});
  assert(!result.downloadUrl.includes(token));
  assert.equal((await fetch(url+'download/wrong/'+base)).status,404);
  const {chromium} = await import('playwright-core');
  const browser = await chromium.launch({channel:'chrome'});
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.goto(result.previewUrl);
  const link = page.getByRole('link',{name:'Download ZIP'});
  await link.waitFor();
  assert.equal(await link.evaluate(a=>a.href),result.downloadUrl);
  const downloaded = page.waitForEvent('download');
  await link.click();
  const zip = await downloaded;
  assert.equal(zip.suggestedFilename(),'livepage-r'+base+'.zip');
  execFileSync('unzip',['-q',await zip.path(),'-d',dir]);
  const files = await (await fetch(url+'build',{method:'POST',headers:{authorization:'Bearer '+token},body:JSON.stringify({base})})).json();
  for (const [name,content] of Object.entries(files)) {
    assert.equal(await readFile(resolve(dir,name),'utf8'),content);
  }
  await page.goto('file://'+resolve(dir,'index.html'));
  assert.equal(await page.locator('h1').textContent(),'React preview');
  await page.getByRole('button').click();
  assert.equal(await page.locator('button').textContent(),'Count 1');
  cli('edit',{base,changes:{'App.tsx':{find:'React preview',replace:'Later'}}});
  assert.equal((await fetch(result.downloadUrl)).status,200);
  await page.goto(result.reviewUrl);
  assert.equal(await page.locator('h1').textContent(),'React preview');
  assert.equal(cli('comments',{base,comment:{text:"Keep the label",route:"/"}}).comments.length,1);
  assert.equal(cli('comments',{base}).comments[0].text,"Keep the label");
});

test('build sends only changed assets, preserves hash identity and pins revision', async () => {
  const {revision:base} = cli('state');
  const previous = cli('build',{base});
  const known = Object.fromEntries(Object.entries(previous.files).map(([name,asset])=>[name,asset.hash]));
  const delta = async revision => {
    const response = await fetch(url+'build',{method:'POST',headers:{authorization:'Bearer '+token},body:JSON.stringify({base:revision,known})});
    assert(response.ok);
    return response.json();
  };
  assert.deepEqual(await delta(base),{});
  const {source} = cli('inspect',{path:'App.tsx'});
  const find = source.match(/<h1[^>]*>([^<]*)</)[1];
  const {revision} = cli('edit',{base,changes:{'App.tsx':{find,replace:'Changed title'}}});
  const current = cli('build',{base:revision,known});
  assert.deepEqual(current.changed,['app.js']);
  assert.equal(current.files['vendor.js'].hash, known['vendor.js']);
  const patch = await delta(revision);
  assert.deepEqual(Object.keys(patch),['app.js']);
  assert.match(patch['app.js'],/Changed title/);
  assert.throws(()=>cli('build',{base}));
  const broken = cli('edit',{base:revision,changes:{'App.tsx':'export default () => ('}});
  assert(broken.error);
  assert.throws(()=>cli('build',{base:broken.revision}));
});
