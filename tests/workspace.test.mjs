import {test} from 'node:test';
import {once} from 'node:events';
import {spawn} from 'node:child_process';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {mkdtemp,mkdir,readFile,writeFile,rm,symlink} from 'node:fs/promises';
import assert from 'node:assert/strict';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const original='export default (root: HTMLElement) => { root.textContent="template"; }';
async function fixture(t,entry='main.ts',source=original){
  const dir=await mkdtemp(join(tmpdir(),'lp-store-'));
  t.after(()=>rm(dir,{recursive:true,force:true}));
  const root=join(dir,'app');
  await mkdir(root);
  await symlink(resolve('node_modules'),join(root,'node_modules'));
  const path=join(root,entry);
  await writeFile(path,source);
  const start=async(mode='serve')=>{
    const child=spawn(bin,[mode,root,entry],{stdio:['ignore','pipe','inherit'],env:{...process.env,LIVEPAGE_STORE:join(dir,'store')}});
    const stop=async()=>{if(child.exitCode==null&&!child.killed){child.kill();await once(child,'exit')}};
    t.after(stop);
    return {...JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]),stop};
  };
  return {root,path,start};
}
async function rpc(w,name,input) {
  const r=await fetch(w.url+name,{method:input?'POST':'GET',headers:{authorization:'Bearer '+w.token},body:input&&JSON.stringify(input)});
  const body=await r.text();
  if(!r.ok) throw Error(r.status+' '+body);
  return JSON.parse(body);
}
const replace=(w,base,find,replace)=>rpc(w,'edit',{base,changes:{'main.ts':{find,replace}}});
for(const mode of ['serve','pool'])test(mode+' persists complete changes only and restores checkpoints',async t=>{
  const {start,path}=await fixture(t);
  const first=await start(mode);
  const a=mode==='pool'?await rpc(first,'workspaces',{id:'one'}):first;
  const result=await replace(a,0,'template','saved');
  assert.equal(result.savedRevision,1);
  const disk=await readFile(path,'utf8');
  assert.equal(disk,mode==='pool'?original:original.replace('template','saved'));
  const draft=await rpc(a,'edit',{base:1,changes:{'main.ts':{append:'/*temp',tail:'*/'}}});
  assert.equal(draft.savedRevision,1);
  assert.equal(await readFile(path,'utf8'),disk);
  await first.stop();
  const second=await start(mode);
  const b=mode==='pool'?await rpc(second,'workspaces',{id:'one'}):second;
  assert.equal((await rpc(b,'inspect',{path:'main.ts'})).source,original.replace('template','saved'));
  assert.equal((await rpc(b,'state')).revision,1);
  if(mode==='pool'){
    const c=await rpc(second,'workspaces',{});
    assert.equal((await rpc(c,'inspect',{path:'main.ts'})).source,original);
    await assert.rejects(rpc(second,'workspaces',{id:'one'}),/409/);
  }
  assert.equal((await rpc(b,'restore',{base:1,revision:0})).savedRevision,2);
  assert.equal((await rpc(b,'inspect',{path:'main.ts'})).source,original);
  await rpc(b,'restore',{base:2,revision:1});
  assert.equal((await rpc(b,'inspect',{path:'main.ts'})).source,original.replace('template','saved'));
  const broken=await rpc(b,'edit',{base:3,changes:{'main.ts':'export default ('}});
  assert(broken.error);
  assert.equal(broken.savedRevision,3);
  const temp=await rpc(b,'edit',{base:4,draft:true,changes:{'main.ts':original}});
  assert.equal(temp.savedRevision,3);
  assert.equal((await rpc(b,'diff',{base:5})).changes['main.ts'],original);
  assert.equal((await rpc(b,'save',{base:5})).savedRevision,5);
});

