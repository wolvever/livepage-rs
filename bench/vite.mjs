// Run on a disposable copy. The caller supplies the same installed app and
// change specification as the LivePage trial. Never modify a corpus checkout.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {existsSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createInterface} from 'node:readline';
import {fileURLToPath} from 'node:url';
import {setTimeout as delay} from 'node:timers/promises';
import {chromium} from 'playwright-core';
import {account,fixtures,visible as check} from './latency.mjs';
import {change} from './change.mjs';

const runner=fileURLToPath(new URL('./server.mjs',import.meta.url));
const now=()=>performance.now();
const elapsed=t=>+(now()-t).toFixed(1);

// Adding a file can trigger a full document reload while the old JS
// context is still waiting for a paint. Keep the original clock running.
async function visible(page,text,timeout){
  const end=now()+timeout;
  for(;;){
    try{return await check(page,text,end-now())}
    catch(e){
      if(now()>=end||!/context was destroyed|because of a navigation|Cannot find context/.test(e.message))throw e;
      await page.waitForLoadState('domcontentloaded',{timeout:Math.max(1,end-now())});
    }
  }
}

export async function stock(config,count=20){
  const {app,file,label,name}=config;
  const path=join(app,file),source=readFileSync(path,'utf8');
  const r={name,samples:[]};
  let chrome,client,page,child,log='',dirty=false;
  const added=new Set();
  function restore(){
    if(!dirty)return;
    writeFileSync(path,source);
    for(const file of added)rmSync(file,{force:true});
    added.clear();
    dirty=false;
  }
  try{
    chrome=await chromium.launchServer({channel:'chrome',proxy:{server:'http://127.0.0.1:1',bypass:'localhost,127.0.0.1,[::1]'}});
    client=await chromium.connect(chrome.wsEndpoint());
    r.chrome=client.version();
    const context=await client.newContext({serviceWorkers:'block'});
    const mode=existsSync(join(app,'node_modules/vite'))?'project':'HTML';
    const t=now();
    child=spawn(process.execPath,[runner,'vite',mode],{cwd:app,detached:true,stdio:['ignore','pipe','pipe']});
    child.stderr.on('data',buf=>{log=(log+buf).slice(-380)});
    const [line]=await Promise.race([once(createInterface({input:child.stdout}),'line',{signal:AbortSignal.timeout(60000)}),
      once(child,'exit').then(()=>{throw Error(log||'Vite exited')})]);
    const {url,version}=JSON.parse(line);
    r.version=version;r.readyMs=elapsed(t);
    const sample=()=>account(child.pid,chrome.process().pid);
    for(let i=0;i<=count;i++){
      // A trailing full reload can interrupt a navigation away from the
      // edited document. Keep the context and HTTP cache across these tabs.
      page=await context.newPage();
      page.on('pageerror',e=>r.pageError=e.message.slice(0,180));
      await fixtures(page,name);
      const row={};
      if(i===0)r.first=row;else r.samples.push(row);
      const begin=now();
      await page.goto(url+(file.endsWith('.html')&&file!=='index.html'?file:''),{waitUntil:'domcontentloaded',timeout:180000});
      await visible(page,label,i?15000:60000);
      row.start=elapsed(begin);
      if(!i)r.initial=sample();
      // Stock Vite opens HMR after the document can already paint.
      await delay(150);
      const {changes,next}=change({...config,source},i);
      const edit=now();
      dirty=true;
      for(const [key,value] of Object.entries(changes)){
        const target=join(app,key);
        if(key!==file){
          if(existsSync(target))throw Error('existing helper');
          added.add(target);
        }
        writeFileSync(target,value);
      }
      try{await visible(page,next,6000)}
      catch(error){
        if(!error.message.includes('Expected visible text'))throw error;
        // Count watcher misses and keep the wait and reload in the edit.
        r.reloads=(r.reloads??0)+1;
        await page.reload({waitUntil:'domcontentloaded',timeout:60000});
        await visible(page,next,20000);
      }
      row.edit=elapsed(edit);
      if(i===count)r.final=sample();
      await page.close();
      restore();
      // Let the watcher consume the undo before the next timed navigation.
      await delay(150);
    }
    r.status='ok';
  }catch(error){
    r.status='error';r.error=error.message.slice(0,180);r.log=log;
    r.text=await page?.evaluate(()=>document.body.innerText.slice(0,140)).catch(()=>null);
  }finally{
    restore();
    if(child?.exitCode===null){
      const done=once(child,'exit');
      try{process.kill(-child.pid,'SIGTERM')}catch{}
      await done;
    }
    await chrome?.kill().catch(()=>{});
    await client?.close().catch(()=>{});
  }
  if(r.status==='ok'&&count>=20)for(const field of ['start','edit']){
    const list=r.samples.map(row=>row[field]).sort((a,b)=>a-b);
    r[field]={p50:list[Math.ceil(count*.50)-1],p95:list[Math.ceil(count*.95)-1]};
  }
  return r;
}
