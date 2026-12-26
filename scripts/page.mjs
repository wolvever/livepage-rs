import {once} from 'node:events';
import {readFileSync} from 'node:fs';
import {openBrowser} from './headless.mjs';
import {jobs} from './jobs.mjs';
let browser,engine;

async function inspect(page,{url,query}){
  const errors=[];
  const record=text=>{if(errors.length<12)errors.push(text.slice(0,500))};
  page.on('pageerror',e=>record(e.message));
  page.on('console',m=>{if(m.type()==='error')record(m.text())});
  page.on('response',r=>{if(r.status()>=400)record(r.status()+' '+new URL(r.url()).pathname)});
  await page.goto(url,{waitUntil:'domcontentloaded',timeout:12000});
  await page.waitForFunction(()=>window.livepageInspect?.().revision!=null,null,{timeout:10000,polling:25});
  if(query.expect!=null&&query.waitMs>0){
    await page.waitForFunction(q=>!window.livepageInspect(q).error,query,{timeout:query.waitMs,polling:25})
      .catch(e=>{if(e.name!=='TimeoutError')throw e});
  }else if(query.waitMs>0) await page.waitForTimeout(Math.min(5000,query.waitMs));
  const data=await page.evaluate(q=>window.livepageInspect(q),query);
  if(query.screenshot&&!data.error){
    await page.evaluate(async()=>{await document.fonts.ready});
    const opts={animations:'disabled',timeout:8000,style:'[data-livepage-toolbar]{display:none!important}'};
    const site='iframe[data-livepage]';
    const scope=await page.locator(site).count()?page.frameLocator(site):page;
    const image=query.selector?await scope.locator(query.selector).first().screenshot(opts):
      await page.screenshot({...opts,fullPage:true});
    data.png=image.toString('base64');
  }
  data.issues=[...new Set([...data.issues,...errors])];
  data.ok=!data.error&&!data.issues.length;
  data.browser=browser.version();
  return data;
}

// Reuse the process only. A fresh context owns every job, including failures.
async function run(job){
  const mode=job.query.screenshot?'chrome':process.env.LIVEPAGE_BROWSER;
  if(!browser?.isConnected()||engine!==mode){
    await browser?.close();
    browser=await openBrowser(mode);
    engine=mode;
  }
  const context=await browser.newContext({viewport:{width:1280,height:720}});
  try{
    return await inspect(await context.newPage(),job);
  }finally{
    await context.close();
  }
}
try{
  if(process.argv[2]==='--worker'){
    await jobs(run);
  }else{
    const input=JSON.parse(readFileSync(0,'utf8'));
    const batch=Array.isArray(input);
    for(const job of batch?input:[input]){
      const result=await run(job);
      if(!process.stdout.write(JSON.stringify(result)+(batch?'\n':'')))await once(process.stdout,'drain');
    }
  }
}finally{
  await browser?.close();
}
