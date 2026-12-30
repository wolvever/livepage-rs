import {request,rpc,asset} from './http.mjs';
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
  const stops=[];
  t.after(async()=>{
    for(const stop of stops)await stop();
    await rm(dir,{recursive:true,force:true});
  });
  const root=join(dir,'app');
  await mkdir(root);
  await symlink(resolve('node_modules'),join(root,'node_modules'));
  const path=join(root,entry);
  await writeFile(path,source);
  const start=async(mode='serve',overrides={})=>{
    const child=spawn(bin,['serve',root,'--entry',entry,...(mode==='pool'?['--pool']:mode==='workspace'?['--workspace']:[])],{stdio:['ignore','pipe','inherit'],env:{...process.env,...overrides,LIVEPAGE_STORE:join(dir,'store')}});
    const stop=async signal=>{if(child.exitCode==null&&!child.killed){child.kill(signal);await once(child,'exit')}};
    stops.push(stop);
    return {...JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]),stop};
  };
  return {root,path,start};
}
const replace=(w,base,find,replace)=>rpc(w,'editor/draft',{base,changes:{'main.ts':{find,replace}}});
test('startup workspace consumes a pool slot and keeps both API and file edits private',async t=>{
  const {root,path,start}=await fixture(t);
  const pool=await start('workspace',{LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_MAX_WORKSPACES:'1'});
  const w=pool.workspace;
  assert.ok(w.previewUrl && w.id && w.token!==pool.token);
  assert.equal(w.directory,null);
  assert.equal((await request(pool,'workspaces',{})).status,503);
  assert.equal((await replace(w,0,'template','private')).savedRevision,1);
  assert.equal(await readFile(path,'utf8'),original);
  assert.ok((await request(pool,'DELETE workspaces/'+w.id)).ok);
  const fresh=await rpc(pool,'workspaces',{files:['main.ts'],editing:false});
  assert.notEqual(fresh.id,w.id);
  assert.ok(fresh.directory.startsWith(join(root,'..','store')+'/'));
  assert.equal(await readFile(join(fresh.directory,'main.ts'),'utf8'),original);
  await writeFile(join(fresh.directory,'main.ts'),original.replace('template','local'));
  assert.equal(await readFile(path,'utf8'),original);
});

