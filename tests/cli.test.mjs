import {test} from 'node:test';
import {execFileSync,spawnSync} from 'node:child_process';
import {mkdtemp,mkdir,writeFile,readFile,rm,symlink,stat} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import assert from 'node:assert/strict';
import {chromium} from 'playwright-core';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const run=(cwd,...args)=>execFileSync(bin,args,{cwd,stdio:'pipe',encoding:'utf8',timeout:30000}).trim();
const raw=(cwd,...args)=>JSON.parse(run(cwd,...args,'--json'));
const fail=(cwd,...args)=>{
  const r=spawnSync(bin,args,{cwd,encoding:'utf8',timeout:10000});
  assert.notEqual(r.status,0);
  return r.stdout+r.stderr;
};
async function setup(t){
  const dir=await mkdtemp(join(tmpdir(),'lp-cli-'));
  const app=join(dir,'app'),blank=join(dir,'blank');
  await mkdir(app);await mkdir(blank);
  t.after(async()=>{
    for(const cwd of [app,blank])spawnSync(bin,['stop'],{cwd,timeout:2000});
    await rm(dir,{recursive:true,force:true});
  });
  return {app,blank,dir};
}
test('short CLI, one daemon, automatic warm, visual preview and file output',async t=>{
  const {dir,app,blank}=await setup(t);
  assert.match(run(dir,'--help'),/dev/);
  assert.match(fail(dir,'agent','state'),/livepage state/);
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  await writeFile(join(app,'App.tsx'),'export default () => <h1>Original</h1>');
  const sessions=raw(dir,'daemon',app,blank);
  assert.equal(sessions.length,2);
  assert.equal(sessions[0].pid,sessions[1].pid);
  assert(!JSON.stringify(sessions).includes('token'));
  assert((await stat(join(app,'.livepage-cache'))).isDirectory());
  assert.match(run(app,'preview'),/^http:/);
  assert.match(run(blank,'state'),/waiting/i);
  const env={...process.env,LIVEPAGE_URL:'http://127.0.0.1:1/',LIVEPAGE_TOKEN:'test'};
  assert.match(execFileSync(bin,['-C',blank,'state'],{env,encoding:'utf8',stdio:'pipe'}),/waiting/i);
  assert.match(fail(blank,'page'),/waiting/);
  assert.match(fail(app,'daemon'),/already running/);
  assert.match(run(app,'edit','App.tsx','Original','Updated'),/saved/);
  assert.match(run(dir,'-C',app,'inspect','App.tsx'),/Updated/);
  assert.match(fail(app,'edit','App.tsx','Original','missing'),/match/);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(raw(blank,'preview').url);
  await writeFile(join(blank,'App.tsx'),'export default () => <h1>New app</h1>');
  await page.getByText('New app').waitFor({timeout:10000});
  assert.match(run(blank,'page','h1'),/New app/);
  assert.match(run(app,'screenshot','view.png'),/view.png/);
  assert.equal((await readFile(join(app,'view.png'))).subarray(1,4).toString(),'PNG');
  assert.match(run(app,'build'),/dist/);
  const html=await readFile(join(app,'dist/index.html'),'utf8');
  assert.match(html,/assets\/app-[a-f0-9]+\.js/);
  assert.doesNotMatch(html,/livepageInspect|WebSocket/);
  await page.goto('file://'+join(app,'dist/index.html'));
  await page.getByText('Updated').waitFor({timeout:5000});
  assert.match(run(app,'build','--zip','app.zip','--base','https://cdn.example/test/'),/app.zip/);
  assert.match(execFileSync('unzip',['-p',join(app,'app.zip'),'index.html'],{encoding:'utf8'}),/https:\/\/cdn.example\/test\/assets\//);
  assert.match(run(app,'build'),/0 changed/);
  assert.match(fail(app,'edit',JSON.stringify({base:1,changes:{'App.tsx':'export default ('}})),/App.tsx/);
  assert.match(fail(app,'build'),/App.tsx|draft/);
  assert.match(run(app,'stop'),/stopped/);
  assert.match(run(blank,'preview'),/^http:/);
  await browser.close();
  const revision=raw(blank,'state').savedRevision;
  run(blank,'stop');
  for(let n=0;n<100&&await stat(join(blank,'.livepage/session.json')).catch(()=>null);n++)await new Promise(done=>setTimeout(done,20));
  run(blank,'daemon');
  assert.equal(raw(blank,'state').savedRevision,revision);
});

test('preview can serve a Vite dist without starting a project or exposing source',async t=>{
  const {app,dir}=await setup(t);
  const out=join(app,'dist');
  await mkdir(out);
  await writeFile(join(out,'index.html'),'<h1>Built page</h1>');
  await writeFile(join(out,'app.js'),'console.log(1)');
  await writeFile(join(dir,'secret.txt'),'private');
  await symlink(join(dir,'secret.txt'),join(out,'leak.txt'));
  const {spawn}=await import('node:child_process');
  const {once}=await import('node:events');
  const child=spawn(bin,['preview','--json','--outDir','dist'],{cwd:app});
  t.after(()=>child.kill());
  const {url}=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(5000)}))[0]);
  assert(url);
  assert.equal(await (await fetch(url)).text(),'<h1>Built page</h1>');
  assert.match((await fetch(url+'app.js')).headers.get('content-type'),/javascript/);
  assert.equal((await fetch(url+'leak.txt')).status,404);
  assert.equal((await fetch(url+'missing.js')).status,404);
  assert.equal((await fetch(url+'dashboard',{headers:{accept:'text/html'}})).status,200);
  await assert.rejects(stat(join(app,'.livepage')));
});

