// Focused Rust restart profile with a direct Chrome pipe. Run from the repo root.
import {once} from 'node:events';
import {execFileSync,spawn} from 'node:child_process';
import {mkdir,mkdtemp,readFile,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {generate} from './generate.mjs';
import {backend} from './backend.mjs';

const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const deps=resolve('bench/compat');
const pkg=await readFile(join(deps,'package.json')),lock=await readFile(join(deps,'package-lock.json'));
const args=(await readFile('scripts/chrome.args','utf8')).trim().split(/\s+/);
const dir=await mkdtemp(join(tmpdir(),'lp-foreground-'));
const env={...process.env,LIVEPAGE_PROFILE:'1',LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_STORE:join(dir,'store'),LIVEPAGE_WORKERS:'2'};
const chrome=spawn(process.env.CHROME??'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',[
  '--headless=new','--disable-background-networking','--disable-extensions','--no-default-browser-check',
  '--no-first-run','--remote-debugging-pipe','--user-data-dir='+join(dir,'chrome'),...args
],{stdio:['ignore','ignore','ignore','pipe','pipe']});
const closed=once(chrome,'exit');
let seq=0,remaining='';
const pending=new Map();
chrome.stdio[4].setEncoding('utf8');
chrome.stdio[4].on('data',chunk=>{
  const messages=(remaining+chunk).split('\0');
  remaining=messages.pop();
  for(const msg of messages){
    const {id,result,error}=JSON.parse(msg);
    pending.get(id)?.(error,result);
    pending.delete(id);
  }
});
function cdp(method,params={},sessionId){
  return new Promise((resolve,reject)=>{
    const id=++seq;
    const timeout=setTimeout(()=>reject(Error('CDP timeout '+method)),30000);
    pending.set(id,(error,value)=>{
      clearTimeout(timeout);
      if(error)reject(Error(error.message));else resolve(value);
    });
    chrome.stdio[3].write(JSON.stringify({id,method,params,sessionId})+'\0');
  });
}

// Same visible readiness conditions as the three-engine comparison.
function ready(label){
  return new Promise(resolve=>{
    const start=performance.now();
    function step(){
      const d=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
      const el=d.querySelector('h1');
      if(el?.textContent===label&&el.checkVisibility({visibilityProperty:true})&&el.getBoundingClientRect().height>0&&
         d.querySelector('[data-version]')?.getAttribute('data-version')==='0'&&d.querySelector('button[data-run]:enabled'))resolve(true);
      else if(performance.now()-start>6000)resolve(false);
      else requestAnimationFrame(step);
    }
    step();
  });
}

async function page(app){
  const {browserContextId}=await cdp('Target.createBrowserContext');
  const {targetId}=await cdp('Target.createTarget',{url:'about:blank',browserContextId});
  const {sessionId}=await cdp('Target.attachToTarget',{targetId,flatten:true});
  const call=(method,params)=>cdp(method,params,sessionId);
  await call('Page.enable');
  if(app.context?.viewport)await call('Emulation.setDeviceMetricsOverride',{
    ...app.context.viewport,mobile:!!app.context.isMobile,deviceScaleFactor:1
  });
  if(app.context?.hasTouch)await call('Emulation.setTouchEmulationEnabled',{enabled:true});
  return {
    async see(url){
      await call('Page.navigate',{url});
      const expression='('+ready.toString()+')('+JSON.stringify(app.title)+')';
      // Navigation can replace the initial execution context.
      for(let i=0;i<3;i++){
        const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true}).catch(()=>null);
        if(r?.result?.value)return;
      }
      throw Error('Missing page for '+app.title);
    },
    close:()=>cdp('Target.disposeBrowserContext',{browserContextId})
  };
}

async function launch(cwd,app,tab){
  const start=performance.now();
  const proc=spawn(bin,['dev','--entry',app.entry,'--json'],{cwd,env});
  const done=once(proc,'exit');
  let err='';
  proc.stderr.on('data',chunk=>{err+=chunk});
  try{
    const line=await once(createInterface({input:proc.stdout}),'line',{signal:AbortSignal.timeout(60000)});
    const launch=performance.now()-start;
    const url=JSON.parse(line[0])[0].url;
    if(tab){
      await tab.see(url);
      const visible=performance.now()-start;
      const stages=Object.fromEntries([...err.matchAll(/^livepage ([\w-]+) ([\d.]+) ms/gm)].map(([,k,v])=>[k,Number(v)]));
      console.log(JSON.stringify({title:app.title,engine:'rust',visible:+visible.toFixed(2),launch:+launch.toFixed(2),...stages}));
    }else{
      await (await fetch(url)).text();
      await new Promise(resolve=>setTimeout(resolve,55));
    }
    await tab?.close();
    execFileSync(bin,['stop','--json'],{cwd,env,timeout:60000});
    await done;
  }finally{
    if(proc.exitCode===null)proc.kill();
  }
}

try{
  console.error((await cdp('Browser.getVersion')).product);
  for(let round=1;round<=5;round++){
    const {cases}=await import('./round'+round+'.mjs');
    for(const [index,spec] of cases.entries()){
      const api=await backend(spec.protocol);
      try{
        const app=generate(spec,api);
        const cwd=join(dir,round+'-'+index);
        for(const [name,source] of Object.entries({...app.files,'package.json':pkg,'package-lock.json':lock})){
          const file=join(cwd,name);
          await mkdir(dirname(file),{recursive:true});
          await writeFile(file,source);
        }
        await symlink(join(deps,'node_modules'),join(cwd,'node_modules'),'dir');
        await launch(cwd,app);
        await launch(cwd,app,await page(app));
      }finally{await api.close()}
    }
  }
}finally{
  await cdp('Browser.close').catch(()=>chrome.kill());
  await closed;
  await rm(dir,{recursive:true,force:true,maxRetries:4});
}
