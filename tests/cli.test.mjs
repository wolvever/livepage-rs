import {once} from 'node:events';
import {test} from 'node:test';
import {execFileSync,spawn,spawnSync} from 'node:child_process';
import {mkdtemp,mkdir,writeFile,readFile,rename,rm,symlink,stat} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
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
async function writeSource(cwd,file,source){
  const before=raw(cwd,'preview').revision;
  await writeFile(join(cwd,file),source);
  for(let n=0;n<120;n++){
    const result=spawnSync(bin,['preview','--json'],{cwd,encoding:'utf8'});
    const state=JSON.parse(result.stdout);
    if(state.revision>before && (state.error || state.savedRevision===state.revision))return state;
    await new Promise(done=>setTimeout(done,20));
  }
  throw Error('source change not observed');
}

test('short CLI, one daemon, automatic warm, visual preview and file output',async t=>{
  const {dir,app,blank}=await setup(t);
  assert.match(run(dir,'--help'),/dev/);
  assert.doesNotMatch(run(dir,'--help'),/^  (edit|files|inspect|diff|agent|state|daemon)\b/m);
  await symlink(resolve('node_modules'),join(app,'node_modules'));
  await writeFile(join(app,'App.tsx'),'export default () => <h1>Original</h1>');
  const sessions=raw(dir,'dev','-d',app,blank);
  assert.equal(sessions.length,2);
  assert.equal(sessions[0].pid,sessions[1].pid);
  assert(!JSON.stringify(sessions).includes('token'));
  assert((await stat(join(app,'.livepage/cache'))).isDirectory());
  assert.match(run(app,'preview'),/^http:/);
  assert.match(run(blank,'preview'),/waiting/i);
  const env={...process.env,LIVEPAGE_URL:'http://127.0.0.1:1/',LIVEPAGE_TOKEN:'test'};
  assert.match(execFileSync(bin,['-C',blank,'preview'],{env,encoding:'utf8',stdio:'pipe'}),/waiting/i);
  assert.match(fail(blank,'preview','h1'),/waiting/);
  assert.equal(raw(app,'dev','-d')[0].url,sessions[0].url);
  assert.equal((await writeSource(app,'App.tsx','export default () => <h1>Updated</h1>')).savedRevision,1);
  assert.match(await readFile(join(app,'App.tsx'),'utf8'),/Updated/);
  assert.match(run(app,'preview','h1','--expect','Updated'),/Updated/);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(raw(blank,'preview').url);
  await writeFile(join(blank,'App.tsx'),'export default () => <h1>New app</h1>');
  await page.getByText('New app').waitFor({timeout:10000});
  assert.match(run(blank,'preview','h1'),/New app/);
  assert.match(run(app,'preview','--screenshot','view.png'),/view.png/);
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
  assert.match((await writeSource(app,'App.tsx','export default (')).error,/App.tsx/);
  assert.match(fail(app,'build'),/App.tsx|draft/);
  assert.match(run(app,'stop'),/stopped/);
  assert.match(run(blank,'preview'),/^http:/);
  await browser.close();
  const revision=raw(blank,'preview').savedRevision;
  run(blank,'stop');
  for(let n=0;n<100&&await stat(join(blank,'.livepage/session.json')).catch(()=>null);n++)await new Promise(done=>setTimeout(done,20));
  run(blank,'dev','-d');
  assert.equal(raw(blank,'preview').savedRevision,revision);
});

test('mixing new and running projects preserves argument order',async t=>{
  const {dir,app,blank}=await setup(t);
  const [{url}]=raw(dir,'dev','-d',blank);
  const result=raw(dir,'dev','-d',app,blank);
  assert.deepEqual(result.map(row=>row.root),[app,blank]);
  assert.equal(result[1].url,url);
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
  const child=spawn(bin,['preview','--json','--dist','dist'],{cwd:app});
  t.after(()=>child.kill());
  const {url}=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(5000)}))[0]);
  assert(url);
  assert.equal(await (await fetch(url)).text(),'<h1>Built page</h1>');
  const asset=await fetch(url+'app.js');
  assert.match(asset.headers.get('content-type'),/javascript/);
  const tag=asset.headers.get('etag');
  assert(tag);
  const headers={'if-none-match':tag};
  assert.equal((await fetch(url+'app.js',{headers})).status,304);
  await writeFile(join(out,'app.js'),'console.log(22)');
  assert.equal(await (await fetch(url+'app.js',{headers})).text(),'console.log(22)');
  const video=Buffer.alloc(300000,0x78);
  video.write('end!',video.length-4);
  await writeFile(join(out,'video.mp4'),video);
  const getVideo=(range,extra={})=>fetch(url+'video.mp4',{headers:{range,...extra}});
  const part=await getVideo('bytes=100-109');
  assert.equal(part.status,206);
  assert.equal(part.headers.get('content-type'),'video/mp4');
  assert.equal(part.headers.get('content-range'),'bytes 100-109/300000');
  assert.equal(part.headers.get('content-length'),'10');
  assert.equal(part.headers.get('accept-ranges'),'bytes');
  assert.equal(await part.text(),'xxxxxxxxxx');
  assert.equal(await (await getVideo('bytes=-4')).text(),'end!');
  assert.equal(await (await getVideo('bytes=299996-')).text(),'end!');
  assert.equal(await (await getVideo('bytes=299996-400000')).text(),'end!');
  const invalid=await getVideo('bytes=300000-');
  assert.equal(invalid.status,416);
  assert.equal(invalid.headers.get('content-range'),'bytes */300000');
  const etag=part.headers.get('etag');
  assert.equal((await getVideo('bytes=100-109',{'if-none-match':etag})).status,304);
  const full=await getVideo('bytes=100-109',{'if-range':etag});
  assert.equal(full.status,200);
  assert.deepEqual(Buffer.from(await full.arrayBuffer()),video);
  const head=await fetch(url+'video.mp4',{method:'HEAD'});
  assert.equal(head.headers.get('content-length'),String(video.length));
  assert.equal(await head.text(),'');
  assert.equal((await fetch(url+'leak.txt')).status,404);
  assert.equal((await fetch(url+'missing.js')).status,404);
  assert.equal((await fetch(url+'dashboard',{headers:{accept:'text/html'}})).status,200);
  await assert.rejects(stat(join(app,'.livepage')));
});

