// Run on macOS after npm ci and cargo build --release. The sampler includes Chrome.
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {copyFileSync,mkdirSync,mkdtempSync,readFileSync,rmSync,symlinkSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {setTimeout as delay} from 'node:timers/promises';
import {chromium} from 'playwright-core';
import {request,rpc} from '../tests/http.mjs';

const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const count=Number(process.argv[2]??20);
assert(Number.isInteger(count)&&count>0);
const args=readFileSync('scripts/chrome.args','utf8').trim().split(/\s+/);
const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_WORKERS:'2'};
const browser=await chromium.launch({channel:'chrome',args});
const meter=spawn('python3',['-B','bench/compat/sample.py'],{stdio:['pipe','pipe','inherit']});
const lines=createInterface({input:meter.stdout});
async function measure(command){
  const value=once(lines,'line');
  meter.stdin.write(command+'\n');
  return JSON.parse((await value)[0]);
}

function fixture(root,vue){
  mkdirSync(join(root,'src'));
  mkdirSync(join(root,'public'));
  symlinkSync(resolve('node_modules'),join(root,'node_modules'),'dir');
  for(const name of ['package.json','package-lock.json'])copyFileSync(name,join(root,name));
  const put=(name,source)=>writeFileSync(join(root,name),source);
  const path=vue?'src/App.vue':'src/App.tsx';
  const entry=vue?'src/main.ts':'src/main.tsx';
  put('index.html','<div id="app"></div><script type="module" src="/'+entry+'"></script>');
  if(vue)put('vite.config.mjs',"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}");
  put(entry,vue?"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#app')":
    "import React from 'react';import {createRoot} from 'react-dom/client';import App from './App';createRoot(document.getElementById('app')).render(<App/>)");
  const logic='const version=1000';
  put(path,vue?'<script setup>'+logic+'</script><template><h1>Value {{ version * 3 }}</h1></template>':
    "import React from 'react';export default function App(){"+logic+";return <h1>Value {version * 3}</h1>}");
  // Extra checkout files and a large public asset make redundant copies visible.
  for(let i=0;i<500;i++)put('src/module'+i+'.ts','export const id='+i+'; // '+'a'.repeat(4096));
  const media=Buffer.alloc(3<<20);
  for(let i=0;i<media.length;i++)media[i]=(i*13+(i>>12))&255;
  put('public/media.mp4',media);
  return {path,media};
}

// A prepared preview can be visible before the CLI session is published.
async function credentials(root){
  const deadline=performance.now()+10000;
  for(;;){
    try{return JSON.parse(readFileSync(join(root,'.livepage/session.json'),'utf8'))}
    catch(error){
      if(error.code!=='ENOENT'||performance.now()>=deadline)throw error;
      await delay(10);
    }
  }
}

async function run(vue){
  const root=mkdtempSync(join(tmpdir(),'lp-vite-workflow-'));
  const cli=(...args)=>JSON.parse(execFileSync(bin,[...args,'--json'],{cwd:root,env,encoding:'utf8',stdio:'pipe',timeout:60000}));
  const result={framework:vue?'Vue':'React',samples:{}};
  async function time(name,fn){
    const start=performance.now();
    const value=await fn();
    (result.samples[name]??=[]).push(+(performance.now()-start).toFixed(2));
    return value;
  }
  let running=false,page,review;
  try{
    const {path,media}=fixture(root,vue);
    const cache=()=>cli('cache','--vite');
    assert.equal((await time('prepare',cache)).hit,false);
    for(let i=0;i<count;i++)assert.equal((await time('cacheHit',cache)).hit,true);
    const [session]=cli('dev','--vite','-d');
    running=true;
    assert(session.prepared);
    page=await browser.newPage();
    review=await browser.newPage();
    await page.goto(session.url);
    // Sample on animation frames, including across iframe replacements.
    const check=v=>page.waitForFunction(label=>{
      const title=document.querySelector('iframe[data-livepage]')?.contentDocument?.querySelector('h1');
      return title?.textContent===label&&title.checkVisibility({visibilityProperty:true})&&title.getBoundingClientRect().height>0;
    },'Value '+(v*3),{timeout:8000}).then(handle=>handle.dispose());
    await check(1000);
    const active=await credentials(root);
    const zip=async base=>{
      const r=await request(active,'build',{base,vite:true},{accept:'application/zip'});
      assert.equal(r.status,200);
      return Buffer.from(await r.arrayBuffer());
    };
    const file=join(root,'out.zip');
    let output;
    await measure('start');
    await measure(String(session.pid));
    for(let i=0;i<=count;i++){
      const version=1000+i;
      if(i)await time('edit',async()=>{
        const patch=time('save',()=>rpc(active,'PATCH source',{path,old:'version='+(version-1),new:'version='+version}));
        const [receipt]=await Promise.all([patch,time('visible',()=>check(version))]);
        assert.equal(receipt.revision,i);
        assert.equal(receipt.savedRevision,i);
      });
      const status=await rpc(active,'preview');
      assert.equal(status.engine,'vite');
      const build=await time(i?'rebuild':'firstBuild',()=>rpc(active,'build',{base:i,mode:'vite'}));
      const hit=await time('buildHit',()=>rpc(active,'build',{base:i,mode:'vite',since:build.id}));
      assert.deepEqual(hit.changed,[]);
      await review.goto(build.reviewUrl);
      await review.getByText('Value '+(version*3),{exact:true}).waitFor({timeout:8000});
      const first=await time('zip',()=>zip(i));
      assert((await time('zipHit',()=>zip(i))).equals(first));
      output=await time('cliZip',()=>cli('build','--vite','--zip',file));
      assert.equal(output.source,'memory');
      const repeat=await time('cliZipHit',()=>cli('build','--vite','--zip',file));
      result.rewrites=(result.rewrites??0)+repeat.changed;
      assert(readFileSync(file).equals(first));
    }
    Object.assign(result,await measure('end'));
    result.zipBytes=output.bytes;
    const data=execFileSync('unzip',['-p',file,'media.mp4'],{maxBuffer:4<<20});
    assert(data.equals(media));
    return result;
  }finally{
    await review?.close();
    await page?.close();
    if(running)cli('stop');
    rmSync(root,{recursive:true,force:true,maxRetries:5});
  }
}
try{
  const cdp=await browser.newBrowserCDPSession();
  const {processInfo}=await cdp.send('SystemInfo.getProcessInfo');
  await cdp.detach();
  await measure('browser '+processInfo.find(p=>p.type==='browser').id);
  for(const vue of [false,true])console.log(JSON.stringify(await run(vue)));
}finally{meter.stdin.end();await browser.close()}
