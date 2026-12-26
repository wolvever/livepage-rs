import {readFileSync} from 'node:fs';
import {openBrowser} from './headless.mjs';
const {url,query}=JSON.parse(readFileSync(0,'utf8'));
const browser=await openBrowser();
try{
  const page=await browser.newPage({viewport:{width:1280,height:720}});
  const errors=[];
  const record=text=>{if(errors.length<12)errors.push(text.slice(0,500))};
  page.on('pageerror',e=>record(e.message));
  page.on('console',m=>{if(m.type()==='error')record(m.text())});
  page.on('response',r=>{if(r.status()>=400)record(r.status()+' '+new URL(r.url()).pathname)});
  await page.goto(url,{waitUntil:'domcontentloaded',timeout:12000});
  await page.waitForFunction(()=>window.livepageInspect?.().revision!=null,null,{timeout:10000,polling:25});
  await page.waitForTimeout(Math.min(2000,Math.max(0,query.waitMs??100)));
  const data=await page.evaluate(q=>window.livepageInspect(q),query);
  data.issues=[...new Set([...data.issues,...errors])];
  data.ok=!data.error&&!data.issues.length;
  data.browser=browser.version();
  process.stdout.write(JSON.stringify(data));
} finally {
  await browser.close();
}