test('direct edits, short errors, JSON and lint filters share one saved revision',async t=>{
  const {blank}=await setup(t);
  await mkdir(join(blank,'node_modules','.bin'),{recursive:true});
  await writeFile(join(blank,'node_modules','.bin','tsc'),"#!/bin/sh\necho 'main.ts(1,7): error TS2322: wrong type'\nexit 1\n",{mode:0o755});
  await writeFile(join(blank,'tsconfig.json'),JSON.stringify({compilerOptions:{skipLibCheck:true},files:['main.ts']}));
  run(blank,'dev','-d');
  const src='const bad: number="wrong"; export default (root: HTMLElement) => {root.textContent=String(bad)}';
  assert.equal((await writeSource(blank,'main.ts',src)).savedRevision,1);
  assert.equal(await readFile(join(blank,'main.ts'),'utf8'),src);
  assert.match(fail(blank,'lint','main.ts'),/main.ts:1:\d+ error typescript:TS2322/);
  assert.match(fail(blank,'lint','main.ts'),/1 error$/m);
  assert.match(run(blank,'lint','--ignore','TS2322'),/0 errors, 1 filtered/);
  assert.equal(raw(blank,'lint','--ignore','typescript:TS2322').ok,true);
});

test('a selector screenshot can crop a standalone HTML page',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<!doctype html><h1>Heading</h1>');
  run(app,'dev','-d');
  run(app,'preview','h1','--screenshot','heading.png');
  const png=await readFile(join(app,'heading.png'));
  assert.equal(png.subarray(1,4).toString(),'PNG');
  assert(png.readUInt32BE(20)<100);
});

test('custom output directories never enter the preview, even after a restart',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<h1>Hi</h1>');
  await writeFile(join(app,'logo.png'),'image');
  run(app,'dev','-d');
  run(app,'build','--outDir','release');
  await new Promise(done=>setTimeout(done,150));
  assert.equal(raw(app,'preview').revision,0);
  run(app,'stop');
  for(let n=0;n<100&&await stat(join(app,'.livepage/session.json')).catch(()=>null);n++)await new Promise(done=>setTimeout(done,20));
  run(app,'dev','-d');
  assert.equal(raw(app,'preview').revision,0);
  assert.match(run(app,'build','--outDir','release'),/0 changed/);
  await assert.rejects(stat(join(app,'release/release/index.html')));
});

test('a bare Vue folder compiles the first SFC without spawning Node',async t=>{
  const {blank}=await setup(t);
  const env={...process.env,PATH:''};
  execFileSync(bin,['dev','-d'],{cwd:blank,env,stdio:'pipe'});
  const src=(await readFile('examples/vue/App.vue','utf8')).replace('Vue preview','Vue &amp; &copy; 你好');
  const first=await writeSource(blank,'App.vue',src);
  assert.equal(first.savedRevision,1);
  assert.equal(first.entry,'App.vue');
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
  const bad=await writeSource(blank,'App.vue',src.replace('</h1>','</oops>'));
  assert.match(bad.error,/tag|App.vue/i);
  assert.equal(bad.savedRevision,1);
});

test('blank dev starts without a journal sync and checkpoints the first disk edit',async t=>{
  const {blank}=await setup(t);
  run(blank,'dev','-d');
  const {readdir}=await import('node:fs/promises');
  const journal=join(blank,'.livepage');
  for(const file of await readdir(journal)){
    if(file.endsWith('.sqlite')) assert.equal((await stat(join(journal,file))).size,0);
  }
  const html=await (await fetch(raw(blank,'preview').url)).text();
  assert.doesNotMatch(html,/src="\.\/(?:vendor|app)\.js"/);
  await writeFile(join(blank,'App.tsx'),'export default () => <h1>Saved</h1>');
  for(let n=0;n<100&&raw(blank,'preview').savedRevision===0;n++)await new Promise(done=>setTimeout(done,20));
  assert.equal(raw(blank,'preview').savedRevision,1);
  run(blank,'stop');
  for(let n=0;n<100&&await stat(join(journal,'session.json')).catch(()=>null);n++)await new Promise(done=>setTimeout(done,20));
  run(blank,'dev','-d');
  assert.equal(raw(blank,'preview').savedRevision,1);
});