for(const [entry,source] of [
  ['App.tsx','export default function App(){return <main><button>A</button><button className="b">B</button></main>}'],
  ['App.vue','<template><main><button>A</button><button class="b">B</button></main></template>'],
])test(entry+' target a same-line button, dry run, verify and export',async t=>{
  const {start,path}=await fixture(t,entry,source);
  const app=await start();
  const {chromium}=await import('playwright-core');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(app.previewUrl);
  await page.getByText('B',{exact:true}).waitFor({timeout:5000});
  const selector='main button:nth-child(2)';
  const located=await rpc(app,'verify',{base:0,action:'locate',selector});
  assert.equal(located.error,undefined);
  assert.equal(located.target.path,entry);
  const change={base:0,target:located.target,field:'text',value:'Updated'};
  const diff=await rpc(app,'edit',{...change,dryRun:true});
  assert.equal(diff.changes[entry],source.replace('>B<','>Updated<'));
  assert.equal(await readFile(path,'utf8'),source);
  const saved=await rpc(app,'edit',change);
  assert.equal(saved.savedRevision,1);
  await assert.rejects(rpc(app,'edit',{...change,base:1}),/409/);
  await page.getByText('Updated',{exact:true}).waitFor({timeout:5000});
  assert.equal((await rpc(app,'verify',{base:1,selector,expect:'Updated'})).text,'Updated');
  assert.equal((await rpc(app,'source',{base:1})).files[entry],diff.changes[entry]);
  const errors=[];
  page.on('pageerror',e=>errors.push(e.message));
  for(const mode of ['static','hydrate','chunks']){
    const build=await rpc(app,'release',{base:1,mode});
    const text=await (await fetch(build.reviewUrl)).text();
    if(mode!=='chunks')assert.match(text,/Updated/);
    if(mode==='static')assert.doesNotMatch(text,/<script/);
    await page.goto(build.reviewUrl);
    assert.equal(await page.locator(selector).textContent({timeout:3000}),'Updated');
  }
  assert.deepEqual(errors,[]);
});

test('conditional attributes and repeated elements require explicit scope',async t=>{
  const {start}=await fixture(t,'App.tsx','export default function App(){return <main>{[true,false].map(a=><button className={a?"yes":"no"}>Test</button>)}</main>}');
  const app=await start();
  const {target}=await rpc(app,'locate',{base:0,path:'App.tsx',tag:'button'});
  const change={base:0,target,field:'text',value:'Hello'};
  await assert.rejects(rpc(app,'edit',change),/Shared element/);
  await assert.rejects(rpc(app,'edit',{...change,scope:'all',field:'class'}),/Dynamic/);
  assert.equal((await rpc(app,'state')).revision,0);
});

test('HTML directory, nested text and linked scripts',async t=>{
  const source='<!doctype html><html><body><main><button>A</button><button><i>icon</i>B</button><a href="./two.html">Next</a></main><script src="./page.js"></script></body></html>';
  const {root,start,path}=await fixture(t,'index.html',source);
  await writeFile(join(root,'page.js'),'window.runs=sessionStorage.runs=Number(sessionStorage.runs??0)+1');
  await writeFile(join(root,'two.html'),'<h1>Second</h1>');
  const app=await start();
  const {chromium}=await import('playwright-core');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(app.previewUrl);
  const frame=page.frameLocator('iframe');
  await frame.getByText('A',{exact:true}).waitFor({timeout:5000});
  const selector='main button:nth-child(2)';
  const {target,error}=await rpc(app,'verify',{base:0,action:'locate',selector});
  assert.equal(error,undefined);
  const saved=await rpc(app,'edit',{base:0,target,field:'text',value:'Revised'});
  assert.equal(saved.savedRevision,1);
  await frame.locator('button').filter({hasText:'iconRevised'}).waitFor({timeout:5000});
  assert.equal(await readFile(path,'utf8'),source.replace('>B<','>Revised<'));
  assert.equal(await frame.locator('body').evaluate(el=>el.ownerDocument.defaultView.runs),1);
  const changed = 'window.runs=sessionStorage.runs=Number(sessionStorage.runs??0)+1;document.body.dataset.updated="yes"';
  const updated=await rpc(app,'edit',{base:1,changes:{'page.js':changed}});
  assert.equal(updated.savedRevision,2);
  await frame.locator('body[data-updated]').waitFor({timeout:5000});
  assert.equal(await frame.locator('body').evaluate(el=>el.ownerDocument.defaultView.runs),2);
  const empty=await rpc(app,'edit',{base:2,changes:{'index.html':''}});
  assert.equal(empty.savedRevision,2);
  assert.match(empty.error,/empty HTML/);
  assert.equal(await readFile(path,'utf8'),source.replace('>B<','>Revised<'));
  const restored=await rpc(app,'restore',{base:3});
  await frame.locator('a').click();
  await frame.getByText('Second').waitFor({timeout:5000});
  const build=await rpc(app,'release',{base:restored.savedRevision});
  assert.deepEqual(Object.keys(build.files).sort(),['index.html','page.js','two.html']);
});