for(const mode of ['serve','pool'])test(mode+' persists complete changes only and restores checkpoints',async t=>{
  const {start,path}=await fixture(t);
  const first=await start(mode);
  const a=mode==='pool'?await rpc(first,'workspaces',{id:'one'}):first;
  const edit={path:'main.ts',old:'template',new:'saved'};
  const result=await rpc(a,'PATCH source',edit);
  assert.equal(result.savedRevision,1);
  const disk=await readFile(path,'utf8');
  assert.equal(disk,mode==='pool'?original:original.replace('template','saved'));
  const draft=await rpc(a,'editor/draft',{base:1,changes:{'main.ts':{append:'/*temp',tail:'*/'}}});
  assert.equal(draft.savedRevision,1);
  const pending={...edit,old:'saved',new:'wrong'};
  await assert.rejects(rpc(a,'PATCH source',pending),/finish or discard the current draft/);
  await assert.rejects(rpc(a,'editor/draft',pending),/open tail/);
  assert.equal(await readFile(path,'utf8'),disk);
  await first.stop();
  const second=await start(mode);
  const b=mode==='pool'?await rpc(second,'workspaces',{id:'one'}):second;
  assert.equal((await rpc(b,'GET source',{path:'main.ts'})).source,original.replace('template','saved'));
  assert.equal((await rpc(b,'preview')).revision,1);
  if(mode==='pool'){
    const c=await rpc(second,'workspaces',{});
    assert.equal((await rpc(c,'GET source',{path:'main.ts'})).source,original);
    await assert.rejects(rpc(second,'workspaces',{id:'one'}),/409/);
  }
  assert.equal((await rpc(b,'DELETE editor/draft',{base:1,revision:0})).savedRevision,2);
  assert.equal((await rpc(b,'GET source',{path:'main.ts'})).source,original);
  await rpc(b,'DELETE editor/draft',{base:2,revision:1});
  assert.equal((await rpc(b,'GET source',{path:'main.ts'})).source,original.replace('template','saved'));
  const broken=await rpc(b,'editor/draft',{base:3,changes:{'main.ts':'export default ('}});
  assert(broken.error);
  assert.equal(broken.savedRevision,3);
  const temp=await rpc(b,'editor/draft',{base:4,draft:true,changes:{'main.ts':original}});
  assert.equal(temp.savedRevision,3);
  assert.equal((await rpc(b,'GET editor/draft')).changes['main.ts'],original);
  assert.equal((await rpc(b,'PUT editor/draft',{base:5})).savedRevision,5);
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
  // The cached DOM can paint before the viewer socket connects.
  await until(async()=> (await rpc(app,'preview')).viewers.length===1);
  const selector='main button:nth-child(2)';
  const located=await rpc(app,'editor/actions',{base:0,action:'locate',selector});
  assert.equal(located.error,undefined);
  assert.equal(located.target.path,entry);
  const change={base:0,target:located.target,field:'text',value:'Updated'};
  const diff=await rpc(app,'editor/draft',{...change,dryRun:true});
  assert.equal(diff.changes[entry],source.replace('>B<','>Updated<'));
  assert.equal(await readFile(path,'utf8'),source);
  const saved=await rpc(app,'editor/draft',change);
  assert.equal(saved.savedRevision,1);
  await assert.rejects(rpc(app,'editor/draft',{...change,base:1}),/409/);
  await page.getByText('Updated',{exact:true}).waitFor({timeout:5000});
  assert.equal((await rpc(app,'editor/actions',{base:1,selector,expect:'Updated'})).text,'Updated');
  assert.equal((await rpc(app,'GET source',{path:entry})).source,diff.changes[entry]);
  const errors=[];
  page.on('pageerror',e=>errors.push(e.message));
  for(const mode of ['static','hydrate','chunks']){
    const build=await rpc(app,'build',{base:1,mode});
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
  const {target}=await rpc(app,'editor/targets',{base:0,path:'App.tsx',tag:'button'});
  const change={base:0,target,field:'text',value:'Hello'};
  await assert.rejects(rpc(app,'editor/draft',change),/Shared element/);
  await assert.rejects(rpc(app,'editor/draft',{...change,scope:'all',field:'class'}),/Dynamic/);
  assert.equal((await rpc(app,'preview')).revision,0);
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
  const document=await page.goto(app.previewUrl);
  assert.match(await document.text(),/<iframe data-livepage[^>]+src="\/site\/index.html"/);
  const frame=page.frameLocator('iframe');
  await frame.getByText('A',{exact:true}).waitFor({timeout:5000});
  await until(async()=> (await rpc(app,'preview')).viewers.length===1);
  const selector='main button:nth-child(2)';
  const {target,error}=await rpc(app,'editor/actions',{base:0,action:'locate',selector});
  assert.equal(error,undefined);
  const saved=await rpc(app,'editor/draft',{base:0,target,field:'text',value:'Revised'});
  assert.equal(saved.savedRevision,1);
  await frame.locator('button').filter({hasText:'iconRevised'}).waitFor({timeout:5000});
  assert.equal(await readFile(path,'utf8'),source.replace('>B<','>Revised<'));
  assert.equal(await frame.locator('body').evaluate(el=>el.ownerDocument.defaultView.runs),1);
  const changed = 'window.runs=sessionStorage.runs=Number(sessionStorage.runs??0)+1;document.body.dataset.updated="yes"';
  const updated=await rpc(app,'editor/draft',{base:1,changes:{'page.js':changed}});
  assert.equal(updated.savedRevision,2);
  await frame.locator('body[data-updated]').waitFor({timeout:5000});
  assert.equal(await frame.locator('body').evaluate(el=>el.ownerDocument.defaultView.runs),2);
  const empty=await rpc(app,'editor/draft',{base:2,changes:{'index.html':''}});
  assert.equal(empty.savedRevision,2);
  assert.match(empty.error,/empty HTML/);
  assert.equal(await readFile(path,'utf8'),source.replace('>B<','>Revised<'));
  const restored=await rpc(app,'DELETE editor/draft',{base:3});
  await frame.locator('a').click();
  await frame.getByText('Second').waitFor({timeout:5000});
  const build=await rpc(app,'build',{base:restored.savedRevision,manifest:true});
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
    await assert.rejects(rpc(app,'editor/actions',{base:0,selector:'button'}),/select one viewer/);
    const first=await rpc(app,'editor/actions',{base:0,viewer:viewers[0],selector:'button',action:'click',expect:'1'});
    assert.equal(first.text,'1');
    assert.equal((await rpc(app,'editor/actions',{base:0,viewer:viewers[1],selector:'button'})).text,'0');
    const {reviewUrl}=await rpc(app,'build',{base:0,mode:'hydrate'});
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
  await rpc(w,'editor/draft',{base:0,changes});
  await admin.stop();
  const resumed=await rpc(await start('pool'),'workspaces',{id:w.id});
  assert.deepEqual((await rpc(resumed,'GET source',{})).files.sort(),['main.ts','new.ts']);
  const source=await rpc(resumed,'GET source',{path:'new.ts'});
  assert.equal(source.source,changes['new.ts']);
  assert.equal(await readFile(join(root,'old.ts'),'utf8'),'export const removeMe=1');
  await rpc(resumed,'DELETE editor/draft',{base:1,revision:0});
  assert.deepEqual((await rpc(resumed,'GET source',{})).files.sort(),['main.ts','old.ts']);
});

for(const direct of [false,true])test('first '+(direct?'direct':'API')+' checkpoint survives SIGKILL and supports undo',async t=>{
  const {start,path,root}=await fixture(t);
  const changed=original.replace('template','checkpoint');
  const app=await start();
  if(direct){
    await writeFile(path,changed);
    await until(async()=> (await rpc(app,'preview')).savedRevision>0);
  }else{
    const draft=await rpc(app,'editor/draft',{base:0,draft:true,changes:{'main.ts':changed,'sub/new.ts':'export const n=1'}});
    assert.equal(draft.savedRevision,0);
    assert.equal(await readFile(path,'utf8'),original);
    assert.equal((await rpc(app,'PUT editor/draft',{base:draft.revision})).savedRevision,1);
  }
  await app.stop('SIGKILL');
  const next=await start();
  const {revision,savedRevision}=await rpc(next,'preview');
  assert(revision>0);
  assert.equal(savedRevision,revision);
  assert.equal(await readFile(path,'utf8'),changed);
  if(!direct)assert.equal(await readFile(join(root,'sub/new.ts'),'utf8'),'export const n=1');
  await rpc(next,'DELETE editor/draft',{base:revision,revision:0});
  assert.equal(await readFile(path,'utf8'),original);
  if(!direct)await assert.rejects(readFile(join(root,'sub/new.ts')),{code:'ENOENT'});
});

test('no partial writes, no symlink writes and no persisted invalid drafts',async t=>{
  const {path,root,start}=await fixture(t);
  await symlink(path,join(root,'other.ts'));
  const app=await start();
  const changes={'main.ts':original.replace('template','unsafe'),'other.ts':'export const x=1'};
  await assert.rejects(rpc(app,'editor/draft',{base:0,changes}),/symlink/);
  assert.equal((await rpc(app,'preview')).revision,0);
  assert.equal(await readFile(path,'utf8'),original);
  assert.equal((await rpc(app,'editor/draft',{base:0,changes:{'main.ts':original}})).revision,0);
  const temp=await rpc(app,'editor/draft',{base:0,draft:true,changes:{'main.ts':original.replace('template','testing')}});
  assert.equal(temp.savedRevision,0);
  await assert.rejects(rpc(app,'build',{base:1}),/409/);
  const restored=await rpc(app,'DELETE editor/draft',{base:1});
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
  assert.equal((await fetch(app.url+'v2/editor/source.zip')).status,401);
  const download=await fetch(app.url+'v2/editor/source.zip',{headers:{authorization:'Bearer '+app.token}});
  assert(download.ok);
  const zip=Buffer.from(await download.arrayBuffer());
  assert(zip.includes('main.ts'));
  assert(!zip.includes('.env'));
  const build=await rpc(app,'build',{base:0,manifest:true});
  assert.equal(build.files['icon.png'].bytes,bytes.length);
  assert.deepEqual(Buffer.from(await (await fetch(new URL('icon.png',build.reviewUrl))).arrayBuffer()),bytes);
});

test('incremental chunks keep unchanged module and dependency hashes',async t=>{
  const {root,start}=await fixture(t,'main.ts','import {label} from "./label"; export default (root:HTMLElement)=>root.textContent=label');
  await writeFile(join(root,'label.ts'),'export const label="Here"');
  const w=await start('pool');
  const app=await rpc(w,'workspaces',{});
  const build=await rpc(app,'build',{base:0,mode:'chunks'});
  await rpc(app,'editor/draft',{base:0,changes:{'label.ts':{find:'Here',replace:'There'}}});
  const diff=await rpc(app,'build',{base:1,mode:'chunks',since:build.id});
  assert.equal(diff.changed.length,1);
  assert.match(await asset(diff,diff.changed[0]),/There/);
});

test('invalid unused modules stay drafts until the batch is complete',async t=>{
  const {start,path}=await fixture(t);
  const app=await start();
  const changed=original.replace('template','new');
  const draft=await rpc(app,'editor/draft',{base:0,changes:{'main.ts':changed,'InProgress.tsx':'export default () => <div>'}});
  assert(draft.error);
  assert.equal(draft.savedRevision,0);
  assert.equal(await readFile(path,'utf8'),original);
  const done=await rpc(app,'editor/draft',{base:draft.revision,changes:{'InProgress.tsx':{append:'ok</div>'}}});
  assert.equal(done.savedRevision,2);
  assert.equal(await readFile(path,'utf8'),changed);
});

test('stream discard does not write placeholder bytes and save survives a second restart',async t=>{
  const {start,path}=await fixture(t);
  const a=await start();
  const draft=await rpc(a,'editor/draft',{base:0,changes:{'main.ts':{append:'/*open',tail:'*/'}}});
  await assert.rejects(rpc(a,'PUT editor/draft',{base:draft.revision}),/incomplete/);
  assert.equal(await readFile(path,'utf8'),original);
  await a.stop();
  const b=await start();
  assert.equal((await rpc(b,'preview')).revision,0);
  assert.equal((await replace(b,0,'template','final')).savedRevision,1);
  await b.stop();
  const c=await start();
  assert.equal((await rpc(c,'preview')).savedRevision,1);
  assert.equal((await rpc(c,'GET source',{path:'main.ts'})).source,original.replace('template','final'));
});

test('review comments and pinned bytes survive closing and reopening a workspace',async t=>{
  const {start}=await fixture(t);
  const admin=await start('pool');
  const a=await rpc(admin,'workspaces',{});
  const built=await rpc(a,'build',{base:0});
  const archive=Buffer.from(await (await fetch(built.downloadUrl)).arrayBuffer());
  const comment={text:'Keep the first version',route:'/',viewport:{width:800,height:600}};
  await rpc(a,'editor/comments',{base:0,comment});
  await replace(a,0,'template','later');
  await admin.stop();
  const b=await rpc(await start('pool'),'workspaces',{id:a.id});
  assert.equal((await rpc(b,'preview')).savedRevision,1);
  assert.deepEqual((await rpc(b,'editor/comments',{base:0})).comments,[comment]);
  const key=new URL(b.previewUrl).searchParams.get('preview');
  const reopened=await fetch(b.url+'download/'+key+'/0');
  assert.equal(reopened.status,200);
  assert.deepEqual(Buffer.from(await reopened.arrayBuffer()),archive);
});

async function until(fn) {
  for(let i=0;i<200;i++){
    if(await fn())return;
    await new Promise(resolve=>setTimeout(resolve,40));
  }
  assert.fail('timed out waiting for the workspace to update');
}
for(const mode of ['pool','serve'])test(mode+' watches direct writes, recovers from partial input, and mirrors API saves',async t=>{
  const {root,start,path}=await fixture(t);
  const host=await start(mode);
  const w=mode==='pool'?await rpc(host,'workspaces',{files:['main.ts']}):host;
  const dir=mode==='pool'?w.directory:root;
  assert(dir);
  const file=join(dir,'main.ts');
  assert.equal(await readFile(file,'utf8'),original);
  await writeFile(file,'export default (');
  await until(async()=>!!(await rpc(w,'preview')).error);
  await writeFile(file,original.replace('template','disk'));
  await until(async()=> (await rpc(w,'preview')).savedRevision===2);
  assert.match((await rpc(w,'GET source',{path:'main.ts'})).source,/disk/);
  await replace(w,2,'disk','api');
  assert.match(await readFile(file,'utf8'),/api/);
  await new Promise(resolve=>setTimeout(resolve,250));
  assert.equal((await rpc(w,'preview')).revision,3);
  if(mode==='pool'){
    assert.equal(await readFile(path,'utf8'),original);
    await assert.rejects(rpc(w,'PUT editor/files',{paths:['../escape.ts']}),/409/);
    const second=await rpc(host,'workspaces',{files:['main.ts']});
    assert.equal(await readFile(join(second.directory,'main.ts'),'utf8'),original);
  }
});

test('page reports asynchronous errors and inspects the active viewer without loading the JSON template',async t=>{
  const {start}=await fixture(t,'main.ts',`export default (root:HTMLElement)=>{
    root.innerHTML='<h1>Viewer</h1><button>Increment</button>';
    setTimeout(()=>console.error('late error'),10);
  }`);
  const w=await rpc(await start('pool'),'workspaces',{});
  const inspected=await rpc(w,'preview',{selector:'h1',expect:'Viewer'});
  assert.equal(inspected.text,'Viewer');
  assert.equal(inspected.ok,false);
  assert(inspected.issues.includes('late error'));
  await until(async()=>(await rpc(w,'preview')).clients===0);
  const {chromium}=await import('playwright-core');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  const requests=[];
  page.on('request',r=>requests.push(new URL(r.url()).pathname));
  await page.goto(w.previewUrl);
  await page.getByText('Viewer',{exact:true}).waitFor();
  await until(async()=> (await rpc(w,'preview')).viewers.length===1);
  assert(!requests.includes('/template.json'));
  const view=await rpc(w,'preview',{selector:'body',base:0,waitMs:60});
  assert.equal(view.controls[0].label,'Increment');
  assert(view.viewer);
  assert(view.issues.includes('late error'));
  await assert.rejects(rpc(w,'preview',{base:1}),/409/);
});

test('checker uses the saved overlay, filters rules and keeps tool failures visible',async t=>{
  const {start,root}=await fixture(t);
  const tools=join(root,'tools');
  await mkdir(tools);
  const {chmod}=await import('node:fs/promises');
  const script=join(tools,'ast-grep');
  await writeFile(join(root,'sgconfig.yml'),'ruleDirs: []');
  await writeFile(script,`#!/usr/bin/env node
const fs=require('node:fs');
if (!fs.readFileSync('main.ts','utf8').includes('changed'))process.exit(2);
console.log(JSON.stringify(['one','two'].map(ruleId=>({ruleId,message:'Fix this',severity:'error',file:'main.ts',range:{start:{line:0,column:1}}}))));
process.exitCode=1;`);
  await chmod(script,0o755);
  const host=await start('pool',{PATH:tools+':'+process.env.PATH});
  const w=await rpc(host,'workspaces',{});
  await replace(w,0,'template','changed');
  const result=await rpc(w,'lint',{base:1,ignore:['one']});
  assert.equal(result.summary.filtered,1);
  assert.equal(result.issues[0].rule,'two');
  assert.equal(result.issues[0].column,2);
  assert.match(result.issues[0].excerpt,/changed/);
  assert.equal(result.ok,false);
  assert((await rpc(w,'lint',{ignore:['one','two']})).ok);
  await mkdir(join(root,'config'));
  await writeFile(join(root,'config','rule.yml'),'id: one');
  const custom=await rpc(w,'lint',{config:{'ast-grep':'config/rule.yml'}});
  assert.equal(custom.run[0]?.config,'config/rule.yml');
  assert.equal((await rpc(w,'lint',{config:{missing:'config/rule.yml'}})).failures[0].tool,'missing');
  const failed=await rpc(w,'lint',{tools:['eslint'],config:{eslint:'absent.js'}});
  assert.equal(failed.ok,false);
  assert.equal(failed.failures.length,1);
  await rpc(w,'editor/draft',{base:1,draft:true,changes:{'main.ts':original}});
  await assert.rejects(rpc(w,'lint',{}),/save a complete/);
});

test('Chrome page inspection starts clean and reports missing application resources',async t=>{
  const {start}=await fixture(t);
  const w=await start('serve',{LIVEPAGE_BROWSER:'chrome'});
  const first=await rpc(w,'preview',{expect:'template',waitMs:250});
  assert.deepEqual(first.issues,[]);
  assert.equal(first.ok,true);
  await rpc(w,'editor/draft',{base:0,changes:{'main.ts':original+";fetch('/missing.json')"}});
  const next=await rpc(w,'preview',{selector:'body',base:1,waitMs:250});
  assert.equal(next.ok,false);
  assert(next.issues.includes('404 /missing.json'));
});

test('v2 separates pool, workspace and browser credentials and pins exports to a revision',async t=>{
  const {start}=await fixture(t);
  const admin=await start('pool');
  const call=(app,name,body,token=app.token)=>request({...app,token},name,body??{});
  const a=await (await call(admin,'workspaces',{})).json();
  const b=await (await call(admin,'workspaces',{})).json();
  const invitation=await (await call(a,'viewers',{})).json();
  for(const key of [admin.token,b.token,invitation.viewer,new URL(invitation.url).hash.slice(1)]){
    assert.equal((await call(a,'preview',null,key)).status,401);
  }
  assert.equal((await call(admin,'workspaces',{},a.token)).status,401);
  const draft=await (await call(a,'editor/draft',{base:0,draft:true,changes:{'main.ts':original.replace('template','updated')}})).json();
  assert.equal(draft.savedRevision,0);
  assert.equal((await call(a,'build',{base:1})).status,409);
  assert.equal((await (await call(a,'PUT editor/draft',{base:1})).json()).savedRevision,1);
  const release=await (await call(a,'build',{base:1})).json();
  assert.equal(release.revision,1);
  assert.equal((await call(a,'build',{base:0})).status,409);
  const output=await request(a,'build',{base:1},{accept:'application/zip'});
  assert.equal(output.headers.get('content-type'),'application/zip');
  assert(Buffer.from(await output.arrayBuffer()).includes('updated'));
  assert.equal((await (await call(b,'preview')).json()).revision,0);
});

test('cached previews mount without waiting for the first socket response',async t=>{
  const {start}=await fixture(t);
  const {chromium}=await import('playwright-core');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.addInitScript(()=>{window.WebSocket=class {}});
  const w=await rpc(await start('pool'),'workspaces',{});
  await page.goto(w.previewUrl);
  assert.equal(await page.locator('#root').textContent(),'template');
});

test('the shared browser drops storage when switching between workspace origins',async t=>{
  const {start}=await fixture(t,'main.ts',`export default (el:HTMLElement)=>{
    el.innerHTML='<h1>'+(localStorage.seen||document.cookie?'reused':'fresh')+'</h1>';
    localStorage.seen='yes';
    document.cookie='seen=true';
  }`);
  const pool=await start('pool');
  const a=await rpc(pool,'workspaces',{}),b=await rpc(pool,'workspaces',{});
  for(const w of [a,b,a]){
    const result=await rpc(w,'preview',{sandbox:true,selector:'h1'});
    assert.equal(result.text,'fresh');
    assert.equal((await rpc(w,'preview')).clients,0);
  }
});

test('pool coalesces a truncate followed by a write and still accepts an empty file',async t=>{
  const {start}=await fixture(t);
  const host=await start('pool');
  const w=await rpc(host,'workspaces',{files:['main.ts']});
  const file=join(w.directory,'main.ts');
  await writeFile(file,'');
  await new Promise(resolve=>setTimeout(resolve,38));
  await writeFile(file,original.replace('template','changed'));
  await until(async()=> (await rpc(w,'GET source',{path:'main.ts'})).source.includes('changed'));
  assert.equal((await rpc(w,'preview')).savedRevision,1);
  await writeFile(file,'');
  await until(async()=> (await rpc(w,'GET source',{path:'main.ts'})).source==='');
});

test('a read-only pool needs no SQLite file and another pool can reopen the first save',async t=>{
  const {root,start}=await fixture(t);
  const {readdir}=await import('node:fs/promises');
  const files=async()=> (await readdir(join(root,'..','store'))).filter(f=>f.endsWith('.sqlite'));
  const first=await start('pool');
  const second=await start('pool');
  const w=await rpc(first,'workspaces',{id:'draft'});
  assert.deepEqual(await files(),[]);
  assert.equal((await replace(w,0,'template','complete')).savedRevision,1);
  assert.equal((await files()).length,1);
  const reopened=await rpc(second,'workspaces',{id:'draft'});
  assert.match((await rpc(reopened,'GET source',{path:'main.ts'})).source,/complete/);
});

test('a small module graph stays inline even when the vendor script is large',async t=>{
  const {root,start}=await fixture(t,'main.ts',`import message from 'large-lib';
    export default (el:HTMLElement)=>{el.textContent=message.slice(0,5)}`);
  const deps=join(root,'node_modules');
  await rm(deps);
  await mkdir(join(deps,'large-lib'),{recursive:true});
  await writeFile(join(deps,'large-lib/index.js'),`export default "hello${'a'.repeat(300000)}"`);
  const w=await rpc(await start('pool'),'workspaces',{});
  const shell=await (await fetch(w.url)).text();
  assert(shell.includes('id="lp-first"'));
  assert(shell.includes('src="./vendor.js"'));
  assert(shell.length<260000);
  const {chromium}=await import('playwright-core');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.addInitScript(()=>{window.WebSocket=class {}});
  await page.goto(w.previewUrl);
  assert.equal(await page.locator('#root').textContent(),'hello');
});

test('a framework-sized native preview mounts without fetching the vendor again',async t=>{
  const {start}=await fixture(t,'App.tsx','export default function App(){return <h1>Initial page</h1>}');
  const w=await rpc(await start('pool'),'workspaces',{});
  const {chromium}=await import('playwright-core');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  let requests=0;
  page.on('request',r=>{if(new URL(r.url()).pathname==='/vendor.js')requests++});
  await page.goto(w.url);
  await page.getByRole('heading',{name:'Initial page'}).waitFor({timeout:5000});
  assert.equal(requests,0);
  assert.equal(await page.locator('script[data-livepage-vendor]').count(),0);
});

test('named opens claim an ID before doing checkout work and release it on failure',async t=>{
  const {start}=await fixture(t);
  const pool=await start('pool',{LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_MAX_WORKSPACES:'2'});
  const id='concurrent';
  const bad={id,files:['../missing']};
  assert.equal((await request(pool,'workspaces',bad)).status,400);
  const pair=await Promise.all([request(pool,'workspaces',{id}),request(pool,'workspaces',{id})]);
  assert.deepEqual(pair.map(r=>r.status).sort(),[200,409]);
  assert.equal((await request(pool,'workspaces',bad)).status,409);
  const other=await rpc(pool,'workspaces',{id:'other'});
  assert.equal((await request(pool,'workspaces',{id})).status,409);
  assert.equal((await request(pool,'workspaces',{id:''})).status,400);
  assert.equal((await request(pool,'workspaces',{})).status,503);
  assert.equal((await request(pool,'DELETE workspaces/'+id)).status,204);
  const reopened=await rpc(pool,'workspaces',{id});
  assert.notEqual(reopened.url,other.url);
});

test('closing a workspace promptly ends pending preview reads',async t=>{
  const {start}=await fixture(t);
  const pool=await start('pool',{LIVEPAGE_BROWSER_WARM:'0'});
  const w=await rpc(pool,'workspaces',{});
  const pending=Promise.all([undefined,null].map(steps=>request(w,'preview',{waitMs:5000,steps})));
  await new Promise(r=>setTimeout(r,60));
  assert.equal((await request(pool,'DELETE workspaces/'+w.id)).status,204);
  const result=await Promise.race([pending,new Promise(r=>setTimeout(r,1000).unref())]);
  assert.deepEqual(result?.map(r=>r.status),[410,410]);
});

test('batch admission is bounded, atomic and returns independent workspaces',async t=>{
  const {start}=await fixture(t);
  const pool=await start('pool',{LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_MAX_WORKSPACES:'3'});
  for(const body of [{count:0},{count:1025},{count:1,id:'named'},{count:2,editing:true},{count:2,files:[]}]){
    assert.equal((await request(pool,'workspaces',body)).status,400);
  }
  const resident=await rpc(pool,'workspaces',{});
  assert.equal((await request(pool,'workspaces',{count:3})).status,503);
  const [a,b]=await rpc(pool,'workspaces',{count:2});
  for(const key of ['id','url','token','agentToken','sourceToken','previewUrl']){
    assert.equal(new Set([resident[key],a[key],b[key]]).size,3,key);
  }
  assert.equal((await request(pool,'workspaces',{})).status,503);
  assert.equal((await request({...a,token:b.token},'preview',{})).ok,false);
  const saved=await rpc(a,'editor/draft',{base:0,changes:{'main.ts':original.replace('template','edited')}});
  assert.equal(saved.savedRevision,1);
  assert.equal((await rpc(b,'preview',{})).savedRevision,0);
  assert.equal((await request(pool,'DELETE workspaces/'+a.id)).status,204);
  assert.equal((await rpc(pool,'workspaces',{count:1})).length,1);
});

test('a large batch returns capacity one workspace at a time',async t=>{
  const {start}=await fixture(t);
  const pool=await start('pool',{LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_MAX_WORKSPACES:'64'});
  const all=await rpc(pool,'workspaces',{count:64});
  assert.equal(new Set(all.map(w=>w.url)).size,64);
  assert.equal((await request(pool,'DELETE workspaces/'+all[30].id)).status,204);
  assert.equal((await request(pool,'workspaces',{count:2})).status,503);
  const replacement=await rpc(pool,'workspaces',{});
  assert(!all.some(w=>w.id===replacement.id));
  assert.equal((await request(pool,'workspaces',{})).status,503);
  assert.equal((await rpc(all[63],'preview',{})).revision,0);
});

test('Linux pools reserve descriptor table space without holding extra sockets',{skip:process.platform!=='linux'},async t=>{
  const {start}=await fixture(t);
  const pool=await start('pool',{LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_MAX_WORKSPACES:'128'});
  const w=await rpc(pool,'workspaces',{});
  const {pid}=await rpc(w,'preview',{});
  const limits=await readFile('/proc/'+pid+'/limits','utf8');
  if(Number(/Max open files\s+(\d+)/.exec(limits)?.[1])<256)return t.skip('small descriptor limit');
  const table=async()=>Number(/^FDSize:\s+(\d+)/m.exec(await readFile('/proc/'+pid+'/status','utf8'))[1]);
  const initial=await table();
  assert.ok(initial>=160,'allow room for listeners and active clients');
  assert.equal((await rpc(pool,'workspaces',{count:127})).length,127);
  assert.equal(await table(),initial);
});