test('web build uses fixed settings and does not evaluate project Vite config',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<h1>Disk</h1>');
  await writeFile(join(app,'vite.config.js'),'throw Error("unexpected config")');
  await mkdir(join(app,'node_modules/vite'),{recursive:true});
  await writeFile(join(app,'node_modules/vite/index.js'),`
    exports.build=async cfg=>{
      if(cfg.configFile!==false||cfg.build.target!=='es2022'||!cfg.resolve.alias['@'].endsWith('/src'))throw Error('unexpected web config');
      return {output:[{type:'asset',fileName:'index.html',source:require('node:fs').readFileSync(require('node:path').join(cfg.root,'index.html'),'utf8')}]};
    };`);
  run(app,'build','--web');
  assert.match(await readFile(join(app,'dist/index.html'),'utf8'),/Disk/);
  assert.match(fail(app,'build','--web','--vite'),/choose/);
  run(app,'dev','-d');
  await writeSource(app,'index.html',(await readFile(join(app,'index.html'),'utf8')).replace('Disk','Updated'));
  run(app,'build','--web');
  assert.match(await readFile(join(app,'dist/index.html'),'utf8'),/Updated/);
});

test('platform builds use installed tools or explicit project scripts and require output',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'package.json'),JSON.stringify({scripts:{
    'build:web':'node build.cjs','build:game':'node build.cjs','build:cocos':'node build.cjs','build:native':'node build.cjs','build:ios':'node -e "process.exit(0)"'
  }}));
  await writeFile(join(app,'build.cjs'),`
    const fs=require('node:fs'),p=process.env.LIVEPAGE_OUT_DIR;
    fs.mkdirSync(p,{recursive:true});
    fs.writeFileSync(p+'/bundle',process.argv.slice(2).join(' ')||process.env.LIVEPAGE_TARGET);
  `);
  await mkdir(join(app,'node_modules/.bin'),{recursive:true});
  for(const cmd of ['expo','taro'])await writeFile(join(app,'node_modules/.bin',cmd),'#!/bin/sh\nnode build.cjs "$@"\n',{mode:0o755});
  for(const [target,prefix] of [['web','web'],['game','game'],['cocos','cocos'],['native','native'],['expo-android','export --platform android'],['taro-h5','build --type h5']]){
    const out=target==='taro-h5'?'dist':target;
    const info=raw(app,'build','--target',target,'--outDir',out);
    assert.equal(info.target,target);
    const command=await readFile(join(app,out,'bundle'),'utf8');
    assert(command.startsWith(prefix));
    if(target==='expo-android')assert.match(command,/--max-workers [1-9]\d* /);
  }
  assert.match(fail(app,'build','--target','ios','--outDir','ios'),/no artifacts/);
  assert.match(fail(app,'build','--target','other'),/unknown build target/);
});

test('Taro H5 preserves tab icon URLs using emitted images only',async t=>{
  const {app}=await setup(t);
  await mkdir(join(app,'node_modules/.bin'),{recursive:true});
  await writeFile(join(app,'package.json'),'{}');
  await writeFile(join(app,'node_modules/.bin/taro'),`#!/bin/sh
    set -e
    mkdir -p dist/js dist/static/images dist/assets/tabs
    echo '<main>Tabs</main>' >dist/index.html
    echo 'const tab = [{iconPath:"./assets/tabs/home.png",selectedIconPath:"/assets/tabs/active.png"},
      {"iconPath":"assets/tabs/kept.png"}, {iconPath:"assets/../../escape.png"},
      {iconPath:"assets/tabs/missing.png"}]' >dist/js/app.abc.js
    for n in home active kept escape extra; do echo "$n" >"dist/static/images/$n.png"; done
    echo custom >dist/assets/tabs/kept.png
  `,{mode:0o755});
  const result=raw(app,'build','--target','taro-h5');
  assert.equal((await readFile(join(app,'dist/assets/tabs/home.png'),'utf8')).trim(),'home');
  assert.equal((await readFile(join(app,'dist/assets/tabs/active.png'),'utf8')).trim(),'active');
  assert.equal((await readFile(join(app,'dist/assets/tabs/kept.png'),'utf8')).trim(),'custom');
  for(const path of ['escape.png','dist/escape.png','dist/assets/tabs/missing.png','dist/assets/tabs/extra.png'])
    await assert.rejects(stat(join(app,path)),{code:'ENOENT'});
  assert.equal(result.files,10);
  raw(app,'build','--dist','dist','--zip','tabs.zip');
  assert.equal(execFileSync('unzip',['-p',join(app,'tabs.zip'),'assets/tabs/home.png'],{encoding:'utf8'}).trim(),'home');
});

test('starting a direct Vue write does not compile the empty create event',async t=>{
  const {blank}=await setup(t);
  run(blank,'dev','-d');
  const file=join(blank,'App.vue');
  await writeFile(file,'');
  await new Promise(done=>setTimeout(done,200));
  const state=raw(blank,'preview');
  assert.equal(state.revision,0);
  assert.equal(state.error,null);
  await writeFile(file,'<template><h1>Ready</h1></template>');
  for(let n=0;n<100&&raw(blank,'preview').savedRevision===0;n++)await new Promise(done=>setTimeout(done,20));
  assert.equal(raw(blank,'preview').savedRevision,1);
});

test('lint reports missing rules without a Node process',async t=>{
  const {app}=await setup(t);
  const r=spawnSync(bin,['lint','--json'],{cwd:app,encoding:'utf8',env:{...process.env,PATH:''}});
  assert.equal(r.status,1);
  const result=JSON.parse(r.stdout);
  assert.deepEqual(result.run,[]);
  assert.match(result.failures[0].message,/rule files/);
});

