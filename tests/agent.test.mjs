import {request,asset} from './http.mjs';
import {exampleCopy} from '../scripts/example.mjs';
import {test, beforeEach, afterEach} from 'node:test';
import {execFileSync, spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {resolve} from 'node:path';
import {createHash} from 'node:crypto';
import assert from 'node:assert/strict';

const bin = resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'release/livepage');
let child, env, url, token, fixture;

beforeEach(async () => {
  fixture=await exampleCopy('examples/react');
  child = spawn(bin, ['serve',fixture.root,'--entry','App.tsx'], {stdio:['ignore','pipe','inherit']});
  const session=JSON.parse((await once(child.stdout,'data'))[0]);
  ({url,token}=session);
  env = {...process.env, LIVEPAGE_URL:url, LIVEPAGE_TOKEN:session.sourceToken};
});
afterEach(async () => {child.kill();await fixture.remove()});

async function api(name,input={},expected=200){
  const res=await request({url,token},name,input);
  const value=await res.json();
  assert.equal(res.status,expected,JSON.stringify(value));
  return value;
}

test('inspection is scoped to one workspace and matches HTTP and stdio MCP', async t => {
  assert.equal((await fetch(url+'v2/source')).status,401);
  const info = await api('GET source');
  assert.equal(info.entry, 'App.tsx');
  assert(info.files.includes('style.css'));
  const file = await api('GET source',{path:info.entry});
  assert.match(file.source, /React preview/);
  await api('GET source',{path:'../Cargo.toml'},409);
  const mcp = spawn(bin,['mcp','--source'],{env});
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
  const {tools}=await rpc(2,'tools/list');
  const names=tools.map(tool=>tool.name);
  const schema=tools.find(tool=>tool.name==='edit').inputSchema;
  assert(schema.properties.edits && schema.properties.if_sha256);
  assert.deepEqual(names,['preview','lint','build','read','edit']);
  const result = await rpc(3,'tools/call',{name:'read',arguments:{path:info.entry}});
  assert.deepEqual(JSON.parse(result.content[0].text),file);
  assert((await rpc(4,'tools/call',{name:'read',arguments:{path:'missing.ts'}})).isError);
  const missing=await rpc(5,'tools/call',{name:'lint',arguments:{tools:['eslint'],config:{eslint:'missing.js'}}});
  assert(missing.isError);
  assert.equal(JSON.parse(missing.content[0].text).failures[0].tool,'eslint');
  const files=await rpc(6,'tools/call',{name:'files',arguments:{paths:[info.entry]}});
  assert(files.isError);
  const image=await rpc(7,'tools/call',{name:'preview',arguments:{screenshot:true,selector:'h1'}});
  const edited=await rpc(8,'tools/call',{name:'edit',arguments:{
    path:info.entry,old:'React preview',new:'From MCP',if_sha256:file.sha256
  }});
  assert.equal(JSON.parse(edited.content[0].text).replacements,1);
  assert.equal(image.content[0].type,'image');
  assert.equal(image.content[0].mimeType,'image/png');
  assert.equal(Buffer.from(image.content[0].data,'base64').subarray(1,4).toString(),'PNG');
});

test('Tool Worker exact edits use the same original file and check hashes atomically',async()=>{
  const path='App.tsx';
  const {source,sha256}=await api('GET source',{path});
  const hash=text=>createHash('sha256').update(text).digest('hex');
  assert.equal(sha256,hash(source));
  const one={path,old:'React preview',new:'Count'};
  const batch={path,edits:[{old:'Count',new:'Clicks',replace_all:true},
    {old:one.old,new:one.new}],if_sha256:sha256.toUpperCase()};
  const failure=async(input,code)=>assert.equal((await api('PATCH source',input,409)).code,code);
  await failure({...one,old:'count'},'ambiguous_match');
  await failure({path,edits:[...batch.edits,{old:'missing',new:''}]},'no_match');
  const overlap=await api('PATCH source',{path,edits:[...batch.edits,{old:'React',new:''}]},409);
  assert.equal(overlap.code,'edit_overlap');
  assert.deepEqual(overlap.details,{edit_a:1,edit_b:2});
  for(const body of [{...one,edits:batch.edits},{...one,old:''},{path,old:'Count'},
    {...one,match_mode:'relaxed'},{...one,path:'../App.tsx'},{...one,if_sha256:'bad'},
    {...one,dryRun:'true'},{...one,if_revision:'unrecognized'},{...one,base:0,changes:{[path]:''}},
    {base:0,changes:{[path]:''},if_sha256:sha256},
    {path,edits:[]},{path,edits:Array(101).fill(batch.edits[0])}])await api('PATCH source',body,400);
  assert.equal((await api('preview')).revision,0);
  await api('PATCH source',{path,old:source,new:'export default ('},409);
  assert.equal((await api('GET source',{path})).sha256,sha256);
  assert.equal((await api('preview')).revision,0);
  const expected=source.replaceAll('Count','Clicks').replace(one.old,one.new);
  const preview=await api('editor/draft',{...batch,dryRun:true});
  assert.equal(preview.changes[path],expected);
  assert.equal((await api('preview')).revision,0);
  const result=await api('PATCH source',batch);
  assert.equal(result.savedRevision,1);
  assert.equal(result.path,path);
  assert.equal(result.sha256,hash(expected));
  assert.equal(result.size,Buffer.byteLength(expected));
  assert.equal(result.replacements,4);
  assert.equal(result.edits_applied,2);
  await failure({...one,if_sha256:sha256},'sha_mismatch');
  assert.equal((await api('GET source',{path})).source,expected);
  const guarded={path,old:'Count',new:'Hi',if_sha256:result.sha256};
  const first=await api('PATCH source',guarded);
  assert.equal(first.savedRevision,2);
  assert.equal(first.replacements,1);
  await failure(guarded,'sha_mismatch');
});

