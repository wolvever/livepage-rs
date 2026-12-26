import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {readFile,writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {createInterface} from 'node:readline';
import {fileURLToPath} from 'node:url';
import assert from 'node:assert/strict';
import {chromium} from 'playwright-core';
import {memory} from '../scripts/memory.mjs';

// Only include pages with a specific visible result. An empty shell is not a pass.
const cases={
  'midudev/aprendiendo-react':['.tw-followCard strong','Miguel Ángel Durán'],
  'antfu/vitesse-lite':['main a','Vitesse Lite'],
  'preactjs/preact-www':['.tagline','Fast 3kB alternative'],
  'bradtraversy/50projects50days':['.panel.active h3','Explore The World'],
  'gabrielecirulli/2048':['.title','2048'],
};
const elapsed=t=>+(performance.now()-t).toFixed(1);
const engines=['livepage','livepage-vite','vite','bun-vite','bun'];
const worker=fileURLToPath(new URL('server.mjs',import.meta.url));

function start(engine,app,bin,stack) {
  const commands={
    livepage:[bin,'dev',app,'--json'],
    'livepage-vite':[bin,'dev',app,'--vite','--json'],
    vite:[process.execPath,worker,engine,stack],
    'bun-vite':['bun','--no-install',worker,engine,stack],
    bun:['bun','--no-install',worker,engine,stack]
  };
  const [cmd,...args]=commands[engine];
  return spawn(cmd,args,{cwd:app,stdio:['ignore','pipe','pipe'],
    env:{...process.env,LIVEPAGE_BROWSER_WARM:'0'}});
}

async function rendered(page,selector,text) {
  // A site frame may be attached after DOMContentLoaded.
  const result=await page.waitForFunction(([selector,text])=>{
    const frame=document.querySelector('iframe[data-livepage]');
    const doc=frame?frame.contentDocument:document;
    if(doc&&[...doc.querySelectorAll(selector)].some(el=>
        el.getClientRects().length&&el.innerText.includes(text)))return frame?'frame':'page';
  },[selector,text],{timeout:8000});
  const frame=(await result.jsonValue())==='frame'?
    await (await page.locator('iframe[data-livepage]').elementHandle()).contentFrame():page.mainFrame();
  await result.dispose();
  await frame.evaluate(()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done()))));
  return frame;
}

async function stop(child) {
  if(child?.pid&&child.exitCode===null&&child.signalCode===null){
    const done=once(child,'exit');
    const timeout=setTimeout(()=>child.kill('SIGKILL'),3000);
    child.kill();
    try {await done} finally {clearTimeout(timeout)}
  }
}

export async function measure(p,app,engine,bin) {
  const row={engine};
  assert(engines.includes(engine),'Unknown engine '+engine);
  if(!Object.hasOwn(cases,p.repo))return {...row,status:'unprobed'};
  const [selector,label]=cases[p.repo];
  const path=join(app,p.sample);
  const source=await readFile(path,'utf8');
  assert(source.includes(label));
  const chrome=await chromium.launch({channel:'chrome'});
  const errors=[];
  let child,log='';
  try {
    const page=await chrome.newPage({serviceWorkers:'block'});
    row.chrome=chrome.version();
    page.on('console',msg=>{if(msg.type()==='error')log=(log+' '+msg.text()).slice(-1800)});
    page.on('pageerror',err=>errors.push(err.message));
    let origin;
    await page.route('**/*',r=>{
      const url=new URL(r.request().url());
      if(url.origin!==origin)return r.abort();
      if(p.repo==='preactjs/preact-www'&&url.pathname.startsWith('/.netlify/functions/repos'))
        return r.fulfill({json:[]});
      return r.continue();
    });
    async function launch(){
      child=start(engine,app,bin,p.stack);
      const timings={};
      if(process.env.LIVEPAGE_PROFILE==='1'&&engine.startsWith('livepage')){
        if(row.startup)row.restart=timings;
        else row.startup=timings;
      }
      createInterface({input:child.stderr}).on('line',line=>{
        const stage=/^livepage ([a-z-]+) ([0-9.]+) ms$/.exec(line);
        if(stage)timings[stage[1]]=Number(stage[2]);
        else log=(log+line+'\n').slice(-1800);
      });
      const lines=createInterface({input:child.stdout});
      const [line]=await Promise.race([
        once(lines,'line',{signal:AbortSignal.timeout(30000)}),
        once(child,'exit').then(([code])=>{throw Error('server exited '+code)})
      ]);
      const response=JSON.parse(line);
      const server=Array.isArray(response)?response[0]:response;
      if(server.error)throw Error(server.error);
      if(server.version)row.version=server.version;
      origin=new URL(server.url).origin;
      return server.url;
    }
    const startTime=performance.now();
    const url=await launch();
    row.readyMs=elapsed(startTime);
    for(const stage of ['first','repeat']) {
      row.stage=stage;
      const nav=performance.now();
      await page.goto(url,{waitUntil:'domcontentloaded',timeout:15000});
      const frame=await rendered(page,selector,label);
      row[stage+'Ms']=elapsed(nav);
      if(stage==='first')row.startToPageMs=elapsed(startTime);
      if(p.repo==='gabrielecirulli/2048')await frame.waitForSelector('.tile',{timeout:2500});
      if(p.repo==='midudev/aprendiendo-react'){
        const button=frame.locator('.tw-followCard-button').first();
        await button.click({timeout:2500});
        await frame.waitForFunction(()=>!document.querySelector('.tw-followCard-button').classList.contains('is-following'),null,{timeout:2500});
        assert.equal(await frame.locator('.tw-followCard').first().evaluate(el=>getComputedStyle(el).display),'flex');
      }
      if(p.repo==='antfu/vitesse-lite'){
        const input=frame.locator('main input').first();
        await input.fill('sample',{timeout:2500});
        await frame.waitForFunction(()=>!document.querySelector('main button').disabled,null,{timeout:2500});
      }
      if(p.repo==='bradtraversy/50projects50days'){
        await frame.locator('.panel').nth(1).click({timeout:2500});
        await frame.waitForSelector('.panel:nth-child(2).active',{timeout:2500});
        await frame.locator('.panel').first().click({timeout:2500});
      }
    }
    if(errors.length)throw Error(errors[0]);
    row.stage='edit';
    row.editsMs=[];
    for(let i=0;i<20;i++){
      const next=label+' '+(i+1)+'!';
      const start=performance.now();
      await writeFile(path,p.repo==='gabrielecirulli/2048'?
        source.replace('2048</h1>',next+'</h1>'):source.replaceAll(label,next));
      await rendered(page,selector,next);
      row.editsMs.push(elapsed(start));
    }
    if(errors.length)throw Error(errors[0]);
    const sorted=[...row.editsMs].sort((a,b)=>a-b);
    row.editP50Ms=sorted[9];
    row.editP95Ms=sorted[18];
    row.server=memory(child.pid)[0];
    if(engine!=='bun'){
      row.stage='restart';
      await page.goto('about:blank');
      await stop(child);
      await writeFile(path,source);
      const restart=performance.now();
      const url=await launch();
      await page.goto(url,{waitUntil:'domcontentloaded',timeout:15000});
      await rendered(page,selector,label);
      row.restartToPageMs=elapsed(restart);
    }
    if(errors.length)throw Error(errors[0]);
    delete row.stage;
    return {...row,status:'ok'};
  } catch(e) {
    return {...row,status:'error',error:errors[0]||e.message,log:log.slice(-450)};
  } finally {
    await stop(child);
    await chrome.close();
  }
}