test('owner CLI pairs one Chrome tab for live inspection and revokes the link',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<h1>Start</h1>');
  run(app,'dev','-d');
  const {url,viewer}=raw(app,'preview','--connect');
  assert.match(url,/\/connect#p/);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(url);
  const title=page.frameLocator('iframe').locator('h1');
  await title.evaluate(h=>h.textContent='This tab only',{},{timeout:5000});
  const status=run(app,'preview');
  assert(status.includes('livepage preview --viewer '+viewer));
  assert.doesNotMatch(status,/--connect/);
  assert.match(run(app,'preview','h1','--viewer',viewer),/This tab only/);
  const miss=fail(app,'preview','h2','--viewer',viewer);
  assert(miss.includes('livepage preview --viewer '+viewer),miss);
  assert.doesNotMatch(miss,/--sandbox/);
  assert.equal(raw(app,'preview','h1','--sandbox').text,'Start');
  assert.match(fail(app,'preview','--sandbox','--viewer',viewer),/choose sandbox or viewer/);
  assert.equal(raw(app,'preview','--disconnect',viewer).revoked,true);
  await page.getByText('Disconnected').waitFor({timeout:5000});
  assert.match(fail(app,'preview','h1','--viewer',viewer),/viewer/);
});

test('the first named HTM file starts a blank folder and supports sandbox form steps',async t=>{
  const {blank}=await setup(t);
  run(blank,'dev','-d');
  await mkdir(join(blank,'guide'));
  const status=await writeSource(blank,'guide/index.htm','<input><button onclick="document.querySelector(\'h1\').textContent=document.querySelector(\'input\').value">Apply</button><h1>Welcome</h1>');
  assert.equal(status.engine,'html');
  assert.equal(status.entry,'guide/index.htm');
  const page=await fetch(new URL('guide/',status.url));
  assert.match(page.headers.get('content-type'),/text\/html/);
  assert.match(await page.text(),/Welcome/);
  const steps=JSON.stringify([{fill:'input',value:'Done'},{click:'button'}]);
  const result=raw(blank,'preview','h1','--steps',steps,'--expect','Done');
  assert.equal(result.text,'Done');
  assert.equal(result.completed,2);
  run(blank,'build');
  assert.match(await readFile(join(blank,'dist/guide/index.htm'),'utf8'),/Welcome/);
});

test('a task directory created after React starts is watched and rebuilt from disk',async t=>{
  const {app}=await setup(t);
  await mkdir(join(app,'src'));
  await writeFile(join(app,'src/main.tsx'),'export default function App(){return <h1>Root</h1>}');
  run(app,'dev','-d');
  await mkdir(join(app,'tasks'));
  const first=await writeSource(app,'tasks/promo.html','<h1>Offer</h1>');
  assert.deepEqual(first.pages,['/promo.html']);
  const next=await writeSource(app,'tasks/promo.html','<h1>Changed</h1>');
  assert.match(await (await fetch(new URL('promo.html',next.url))).text(),/Changed/);
  run(app,'stop');
  run(app,'build');
  assert.equal(await readFile(join(app,'dist/promo.html'),'utf8'),'<h1>Changed</h1>');
});

test('a stale session file cannot redirect a disk build after the dev process exits',{skip:process.platform==='win32'},async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<h1>on disk</h1>');
  await mkdir(join(app,'.livepage'));
  await writeFile(join(app,'.livepage/session.json'),JSON.stringify({url:'http://127.0.0.1:1/',token:'stale'}));
  assert.equal(raw(app,'build').source,'disk');
  assert.match(await readFile(join(app,'dist/index.html'),'utf8'),/on disk/);
});

test('pinned SDK output reuses binary files until an input changes',async t=>{
  const {app}=await setup(t);
  const build=()=>JSON.parse(execFileSync(bin,['build','--target','expo-web','--json'],{
    cwd:app,env:{...process.env,LIVEPAGE_SDK_REVISION:'sdk-1'},encoding:'utf8'
  }));
  await writeFile(join(app,'package.json'),JSON.stringify({scripts:{'build:expo-web':'node export.cjs'}}));
  await writeFile(join(app,'export.cjs'),"const fs=require('node:fs');fs.mkdirSync('dist');fs.copyFileSync('input','dist/out')");
  await writeFile(join(app,'input'),Buffer.from([0,255]));
  assert.equal(build().source,'sdk');
  await rm(join(app,'dist'),{recursive:true});
  assert.equal(build().source,'sdk-cache');
  assert.deepEqual(await readFile(join(app,'dist/out')),Buffer.from([0,255]));
  await rm(join(app,'dist'),{recursive:true});
  await writeFile(join(app,'input'),Buffer.from([0,254]));
  assert.equal(build().source,'sdk');
});