test('concurrent guarded edits use the whole draft hash and respect draft mode',async()=>{
  const path='App.tsx';
  const text='//'+ 'a'.repeat(15997)+'🌐页\nexport default () => <h1>Draft</h1>';
  await api('editor/draft',{base:0,changes:{[path]:text},draft:true});
  const first=await api('GET source',{path});
  assert.equal(first.next,16000);
  assert(first.source.endsWith('🌐'));
  const {sha256,source,next}=await api('GET source',{path,offset:first.next});
  assert.equal(first.source+source,text);
  assert.equal(next,null);
  assert.equal(first.sha256,sha256);
  assert.equal(sha256,createHash('sha256').update(text).digest('hex'));
  const guarded={path,old:'Draft',if_sha256:sha256,draft:true};
  const race=await Promise.all(['A','B'].map(value=>fetch(url+'v2/editor/draft',{method:'POST',
    headers:{authorization:'Bearer '+token,'content-type':'application/json'},
    body:JSON.stringify({...guarded,new:value})})));
  assert.deepEqual(race.map(r=>r.status).sort(),[200,409]);
  const state=(await api('preview'));
  assert.equal(state.revision,2);
  assert.equal(state.savedRevision,0);
});

test('targeted edits reject ambiguity, stale revisions and partial batches', async () => {
  const replace = (base,find,replace,status=200) => api('editor/draft',{base,changes:{'App.tsx':{find,replace}}},status);
  await replace(0,'count','x',409);
  await api('editor/draft',{base:0, changes:{'App.tsx':{find:'React preview',replace:'wrong'}, 'style.css':{find:'missing',replace:'bad'}}},409);
  assert.equal((await api('preview')).revision,0);
  assert.equal((await replace(0,'React preview','Updated')).revision,1);
  await replace(0,'Updated','stale',409);
  assert.match((await api('GET source',{path:'App.tsx'})).source,/Updated/);
});

test('preview distinguishes no viewer, mounted revisions and compile errors', async t => {
  const initial = await api('preview');
  assert(!initial.ready);
  assert(!initial.url.includes(token));
  const {chromium} = await import('playwright-core');
  const browser = await chromium.launch({channel:'chrome'});
  t.after(() => browser.close());
  const page = await browser.newPage();
  await page.goto(initial.url);
  const check = () => api('preview',{waitMs:2000});
  const first = await check();
  assert(first.ready);
  assert.equal(first.heading,'React preview');
  await api('editor/draft',{base:first.revision,changes:{'App.tsx':{find:'React preview',replace:'Mounted'}}});
  const next = await check();
  assert(next.ready);
  assert.equal(next.heading,'Mounted');
  assert.equal(next.displayed,next.revision);
  const original = (await api('GET source',{path:'App.tsx'})).source;
  await api('editor/draft',{base:next.revision,changes:{'App.tsx':'export default () => <'}});
  const bad = await check();
  assert(!bad.ready);
  assert.match(bad.error,/App.tsx/);
  assert.equal(await page.locator('h1').textContent(),'Mounted');
  await api('editor/draft',{base:bad.revision,changes:{'App.tsx':original}});
  assert((await check()).ready);
});

test('browser download contains the requested static revision and stays pinned after edits', async t => {
  const {mkdtemp,rm,readFile} = await import('node:fs/promises');
  const {tmpdir} = await import('node:os');
  const dir = await mkdtemp(resolve(tmpdir(),'livepage-zip-'));
  t.after(() => rm(dir,{recursive:true,force:true}));
  const {revision:base} = (await api('preview'));
  const result = await api('build',{base,manifest:true});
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
  for (const name of Object.keys(result.files)) {
    assert.equal(await readFile(resolve(dir,name),'utf8'),await asset(result,name));
  }
  await page.goto('file://'+resolve(dir,'index.html'));
  assert.equal(await page.locator('h1').textContent(),'React preview');
  await page.getByRole('button').click();
  assert.equal(await page.locator('button').textContent(),'Count 1');
  await api('editor/draft',{base,changes:{'App.tsx':{find:'React preview',replace:'Later'}}});
  assert.equal((await fetch(result.downloadUrl)).status,200);
  await page.goto(result.reviewUrl);
  assert.equal(await page.locator('h1').textContent(),'React preview');
  assert.equal((await api('editor/comments',{base,comment:{text:"Keep the label",route:"/"}})).comments.length,1);
  assert.equal((await api('editor/comments',{base})).comments[0].text,"Keep the label");
});

test('build sends only changed assets, preserves hash identity and pins revision', async () => {
  const {revision:base} = (await api('preview'));
  const previous = await api('build',{base,manifest:true});
  const since=previous.id;
  assert.deepEqual((await api('build',{since})).changed,[]);
  await api('build',{since:'unknown'},409);
  await api('build',{since,mode:'chunks'},409);
  assert.equal((await api('build',{since})).files,undefined);
  const {source} = await api('GET source',{path:'App.tsx'});
  const find = source.match(/<h1[^>]*>([^<]*)</)[1];
  const {revision} = await api('editor/draft',{base,changes:{'App.tsx':{find,replace:'Changed title'}}});
  const current = await api('build',{base:revision,since,manifest:true});
  assert.deepEqual(current.changed,['app.js']);
  assert.equal(current.files['vendor.js'].hash,previous.files['vendor.js'].hash);
  assert.match(await asset(current,'app.js'),/Changed title/);
  await api('build',{base},409);
  const broken = await api('editor/draft',{base:revision,changes:{'App.tsx':'export default () => ('}});
  assert(broken.error);
  await api('build',{base:broken.revision},409);
});