test('verify viewer isolation, click, and hydration for React and Vue',async t=>{
  const {chromium}=await import('playwright-core');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  for(const [entry,source] of [
    ['App.tsx','import {useState} from "react";export default function App(){const [n,set]=useState(0);return <button onClick={()=>set(n+1)}>{n}</button>}'],
    ['App.vue','<script setup>import {ref} from "vue";const n=ref(0)</script><template><button @click="n++">{{n}}</button></template>']
  ]){
    const {start}=await fixture(t,entry,source);
    const app=await start();
    const page=await browser.newPage(),other=await browser.newPage();
    await Promise.all([page.goto(app.previewUrl),other.goto(app.previewUrl)]);
    await Promise.all([page.locator('button').first().waitFor(),other.locator('button').first().waitFor()]);
    let viewers;
    for(let tries=0;tries<100;tries++){
      ({viewers}=await rpc(app,'preview',{waitMs:100}));
      if(viewers.length===2)break;
      await new Promise(resolve=>setTimeout(resolve,20));
    }
    assert.equal(viewers.length,2);
    await assert.rejects(rpc(app,'verify',{base:0,selector:'button'}),/select one viewer/);
    const first=await rpc(app,'verify',{base:0,viewer:viewers[0],selector:'button',action:'click',expect:'1'});
    assert.equal(first.text,'1');
    assert.equal((await rpc(app,'verify',{base:0,viewer:viewers[1],selector:'button'})).text,'0');
    const {reviewUrl}=await rpc(app,'release',{base:0,mode:'hydrate'});
    const errors=[];
    page.on('console',m=>{if(/hydration|mismatch/i.test(m.text()))errors.push(m.text())});
    page.on('pageerror',e=>errors.push(e.message));
    await page.goto(reviewUrl);
    await page.locator('button').click({timeout:5000});
    assert.equal(await page.locator('button').textContent(),'1');
    assert.deepEqual(errors,[]);
    await page.close();await other.close();
  }
});

test('pool restores additions and tombstones without template files in storage',async t=>{
  const {root,start}=await fixture(t);
  await writeFile(join(root,'old.ts'),'export const removeMe=1');
  const admin=await start('pool');
  const w=await rpc(admin,'workspaces',{});
  const changes={'old.ts':null,'new.ts':'export const value=42'};
  await rpc(w,'edit',{base:0,changes});
  await admin.stop();
  const resumed=await rpc(await start('pool'),'workspaces',{id:w.id});
  assert.deepEqual((await rpc(resumed,'inspect',{})).files.sort(),['main.ts','new.ts']);
  const source=await rpc(resumed,'source',{base:1});
  assert.equal(source.files['new.ts'],changes['new.ts']);
  assert.equal(await readFile(join(root,'old.ts'),'utf8'),'export const removeMe=1');
  await rpc(resumed,'restore',{base:1,revision:0});
  assert.deepEqual((await rpc(resumed,'inspect',{})).files.sort(),['main.ts','old.ts']);
});

test('no partial writes, no symlink writes and no persisted invalid drafts',async t=>{
  const {path,root,start}=await fixture(t);
  await symlink(path,join(root,'other.ts'));
  const app=await start();
  const changes={'main.ts':original.replace('template','unsafe'),'other.ts':'export const x=1'};
  await assert.rejects(rpc(app,'edit',{base:0,changes}),/symlink/);
  assert.equal((await rpc(app,'state')).revision,0);
  assert.equal(await readFile(path,'utf8'),original);
  assert.equal((await rpc(app,'edit',{base:0,changes:{'main.ts':original}})).revision,0);
  const temp=await rpc(app,'edit',{base:0,draft:true,changes:{'main.ts':original.replace('template','testing')}});
  assert.equal(temp.savedRevision,0);
  await assert.rejects(rpc(app,'release',{base:1}),/409/);
  const restored=await rpc(app,'restore',{base:1});
  assert.equal(restored.revision,restored.savedRevision);
  assert.equal(await readFile(path,'utf8'),original);
});