test('Taro H5 SDK cache tracks process and file settings',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'package.json'),JSON.stringify({scripts:{'build:taro-h5':'node export.cjs'}}));
  await writeFile(join(app,'export.cjs'),"const fs=require('node:fs');fs.mkdirSync('dist');fs.writeFileSync('dist/index.html',process.env.TARO_APP_TITLE)");
  const build=async title=>{
    await rm(join(app,'dist'),{force:true,recursive:true});
    return JSON.parse(execFileSync(bin,['build','--target','taro-h5','--json'],{
      cwd:app,env:{...process.env,LIVEPAGE_SDK_REVISION:'sdk-1',TARO_APP_TITLE:title}
    })).source;
  };
  assert.equal(await build('first'),'sdk');
  assert.equal(await build('first'),'sdk-cache');
  assert.equal(await build('second'),'sdk');
  assert.equal(await readFile(join(app,'dist/index.html'),'utf8'),'second');
  await writeFile(join(app,'.env.production'),'TARO_APP_COLOR=green');
  assert.equal(await build('second'),'sdk');
});

test('project build packages the emitted site after a successful script',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'package.json'),JSON.stringify({scripts:{build:'node build.cjs'}}));
  await writeFile(join(app,'build.cjs'),`const fs=require('fs');fs.mkdirSync('dist');fs.writeFileSync('dist/index.html','compiled')`);
  const result=raw(app,'build','--project','--zip','project.zip');
  assert.equal(result.changed,1);
  assert.equal(execFileSync('unzip',['-p',join(app,'project.zip'),'index.html']).toString(),'compiled');
});

test('package existing output without a build, keep binary assets and reject external links',async t=>{
  const {app,dir}=await setup(t);
  const dist=join(app,'public-build'),zip=join(dir,'release.zip');
  await mkdir(join(dist,'assets'),{recursive:true});
  await writeFile(join(dist,'index.html'),'<h1>Deployed</h1>');
  const bytes=Buffer.from([0,255,1,127,32]);
  await writeFile(join(dist,'assets','image.bin'),bytes);
  await symlink('image.bin',join(dist,'assets','alias'));
  const result=raw(app,'build','--dist',dist,'--zip',zip);
  assert.equal(result.changed,3);
  assert.equal(execFileSync('unzip',['-p',zip,'assets/alias']).toString(),'image.bin');
  assert.deepEqual(execFileSync('unzip',['-p',zip,'assets/image.bin']),bytes);
  assert.match(fail(app,'build','--dist',dist,'--zip',join(dist,'self.zip')),/outside/);
  await symlink(join(app,'package.json'),join(dist,'link'));
  assert.match(fail(app,'build','--dist',dist,'--zip',zip),/link/);
  assert.deepEqual(execFileSync('unzip',['-p',zip,'assets/image.bin']),bytes);
});

test('text guides the agent from a preview to an inspectable page and a deployment',async t=>{
  const {dir,app,blank}=await setup(t);
  await writeFile(join(app,'index.html'),'<button onclick="this.textContent=\'Saved\'">Save</button>');
  const started=run(dir,'dev','-d','app','blank');
  const status=raw(app,'preview');
  assert(started.includes(status.url));
  assert(started.includes('livepage -C '+app+' preview'));
  assert(started.includes('livepage stop '+app));
  assert.match(started,/index\.html.*App\.tsx/);
  const summary=run(dir,'-C','app','preview');
  assert(summary.startsWith(status.url));
  for(const cmd of ['--sandbox','--screenshot','--connect'])
    assert(summary.includes('livepage -C app preview '+cmd),summary);
  assert.doesNotMatch(run(blank,'preview'),/--sandbox|--screenshot/);
  const inspection=run(app,'preview','--sandbox');
  assert(inspection.includes(status.url));
  assert.match(inspection,/--steps/);
  const id=inspection.match(/(@[a-f0-9]+-\d+) Save/)[1];
  const steps=inspection.match(/--steps '([^']+)'/)[1];
  assert.deepEqual(JSON.parse(steps),[{click:id}]);
  const result=run(app,'preview','--steps',steps);
  assert.match(result,/Saved/);
  assert.doesNotMatch(result,/--steps/);
  const invite=run(app,'preview','--connect');
  assert.match(invite,/livepage preview --viewer /);
  const out="Sam's web";
  const built=run(dir,'build','app','--outDir',out);
  assert.equal(built.split('\n')[0],join(app,out,'index.html'));
  assert(built.includes("livepage preview --dist '"+app+"/Sam'\\''s web'"),built);
  assert.match(built,/livepage build --dist .* --zip /);
  assert.equal(raw(dir,'build','app','--outDir',out).output,out);
  const zip=run(dir,'build','app','--zip','site.zip');
  assert(zip.includes(join(app,'site.zip')),zip);
  assert.doesNotMatch(zip,/--dist/);
});

test('subcommand help does not need a session',async t=>{
  const {app}=await setup(t);
  for(const cmd of ['preview','lint','build','dev','cache','serve','stop','mcp'])
    assert.match(run(app,cmd,'--help'),new RegExp(cmd));
  assert.match(run(app,'preview','-h'),/--mobile/);
  assert.doesNotMatch(run(app,'-C',app,'preview','--help'),/--template/);
});

test('inspect by role after a write, keep action receipts and screenshot fields',async t=>{
  const {app}=await setup(t);
  const path=join(app,'index.html');
  const html=label=>`<button aria-label="Add" onclick="document.querySelector('h1').textContent='Saved'">+</button><h1>${label}</h1>`;
  await writeFile(path,html('Before'));
  raw(app,'dev','-d');
  await writeFile(path,html('After'));
  const state=raw(app,'preview','--after','index.html','--mobile','--role','heading','--expect','After','--screenshot','mobile.png');
  assert.equal(state.text,'After');
  assert.equal(state.environment.width,390);
  assert.equal(state.savedRevision,state.revision);
  assert.equal(state.output,'mobile.png');
  assert.ok(state.bytes>0&&!state.png);
  const action=raw(app,'preview','--viewport','480x720','--steps',JSON.stringify([{click:'role:button=Add'}]),'--expect','Saved');
  assert.equal(action.completed,1);
  assert.equal(action.started,true);
  assert.equal(action.environment.width,480);
  assert.match(fail(app,'preview','--viewport','99999x0'),/viewport/);
  assert.match(fail(app,'preview','--after','../file'),/project|path/);
});

