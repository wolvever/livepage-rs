// Use a disposable app copy. Arguments: mode URL server-pid root module heading [count]
import {chromium} from 'playwright-core';
import {execFileSync} from 'node:child_process';
import {writeFile, readFile} from 'node:fs/promises';
import {setTimeout as delay} from 'node:timers/promises';
import assert from 'node:assert/strict';
import {resolve} from 'node:path';

const [mode, url, pid, root, path, heading, count='40'] = process.argv.slice(2);
assert(['watch','agent','browser'].includes(mode));
const file = resolve(root,path);
const original = await readFile(file,'utf8');
assert.equal(original.split(heading).length,2);

function memory(...roots) {
  const table = execFileSync('ps',['-axo','pid=,ppid=,rss=,time='],{encoding:'utf8'})
    .trim().split('\n').map(row => row.trim().split(/\s+/));
  return roots.map(parent => {
    const ids = new Set([String(parent)]);
    let n;
    do {
      n=ids.size;
      for(const [id,ppid] of table) if(ids.has(ppid)) ids.add(id);
    } while(n !== ids.size);
    let rss=0,cpu=0;
    for(const [id,,kb,time] of table) if(ids.has(id)){
      rss+=Number(kb);
      cpu+=time.split(':').reduce((sum,v)=>sum*60+Number(v),0);
    }
    assert(rss>0);
    const physicalMiB = process.platform === 'darwin'
      ? Number(execFileSync('python3',[new URL('footprint.py',import.meta.url).pathname,...ids])) : undefined;
    return {n,physicalMiB,rssMiB:Math.round(rss/1024),cpuMs:Math.round(cpu*1000)};
  });
}

let base=0;
const browser=await chromium.launch({channel:'chrome'});
try {
  const page=await browser.newPage({viewport:{width:1280,height:720}});
  await page.route('**/*',r=>new URL(r.request().url()).hostname==='127.0.0.1'?r.continue():r.abort());
  page.on('pageerror',e=>console.error(e.message.slice(0,200)));
  const system=await browser.newBrowserCDPSession();
  const cdp=await page.context().newCDPSession(page);
  const chrome=(await system.send('SystemInfo.getProcessInfo')).processInfo.find(p=>p.type==='browser').id;
  async function sample() {
    const [server,browser]=memory(pid,chrome);
    const heap=await cdp.send('Runtime.getHeapUsage');
    return {server,browser,totalMiB:server.rssMiB+browser.rssMiB,heapMiB:Math.round(heap.usedSize/1048576)};
  }
  const events=new Map();
  await page.exposeFunction('recordHeading',(text,paint)=>{
    const event=events.get(text);
    if(!event) return;
    if(!paint) event.dom=performance.now()-event.start;
    else event.resolve({dom:event.dom,paint:performance.now()-event.start});
  });
  await page.addInitScript(()=>{
    let last;
    new MutationObserver(()=>{
      const text=document.querySelector('h1')?.textContent.trim();
      if(!text||text===last)return;
      last=text;
      window.recordHeading(text,false);
      requestAnimationFrame(()=>requestAnimationFrame(()=>window.recordHeading(text,true)));
    }).observe(document,{subtree:true,childList:true,characterData:true});
  });
  await page.goto(url);
  await page.waitForFunction(h=>document.querySelector('h1')?.textContent.trim()===h,heading,{timeout:15000});
  await delay(1200);
  const check=await page.evaluate(()=>{
    const style=getComputedStyle(document.querySelector('h1'));
    return {font:style.fontSize, weight:style.fontWeight, svg:document.querySelectorAll('svg').length,
      inputs:document.querySelectorAll('input').length,nodes:document.querySelectorAll('*').length};
  });
  if(process.env.SCREENSHOT) await page.screenshot({path:process.env.SCREENSHOT});
  const initial=await sample();
  console.log(JSON.stringify({mode,version:browser.version(),check,initial}));
  if(mode==='agent') base=(await (await fetch(url+'state',{headers:{authorization:'Bearer '+process.env.TOKEN}})).json()).revision;
  async function run(i) {
    const text=heading+' '+i;
    const source=original.replace(heading,text);
    const edit={base:base++,changes:{[path]:source}};
    let timer;
    const result=new Promise((resolve,reject)=>{
      timer=setTimeout(()=>reject(Error('timeout '+i)),20000);
      events.set(text,{start:performance.now(),resolve});
    });
    try {
      if(mode==='watch') await writeFile(file,source);
      if(mode==='agent') {
        const reply=await fetch(url+'edit',{method:'POST',headers:{authorization:'Bearer '+process.env.TOKEN,
          'content-type':'application/json'},body:JSON.stringify(edit)});
        const state=await reply.json();
        assert(reply.ok&&!state.error,JSON.stringify(state));
      }
      if(mode==='browser') {
        const state=await page.evaluate(e=>livepage.edit(e),edit);
        assert(!state.error,JSON.stringify(state));
      }
      return await result;
    }finally{clearTimeout(timer);events.delete(text);}
  }
  const first=await run(0);
  for(let i=1;i<=4;i++) await run(i);
  const start=await sample();
  const runs=[];
  for(let i=0;i<Number(count);i++)runs.push(await run(i+5));
  const end=await sample();
  if(process.env.SCREENSHOT) await page.screenshot({path:process.env.SCREENSHOT.replace(/\.png$/,'-last.png')});
  function stats(key){
    const sorted=runs.map(t=>t[key]).sort((a,b)=>a-b);
    return [.5,.95].map(q=>Math.round(sorted[Math.ceil(q*sorted.length)-1]*10)/10);
  }
  console.log(JSON.stringify({first,start,end,count:runs.length,dom:stats('dom'),twoFrames:stats('paint'),
    cpuMs:(end.browser.cpuMs+end.server.cpuMs-start.server.cpuMs-start.browser.cpuMs)/runs.length}));
}finally{
  await browser.close();
  if(mode==='watch') await writeFile(file,original);
  if(mode==='agent' && base>0) {
    const restored=await fetch(url+'edit',{method:'POST',headers:{authorization:'Bearer '+process.env.TOKEN,
      'content-type':'application/json'},body:JSON.stringify({base,changes:{[path]:original}})});
    assert(restored.ok,'failed to restore benchmark draft');
  }
}
