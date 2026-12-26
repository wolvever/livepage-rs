import {once} from 'node:events';
import {readFileSync} from 'node:fs';
import {openBrowser} from './headless.mjs';
const input=JSON.parse(readFileSync(0,'utf8'));
const batch=Array.isArray(input);
const jobs=batch?input:[input];
const browser=await openBrowser(jobs.some(job=>job.query.screenshot)?'chrome':undefined);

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
  }else await page.waitForTimeout(Math.min(5000,Math.max(0,query.waitMs??100)));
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

// A new isolated context releases the previous app's heap and storage.
// Write each result before opening the next app, including large screenshots.
try{
  for(const job of jobs){
    const page=await browser.newPage({viewport:{width:1280,height:720}});
    const result=await inspect(page,job);
    if(batch)await page.close();
    if(!process.stdout.write(JSON.stringify(result)+(batch?'\n':'')))await once(process.stdout,'drain');
  }
} finally {
  await browser.close();
}