test('source download requires the owner and binary public assets survive a pinned build',async t=>{
  const {root,start}=await fixture(t);
  const bytes=Buffer.from([0,255,2,3,180]);
  await mkdir(join(root,'public'));
  await writeFile(join(root,'public','icon.png'),bytes);
  await writeFile(join(root,'.env'),'PRIVATE=test');
  const app=await start();
  assert.equal((await fetch(app.url+'source.zip')).status,401);
  const download=await fetch(app.url+'source.zip',{headers:{authorization:'Bearer '+app.token}});
  assert(download.ok);
  const zip=Buffer.from(await download.arrayBuffer());
  assert(zip.includes('main.ts'));
  assert(!zip.includes('.env'));
  const build=await rpc(app,'release',{base:0});
  assert.equal(build.files['icon.png'].bytes,bytes.length);
  assert.deepEqual(Buffer.from(await (await fetch(new URL('icon.png',build.reviewUrl))).arrayBuffer()),bytes);
});

test('incremental chunks keep unchanged module and dependency hashes',async t=>{
  const {root,start}=await fixture(t,'main.ts','import {label} from "./label"; export default (root:HTMLElement)=>root.textContent=label');
  await writeFile(join(root,'label.ts'),'export const label="Here"');
  const w=await start('pool');
  const app=await rpc(w,'workspaces',{});
  const build=await rpc(app,'release',{base:0,mode:'chunks'});
  await rpc(app,'edit',{base:0,changes:{'label.ts':{find:'Here',replace:'There'}}});
  const known=Object.fromEntries(Object.entries(build.files).map(([key,v])=>[key,v.hash]));
  const diff=await rpc(app,'build',{base:1,mode:'chunks',known});
  assert.equal(Object.keys(diff).length,1);
  assert.match(Object.values(diff)[0],/There/);
});

test('invalid unused modules stay drafts until the batch is complete',async t=>{
  const {start,path}=await fixture(t);
  const app=await start();
  const changed=original.replace('template','new');
  const draft=await rpc(app,'edit',{base:0,changes:{'main.ts':changed,'InProgress.tsx':'export default () => <div>'}});
  assert(draft.error);
  assert.equal(draft.savedRevision,0);
  assert.equal(await readFile(path,'utf8'),original);
  const done=await rpc(app,'edit',{base:draft.revision,changes:{'InProgress.tsx':{append:'ok</div>'}}});
  assert.equal(done.savedRevision,2);
  assert.equal(await readFile(path,'utf8'),changed);
});

test('stream discard does not write placeholder bytes and save survives a second restart',async t=>{
  const {start,path}=await fixture(t);
  const a=await start();
  const draft=await rpc(a,'edit',{base:0,changes:{'main.ts':{append:'/*open',tail:'*/'}}});
  await assert.rejects(rpc(a,'save',{base:draft.revision}),/incomplete/);
  assert.equal(await readFile(path,'utf8'),original);
  await a.stop();
  const b=await start();
  assert.equal((await rpc(b,'state')).revision,0);
  assert.equal((await replace(b,0,'template','final')).savedRevision,1);
  await b.stop();
  const c=await start();
  assert.equal((await rpc(c,'state')).savedRevision,1);
  assert.equal((await rpc(c,'inspect',{path:'main.ts'})).source,original.replace('template','final'));
});

test('review comments and pinned bytes survive closing and reopening a workspace',async t=>{
  const {start}=await fixture(t);
  const admin=await start('pool');
  const a=await rpc(admin,'workspaces',{});
  const built=await rpc(a,'release',{base:0});
  const archive=Buffer.from(await (await fetch(built.downloadUrl)).arrayBuffer());
  const comment={text:'Keep the first version',route:'/',viewport:{width:800,height:600}};
  await rpc(a,'comments',{base:0,comment});
  await replace(a,0,'template','later');
  await admin.stop();
  const b=await rpc(await start('pool'),'workspaces',{id:a.id});
  assert.equal((await rpc(b,'state')).savedRevision,1);
  assert.deepEqual((await rpc(b,'comments',{base:0})).comments,[comment]);
  const key=new URL(b.previewUrl).searchParams.get('preview');
  const reopened=await fetch(b.url+'download/'+key+'/0');
  assert.equal(reopened.status,200);
  assert.deepEqual(Buffer.from(await reopened.arrayBuffer()),archive);
});