test('template creates private source with shared packages and rejects a used destination',async t=>{
  const {app,blank,dir}=await setup(t);
  await mkdir(join(app,'node_modules','a'),{recursive:true});
  await writeFile(join(app,'index.html'),'<h1>Source</h1>');
  await writeFile(join(app,'.env'),'PRIVATE=1\nTARO_APP_TITLE=mobile');
  await rm(blank,{recursive:true});
  raw(dir,'dev','--template',app,blank,'-d');
  await assert.rejects(stat(join(blank,'.env')));
  assert.equal((await stat(join(blank,'node_modules/a'))).ino,(await stat(join(app,'node_modules/a'))).ino);
  await writeFile(join(blank,'index.html'),'changed');
  assert.equal(await readFile(join(app,'index.html'),'utf8'),'<h1>Source</h1>');
  assert.match(fail(dir,'dev','--template',app,blank,'-d'),/exist|unused/);
});

test('Taro templates keep only public settings from the project root',async t=>{
  const {app,blank,dir}=await setup(t);
  await writeFile(join(app,'package.json'),JSON.stringify({dependencies:{'@tarojs/taro':'4'}}));
  await writeFile(join(app,'index.html'),'<h1>Source</h1>');
  await mkdir(join(app,'src'));
  await writeFile(join(app,'src/.env'),'TARO_APP_TITLE=nested');
  await writeFile(join(app,'.env.production'),'PRIVATE="a\nTARO_APP_FAKE=value\n"\nexport TARO_APP_TITLE="test #1" # private\nVITE_MODE=web\n');
  await rm(blank,{recursive:true});
  raw(dir,'dev','--template',app,blank,'-d');
  assert.equal(await readFile(join(blank,'.env.production'),'utf8'),'TARO_APP_TITLE="test #1"\nVITE_MODE=web\n');
  await assert.rejects(stat(join(blank,'src/.env')),{code:'ENOENT'});
});

test('a failed template checkout removes only the partial project',async t=>{
  const {app,blank,dir}=await setup(t);
  await writeFile(join(app,'index.html'),'Starter');
  await symlink('index.html',join(app,'copy.html'));
  await rm(blank,{recursive:true});
  assert.match(fail(dir,'dev','--template',app,blank,'-d'),/unsupported template entry/);
  await assert.rejects(stat(blank),{code:'ENOENT'});
  assert.equal(await readFile(join(app,'index.html'),'utf8'),'Starter');
});

test('lint --changed narrows a clean run and resets after rule changes',async t=>{
  const {app}=await setup(t);
  const bin=join(app,'node_modules/miaoda-react-devkit/node_modules/.bin');
  await mkdir(bin,{recursive:true});
  await writeFile(join(app,'index.html'),'<h1>Ready</h1>');
  await mkdir(join(app,'src'));
  await writeFile(join(app,'src/a.js'),'one');
  await writeFile(join(app,'src/b.js'),'two');
  await writeFile(join(app,'biome.json'),'{}');
  await writeFile(join(bin,'biome'),`#!/bin/sh
echo "$@" > flags
echo '{"diagnostics":[]}'
`,{mode:0o755});
  raw(app,'dev','-d');
  const args=()=>readFile(join(app,'flags'),'utf8');
  raw(app,'lint','--changed');
  assert.match(await args(),/ src\s*$/);
  await writeFile(join(app,'src/a.js'),'new');
  raw(app,'lint','--changed');
  assert.match(await args(),/ src\/a.js\s*$/);
  await writeFile(join(app,'biome.json'),'{"linter":{}}');
  raw(app,'lint','--changed');
  assert.match(await args(),/ src\s*$/);
});

test('lint --changed rechecks once if a save completes during the check',async t=>{
  const {app}=await setup(t);
  const bin=join(app,'node_modules/.bin');
  await mkdir(bin,{recursive:true});
  await mkdir(join(app,'src'));
  await writeFile(join(app,'src/a.js'),'one');
  await writeFile(join(app,'index.html'),'<h1>Ready</h1>');
  await writeFile(join(app,'biome.json'),'{}');
  await writeFile(join(bin,'biome'),`#!/bin/sh
if test ! -f changed;then
  touch changed
  echo two >src/a.js
  sleep 0.5
fi
echo '{"diagnostics":[]}'
`,{mode:0o755});
  raw(app,'dev','-d');
  const result=raw(app,'lint','--changed');
  assert.equal(result.revision,1);
  assert.equal(result.savedRevision,1);
});