test('stdin edits, short errors, JSON and lint filters share one saved revision',async t=>{
  const {blank}=await setup(t);
  await mkdir(join(blank,'node_modules','.bin'),{recursive:true});
  await writeFile(join(blank,'node_modules','.bin','tsc'),"#!/bin/sh\necho 'main.ts(1,7): error TS2322: wrong type'\nexit 1\n",{mode:0o755});
  await writeFile(join(blank,'tsconfig.json'),JSON.stringify({compilerOptions:{skipLibCheck:true},files:['main.ts']}));
  run(blank,'daemon');
  const src='const bad: number="wrong"; export default (root: HTMLElement) => {root.textContent=String(bad)}';
  const edit=spawnSync(bin,['edit','main.ts'],{cwd:blank,input:src,encoding:'utf8'});
  assert.equal(edit.stdout.trim(),'r1 saved');
  assert.equal(await readFile(join(blank,'main.ts'),'utf8'),src);
  assert.match(fail(blank,'lint','main.ts'),/main.ts:1:\d+ error typescript:TS2322/);
  assert.match(fail(blank,'lint','main.ts'),/1 error$/m);
  assert.match(run(blank,'lint','--ignore','TS2322'),/0 errors, 1 filtered/);
  assert.equal(raw(blank,'lint','--ignore','typescript:TS2322').ok,true);
});

test('a selector screenshot can crop a standalone HTML page',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<!doctype html><h1>Heading</h1>');
  run(app,'daemon');
  run(app,'screenshot','heading.png','--selector','h1');
  const png=await readFile(join(app,'heading.png'));
  assert.equal(png.subarray(1,4).toString(),'PNG');
  assert(png.readUInt32BE(20)<100);
});

test('custom output directories never enter the preview, even after a restart',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<h1>Hi</h1>');
  await writeFile(join(app,'logo.png'),'image');
  run(app,'daemon');
  run(app,'build','--outDir','release');
  await new Promise(done=>setTimeout(done,150));
  assert.equal(raw(app,'state').revision,0);
  run(app,'stop');
  for(let n=0;n<100&&await stat(join(app,'.livepage/session.json')).catch(()=>null);n++)await new Promise(done=>setTimeout(done,20));
  run(app,'daemon');
  assert.deepEqual(raw(app,'inspect').files,['index.html']);
  assert.match(run(app,'build','--outDir','release'),/0 changed/);
  await assert.rejects(stat(join(app,'release/release/index.html')));
});

test('a bare Vue folder compiles the first SFC without spawning Node',async t=>{
  const {blank}=await setup(t);
  const env={...process.env,PATH:''};
  execFileSync(bin,['daemon'],{cwd:blank,env,stdio:'pipe'});
  const src=(await readFile('examples/vue/App.vue','utf8')).replace('Vue preview','Vue &amp; &copy; 你好');
  const edit=spawnSync(bin,['edit','App.vue'],{cwd:blank,input:src,encoding:'utf8'});
  assert.equal(edit.stdout.trim(),'r1 saved',edit.stderr);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(raw(blank,'preview').url);
  const check=async()=>{
    await page.getByText('Vue & © 你好').waitFor({timeout:5000});
    assert.equal(await page.locator('h1').evaluate(el=>getComputedStyle(el).color),'rgb(0, 128, 128)');
    await page.getByText('Count 0').click({timeout:3000});
    await page.getByText('Count 1').waitFor({timeout:3000});
  };
  await check();
  run(blank,'build');
  await page.goto('file://'+join(blank,'dist/index.html'));
  await check();
  assert.match(fail(blank,'edit','App.vue','</h1>','</oops>'),/tag|App.vue/i);
  assert.equal(await readFile(join(blank,'App.vue'),'utf8'),src);
});

test('blank dev starts without a journal sync and checkpoints the first disk edit',async t=>{
  const {blank}=await setup(t);
  run(blank,'daemon');
  const {readdir}=await import('node:fs/promises');
  const journal=join(blank,'.livepage');
  for(const file of await readdir(journal)){
    if(file.endsWith('.sqlite')) assert.equal((await stat(join(journal,file))).size,0);
  }
  const html=await (await fetch(raw(blank,'preview').url)).text();
  assert.doesNotMatch(html,/src="\.\/(?:vendor|app)\.js"/);
  await writeFile(join(blank,'App.tsx'),'export default () => <h1>Saved</h1>');
  for(let n=0;n<100&&raw(blank,'state').savedRevision===0;n++)await new Promise(done=>setTimeout(done,20));
  assert.equal(raw(blank,'state').savedRevision,1);
  run(blank,'stop');
  for(let n=0;n<100&&await stat(join(journal,'session.json')).catch(()=>null);n++)await new Promise(done=>setTimeout(done,20));
  run(blank,'daemon');
  assert.equal(raw(blank,'state').savedRevision,1);
});