test('preview --after retries a stale read with the same file hash and remaining wait',async t=>{
  const {app}=await setup(t);
  const {createServer}=await import('node:http');
  const {promisify}=await import('node:util');
  const {execFile}=await import('node:child_process');
  const file=join(app,'index.html');
  await writeFile(file,'<h1>Ready</h1>');
  const requests=[];
  const server=createServer(async(req,res)=>{
    let data='';
    for await(const chunk of req)data+=chunk;
    requests.push(JSON.parse(data));
    if(requests.length===2){
      res.end(JSON.stringify({text:'Ready',revision:3,savedRevision:3}));
      return;
    }
    await writeFile(file,'<h1>Newer</h1>');
    await new Promise(resolve=>setTimeout(resolve,15));
    res.writeHead(409).end(JSON.stringify({code:'stale_revision',error:'stale',started:false,completed:0}));
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  t.after(()=>server.close());
  const env={...process.env,LIVEPAGE_URL:'http://127.0.0.1:'+server.address().port+'/',LIVEPAGE_TOKEN:'test'};
  const read=(...flags)=>promisify(execFile)(bin,['preview','--after','index.html','--sandbox','--json',...flags],{cwd:app,env,timeout:5000});
  const {stdout}=await read('h1','--expect','Ready','--wait','4000');
  assert.equal(JSON.parse(stdout).revision,3);
  assert.deepEqual(requests[1].after,requests[0].after);
  assert.ok(requests[1].waitMs>0 && requests[1].waitMs<4000);
  await assert.rejects(read('--steps','[{"click":"button"}]'));
  await assert.rejects(read('--reload'));
  await assert.rejects(read('--wait','0'));
  assert.equal(requests.length,5);
});

test('a covered control is rejected before click and a mid-click edit reports completion once',async t=>{
  const {app}=await setup(t);
  const {createServer}=await import('node:http');
  const {promisify}=await import('node:util');
  const {execFile}=await import('node:child_process');
  const path=join(app,'index.html');
  let clicks=0;
  const server=createServer(async(_,response)=>{
    clicks++;
    await writeFile(path,'<h1>Changed</h1>');
    response.writeHead(204).end();
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  t.after(()=>server.close());
  await writeFile(path,`<button id="covered">Hidden</button>
    <button id="add" onclick="fetch('http://127.0.0.1:${server.address().port}/',{mode:'no-cors'})">Add</button>
    <div style="position:fixed;top:0;left:0;width:55px;height:50px"></div>`);
  raw(app,'dev','-d');
  const step=id=>JSON.stringify([{click:'#'+id}]);
  const blocked=JSON.parse(fail(app,'preview','--steps',step('covered'),'--json'));
  assert.match(blocked.error,/covered/);
  assert.equal(blocked.started,false);
  assert.equal(blocked.completed,0);
  const action=promisify(execFile)(bin,['preview','--steps',step('add'),'--expect','Never','--wait','2000','--json'],{cwd:app});
  await assert.rejects(action,error=>{
    const receipt=JSON.parse(error.stdout);
    assert.equal(receipt.code,'stale_revision');
    assert.equal(receipt.started,true);
    assert.equal(receipt.completed,1);
    return true;
  });
  assert.equal(clicks,1);
});

test('the active sandbox retains edits across an agent pause and a reload',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),`<button onclick="localStorage.note='Saved';this.textContent='Edited'">Add</button>
    <h1></h1><script>document.querySelector('h1').textContent=localStorage.note||'New'</script>`);
  raw(app,'dev','-d');
  raw(app,'preview','--steps','[{"click":"button"}]','--expect','Edited');
  await new Promise(resolve=>setTimeout(resolve,4000));
  assert.equal(raw(app,'preview','--sandbox','button').text,'Edited');
  const refreshed=raw(app,'preview','--reload','--expect','Saved');
  assert.match(refreshed.text,/Add/);
  assert.doesNotMatch(refreshed.text,/Edited/);
});

test('a local stop releases the session before immediate restart',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<h1>Restart</h1>');
  for(let i=0;i<4;i++){
    const [session]=raw(app,'dev','-d');
    assert.ok(session.pid);
    assert.equal(raw(app,'stop').stopped,true);
    await assert.rejects(stat(join(app,'.livepage/session.json')),{code:'ENOENT'});
  }
});

test('Rust warms the local journal on first view and recovers the confirmed edit',async t=>{
  const {app}=await setup(t);
  const file='App.tsx';
  await writeFile(join(app,file),'export default ()=> <h1>Before</h1>');
  const [session]=raw(app,'dev','--entry',file,'-d');
  const {readdir}=await import('node:fs/promises');
  const hasWal=async()=> (await readdir(join(app,'.livepage'))).some(name=>name.endsWith('.sqlite-wal'));
  assert.equal(await hasWal(),false);
  const page=await fetch(session.url);
  assert.equal(page.status,200);
  await page.text();
  for(let i=0;i<100&&!await hasWal();i++)await new Promise(done=>setTimeout(done,20));
  assert.equal(await hasWal(),true);
  const next='export default ()=> <h1>After</h1>';
  await writeFile(join(app,file),next);
  const saved=raw(app,'preview','--after',file,'--wait','5000');
  assert.equal(saved.revision,1);
  assert.equal(saved.savedRevision,saved.revision);
  assert.equal(saved.pid,session.pid);
  process.kill(session.pid,'SIGKILL');
  for(let i=0;i<100;i++){
    try{process.kill(session.pid,0)}catch{break}
    await new Promise(done=>setTimeout(done,20));
  }
  raw(app,'dev','--entry',file,'-d');
  assert.equal(raw(app,'preview').savedRevision,saved.savedRevision);
  assert.equal(await readFile(join(app,file),'utf8'),next);
});

test('cached restart reuses source bytes and validates changes made while stopped',async t=>{
  const {app}=await setup(t);
  const entry='src/main.ts',path=join(app,entry);
  await mkdir(dirname(path));
  await writeFile(path,'export default (root:HTMLElement)=>root.textContent="alpha"');
  await writeFile(join(app,'package.json'),'{}');
  await writeFile(join(app,'package-lock.json'),'{}');
  const restart=async()=>{
    const child=spawn(bin,['dev','--entry',entry,'--json'],{cwd:app,
      env:{...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_PROFILE:'1'}});
    let log='';
    child.stderr.on('data',chunk=>log+=chunk);
    const exit=once(child,'exit');
    try{
      const [s]=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(30000)}))[0]);
      assert.equal(s.error,null);
      const script=await (await fetch(new URL('/app.js',s.url))).text();
      raw(app,'stop');
      await exit;
      return {script,log};
    }finally{if(child.exitCode===null)child.kill()}
  };
  await restart();
  const cache=join(app,'.livepage/cache/.sources');
  const initial=await stat(cache,{bigint:true});
  const same=await restart();
  assert.match(same.log,/checkout read=0 reused=3/);
  const current=await stat(cache,{bigint:true});
  assert.equal(current.ino,initial.ino);
  assert.equal(current.mtimeNs,initial.mtimeNs);
  await writeFile(path,'export default (root:HTMLElement)=>root.textContent="bravo"');
  const edited=await restart();
  assert.match(edited.log,/checkout read=1 reused=2/);
  assert.match(edited.script,/bravo/);
  await writeFile(join(app,'src/added.ts'),'export const value=1');
  await rm(join(app,'package-lock.json'));
  assert.match((await restart()).log,/checkout read=1 reused=2/);
});

test('repeated dev reuses an explicit entry and rejects switching entries',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'App.tsx'),'export default ()=> <h1>Active</h1>');
  const start=()=>raw(app,'dev','--entry','App.tsx','-d')[0];
  const first=start(),second=start();
  assert.equal(second.pid,first.pid);
  assert.equal(second.url,first.url);
  if(process.platform!=='win32'){
    // The lease can precede publication of the session file.
    const file=join(app,'.livepage/session.json');
    await rename(file,file+'.pending');
    const child=spawn(bin,['dev','--entry','App.tsx','--json'],{cwd:app});
    const exit=once(child,'exit');
    let output='';
    child.stdout.on('data',data=>output+=data);
    await new Promise(done=>setTimeout(done,100));
    await rename(file+'.pending',file);
    assert.equal((await exit)[0],0,output);
    assert.equal(JSON.parse(output)[0].pid,first.pid);
  }
  assert.match(fail(app,'dev','--entry','Other.tsx','-d'),/switching entries/);
});

test('native build keeps import.meta.env.BASE_URL local to each export',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'App.tsx'),'export default () => <h1>{import.meta.env.BASE_URL}</h1>');
  run(app,'dev','-d');
  assert.equal(raw(app,'preview').engine,'rust');
  for(const base of ['./','/nested/','./']){
    run(app,'build','--zip','release.zip','--base',base);
    const js=execFileSync('unzip',['-p',join(app,'release.zip'),'assets/app-*.js'],{encoding:'utf8'});
    assert.equal(js.includes('"BASE_URL":'+JSON.stringify(base)),true,base);
  }
});

test('the export check catches broken local images even when the page has visible text',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),'<main>My photo</main><img src="/missing.png">');
  const chrome=process.env.CHROME||(process.platform==='darwin'?'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome':'google-chrome');
  const probe=spawnSync(process.execPath,['bench/sandbox/export.mjs',bin,app,'My photo'],
    {encoding:'utf8',timeout:30000,env:{...process.env,CHROME:chrome}});
  assert.equal(probe.status,1,probe.stderr);
  const report=JSON.parse(probe.stdout);
  assert.equal(report.ok,false);
  assert(report.desktop&&report.mobile&&report.desktopPng&&report.mobilePng);
  assert.equal(report.localFailures,1);
  assert.equal(report.brokenImages,2);
  assert(!probe.stdout.includes('My photo'));
});

test('export checks require the app to respond to the supplied action',async t=>{
  const {app}=await setup(t);
  await writeFile(join(app,'index.html'),`<button onclick="this.textContent='Opened'">Open</button>`);
  const chrome=process.env.CHROME||(process.platform==='darwin'?'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome':'google-chrome');
  const proof=`
    import {inspectExport} from './bench/sandbox/export.mjs';
    const {result}=await inspectExport(process.argv[1],process.argv[2],'Open',async({cdp,evaluate})=>{
      for(const type of ['mousePressed','mouseReleased'])
        await cdp('Input.dispatchMouseEvent',{type,x:16,y:16,button:'left',clickCount:1});
      return await evaluate('document.querySelector("button").textContent')==='Opened';
    });
    console.log(JSON.stringify(result));
  `;
  const report=JSON.parse(execFileSync(process.execPath,['--input-type=module','-e',proof,bin,app],
    {encoding:'utf8',timeout:30000,env:{...process.env,CHROME:chrome}}));
  assert(report.ok&&report.action.passed);
  assert(report.firstMs>=report.chromeMs&&report.firstMs>=report.serverMs);
  assert(report.navigationMs<=report.firstMs);
});
