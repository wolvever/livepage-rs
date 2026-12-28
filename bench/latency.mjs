// Run one cached project at a time. Each sample owns a new workspace
// and origin, one navigation and exactly one source change.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {createInterface} from 'node:readline';
import {chromium} from 'playwright-core';
import {chromeArgs} from '../scripts/headless.mjs';
import {memory} from '../scripts/memory.mjs';
import {archive} from './archive.mjs';
import {editor} from './slot.mjs';
import {change} from './change.mjs';
import {request} from '../tests/http.mjs';

const now=()=>performance.now();
const ms=t=>+(now()-t).toFixed(1);
const percentile=(list,p)=>[...list].sort((a,b)=>a-b)[Math.ceil(p*list.length)-1];
const bin=process.env.LIVEPAGE_BIN??resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

export async function visible(page,label,timeout=12000,profile=false){
  const result=await page.evaluate(async ([text,timeout,profile])=>{
    const deadline=performance.now()+timeout;
    const frame=()=>new Promise(resolve=>requestAnimationFrame(resolve));
    const matches=()=>{
      const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
      return doc.body?.innerText.toLowerCase().includes(text.toLowerCase());
    };
    do{
      await frame();
      if(!matches())continue;
      await frame();
      if(!matches())continue;
      if(!profile)return true;
      // Use one time origin even when the app runs in a nested document.
      const end=performance.now();
      const app=(document.querySelector('iframe[data-livepage]')?.contentWindow??window).performance;
      const offset=app.timeOrigin-performance.timeOrigin;
      const nav=app.getEntriesByType('navigation')[0];
      const resources=app.getEntriesByType('resource');
      const scripts=resources.filter(r=>r.initiatorType==='script');
      const at=t=>t?+(offset+t).toFixed(1):null;
      return {
        response:+performance.getEntriesByType('navigation')[0].responseEnd.toFixed(1),
        appStart:+offset.toFixed(1),appResponse:at(nav?.responseEnd),
        lastScript:at(Math.max(0,...scripts.map(r=>r.responseEnd))),
        dom:at(nav?.domContentLoadedEventEnd),
        paint:at(app.getEntriesByName('first-contentful-paint')[0]?.startTime),
        verified:+end.toFixed(1),requests:resources.length,
        bytes:resources.reduce((total,r)=>total+r.transferSize,0)
      };
    }while(performance.now()<deadline);
    return false;
  },[label,timeout,profile]);
  if(!result)throw Error('Expected visible text was absent after paint');
  if(profile)return result;
}

export function account(...pids){
  const [server,browser]=memory(...pids);
  const field=server.physicalMiB==null?'rssMiB':'physicalMiB';
  return {server,browser,totalMiB:+(server[field]+browser[field]).toFixed(1),cpuMs:server.cpuMs+browser.cpuMs};
}

export async function fixtures(page,name){
  // Offline application dependencies. Do not intercept source or page URLs.
  if(name==='shadcn-ui/taxonomy')await page.route('**/_vercel/insights/script.js',route=>
    route.fulfill({contentType:'application/javascript',body:'/* no analytics in local preview */'}));
  if(name==='elk-zone/elk'){
    const replies={
      '/api/v2/instance':{domain:'m.webtoo.ls',title:'Local test',version:'4.3.0',languages:['en'],configuration:{urls:{streaming:null},statuses:{max_characters:500},media_attachments:{supported_mime_types:[]}},usage:{users:{active_month:0}},registrations:{enabled:false}},
      '/nodeinfo/2.0':{version:'2.0',software:{name:'mastodon',version:'4.3.0'},protocols:['activitypub']},
      '/api/v1/timelines/public':[]
    };
    for(const [path,json] of Object.entries(replies))await page.route(url=>url.origin==='https://m.webtoo.ls'&&url.pathname===path,
      route=>route.fulfill({headers:{'access-control-allow-origin':'*'},json}));
  }
  if(name==='TanStack/query')await page.route('https://api.github.com/repos/TanStack/query*',route=>
    route.fulfill({headers:{'access-control-allow-origin':'*'},json:{full_name:'TanStack/query',description:'Query',subscribers_count:1,stargazers_count:2,forks_count:3}}));
  if(name==='gothinkster/react-redux-realworld-example-app')await page.route('**/api/**',route=>
    route.fulfill({headers:{'access-control-allow-origin':'*'},json:{articles:[],articlesCount:0,tags:[]}}));
  if(name==='louislam/uptime-kuma'){
    await page.route('**/api/entry-page',route=>route.fulfill({json:{type:'setup-database'}}));
    await page.route('**/setup-database-info',route=>route.fulfill({json:{needSetup:true}}));
  }
  if(name==='usememos/memos')await page.route('**/memos.api.*/*',route=>{
    const url=new URL(route.request().url());
    if(url.pathname.endsWith('/RefreshToken'))return route.fulfill({status:401,json:{code:'unauthenticated',message:'No session'}});
    // Anonymous instance with public reading enabled and no feed items.
    return route.fulfill({contentType:'application/proto',body:Buffer.from(url.pathname.endsWith('/GetInstanceProfile')?[40,2]:[])});
  });
}

export async function measure({app,name,sha,mode,args=[],file,label,sourceRoot=app,storage={},launches=0,editing=false,expression=false,logic=false,preload=false,freshContext=false,managed=preload||freshContext,zip=false},count=20,setup){
  const r={name,sha,mode,editing,expression,logic,preload,freshContext,managed,serverStarts:0,resets:0,samples:[],stages:{}};
  let chrome,client,child,page,log='';
  const errors=[];
  try{
    r.stage='chrome';
    chrome=await chromium.launchServer({channel:'chrome',args:managed?chromeArgs:[],proxy:{server:'http://127.0.0.1:1',bypass:'localhost,127.0.0.1,[::1]'}});
    client=await chromium.connect(chrome.wsEndpoint());
    r.chrome=client.version();
    let host,cdp,navigations=0;
    // A browser-owned page closes its private context on page.close().
    // Keep Chrome running across workspace switches as the inspector does.
    async function openPage(){
      page=await client.newPage({serviceWorkers:'block'});
      await fixtures(page,name);
      if(setup)await setup(page);
      host=preload?await editor(page):null;
      page.on('pageerror',e=>errors.push(e.message.slice(0,140)));
      page.on('console',m=>{if(m.type()==='error')r.console=m.text().slice(0,140)});
      page.on('framenavigated',()=>navigations++);
      cdp=await page.context().newCDPSession(page);
    }
    await openPage();
    r.stage='start';
    const env={...process.env,...storage,LIVEPAGE_PROFILE:'1',LIVEPAGE_BROWSER_WARM:'0'};
    delete env.LIVEPAGE_TOKEN;
    delete env.LIVEPAGE_URL;
    const source=readFileSync(join(sourceRoot,file),'utf8');
    const serve=['serve',...args,'--json'];
    if(!launches)serve.push('--pool');
    else if(!args.includes('--cache'))serve.push('--workspace');
    if(launches&&editing)throw Error('startup workspace is a prepared preview');
    const start=now();
    child=spawn(bin,serve,{cwd:app,env,stdio:['ignore','pipe','pipe'],detached:true});
    createInterface({input:child.stderr}).on('line',line=>{
      if(line.startsWith('livepage-io ')){
        const data=JSON.parse(line.slice(12));
        (r.io??=[]).push(data);
        return;
      }
      const match=/^livepage ([a-z0-9-]+) ([0-9.]+) ms$/.exec(line);
      if(match?.[1]==='vite-create-server')r.serverStarts++;
      if(match?.[1]==='vite-reset')r.resets++;
      if(line.startsWith('livepage vite-discard '))r.discard=line.slice(22,180);
      if(match)r.stages[match[1]]=Number(match[2]);
      else log=(log+line+'\n').slice(-400);
    });
    const [line]=await Promise.race([once(createInterface({input:child.stdout}),'line',{signal:AbortSignal.timeout(45000)}),
      once(child,'exit').then(()=>{throw Error(log||'server exited')})]);
    const admin=JSON.parse(line);
    if(!admin.url)throw Error(admin.error??'no pool URL');
    r.readyMs=ms(start);
    const sample=()=>account(child.pid,chrome.process().pid);
    r.retained=[];
    r.bundled=env.LIVEPAGE_VITE_BUNDLED==='1';
    for(let i=0;i<=count;i++){
      const record={};
      if(i===0)r.first=record;
      else r.samples.push(record);
      r.stage='open';
      const begin=now();
      let workspace;
      if(i===0&&launches){
        workspace=admin.workspace;
        if(!workspace?.previewUrl)throw Error('no startup workspace');
      }else{
        let res;
        do{
          res=await request(admin,'workspaces',editing?{editing:true}:{});
          if(!editing||res.status!==503||ms(begin)>3000)break;
          await res.text();
          await new Promise(done=>setTimeout(done,30));
        }while(true);
        if(!res.ok)throw Error('workspace '+res.status);
        workspace=await res.json();
        record.create=ms(begin);
      }
      if(freshContext&&i>0)await openPage();
      const view=host?await host.warm(workspace.previewUrl):page;
      if(!host)await page.goto(workspace.previewUrl,{waitUntil:'domcontentloaded',timeout:20000});
      record.dom=ms(begin);
      // Chrome throttles animation in a hidden cross-site frame. During
      // preload wait for real app content. Check paint after activation.
      if(host){
        await view.waitForFunction(text=>{
          const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
          return doc.body?.innerText.toLowerCase().includes(text.toLowerCase());
        },label,{polling:16,timeout:12000});
      }else await visible(view,label,editing?45000:12000);
      record.start=ms(begin);
      if(i===0)r.launchToVisible=ms(start);
      if(host){
        const reveal=now();
        await host.open(workspace.previewUrl);
        await visible(view,label);
        record.open=ms(reveal);
        record.total=ms(begin);
      }
      if(name==='louislam/uptime-kuma'&&await view.evaluate(()=>document.querySelector('iframe[data-livepage]')?.contentDocument.body.innerText.includes('Page Not Found')))throw Error('unexpected 404 route');
      if(errors.length)throw Error(errors[0]);
      if(i===0){
        r.initial=sample();
        r.navigation=await view.evaluate(()=>{
          const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
          const perf=doc.defaultView.performance;
          const resources=perf.getEntriesByType('resource');
          return {requests:resources.length,bytes:resources.reduce((sum,e)=>sum+e.transferSize,0),
            paint:perf.getEntriesByType('paint').map(e=>[e.name,e.startTime])};
        });
      }
      r.stage='edit';
      const {changes,next}=change({file,label,name,source,logic,expression},i);
      navigations=0;
      const t=now();
      const saved=await request(workspace,'editor/draft',{base:0,changes});
      const result=await saved.json();
      record.save=ms(t);
      if(!saved.ok||result.savedRevision!==1)throw Error(result.error??'edit did not persist');
      await visible(view,next,i===0?60000:12000);
      record.edit=ms(t);
      record.navigations=navigations;
      if(errors.length)throw Error(errors[0]);
      if(i===0)r.edited=sample();
      if(i===count)r.final=sample();
      if(i===0||i===count||i%10===0){
        const {usedSize}=await cdp.send('Runtime.getHeapUsage');
        const {documents,nodes,jsEventListeners}=await cdp.send('Memory.getDOMCounters');
        const stats=i===0?r.edited:i===count?r.final:sample();
        r.retained.push({i,usedSize,documents,nodes,jsEventListeners,...stats});
      }
      if(zip&&i===count)r.archive=archive(bin,app,workspace);
      const close=now();
      if(host)await host.close();
      if(freshContext)await page.close();
      const deleted=await request(admin,'DELETE workspaces/'+workspace.id);
      record.close=ms(close);
      if(!deleted.ok)throw Error('cleanup '+deleted.status);
    }
    if(launches){
      r.stage='restart';
      // Each startup owns a new journal. Keep Chrome open and time all work
      // from process launch. No preloaded frame or previously saved database.
      r.restarts=[];
      for(let i=0;i<launches;i++){
        if(freshContext)await openPage();
        const parent=mkdtempSync(join(tmpdir(),'lp-journal-'));
        const fresh={...env,LIVEPAGE_STORE:join(parent,'store')};
        const t=now();
        const proc=spawn(bin,serve,{cwd:app,env:fresh,stdio:['ignore','pipe','pipe'],detached:true});
        const done=once(proc,'exit');
        const io=[],stages={};
        createInterface({input:proc.stderr}).on('line',line=>{
          if(line.startsWith('livepage-io '))io.push(JSON.parse(line.slice(12)));
          const match=/^livepage ([a-z0-9-]+) ([0-9.]+) ms$/.exec(line);
          if(match)stages[match[1]]=Number(match[2]);
        });
        try{
          const [line]=await Promise.race([once(createInterface({input:proc.stdout}),'line',{signal:AbortSignal.timeout(30000)}),
            done.then(()=>{throw Error('restart exited')})]);
          const w=JSON.parse(line).workspace;
          if(!w?.previewUrl)throw Error('restart failed');
          const row={launch:ms(t),stages};
          await page.goto(w.previewUrl,{waitUntil:'domcontentloaded',timeout:20000});
          row.dom=ms(t);
          row.browser=await visible(page,label,12000,true);
          row.visible=ms(t);
          const {changes,next}=change({file,label,name,source,logic,expression},count+i+1);
          const edit=now();
          const res=await request(w,'editor/draft',{base:0,changes});
          if(!res.ok||(await res.json()).savedRevision!==1)throw Error('first save failed');
          row.save=ms(edit);
          await visible(page,next);
          row.edit=ms(edit);
          // This game fetches audio after it renders. Drain those requests
          // outside the timer before stopping the server backing the tab.
          if(name==='doublespeakgames/adarkroom')
            await page.waitForLoadState('networkidle',{timeout:5000});
          if(errors.length)throw Error(errors[0]);
          if(storage.LIVEPAGE_NFS_ROOT&&(!io.some(x=>x.stage==='edit')||io.some(x=>x.serialNs!==0)))
            throw Error('expected a cached startup and local save');
          r.restarts.push(row);
        }finally{
          if(proc.exitCode===null&&proc.signalCode===null)process.kill(-proc.pid,'SIGTERM');
          await done;
          rmSync(parent,{recursive:true,force:true});
          if(freshContext)await page.close();
        }
      }
      if(launches>=20)for(const k of ['launch','visible','save','edit'])
        r[k+'P95Ms']=percentile(r.restarts.map(s=>s[k]),.95);
    }
    r.status='ok';
    delete r.stage;
  }catch(e){
    r.status='error';
    r.error=(errors[0]||e.message).slice(0,230);
    r.log=log;
    if(page)r.text=await page.evaluate(()=>(document.querySelector('iframe[data-livepage]')?.contentDocument??document).body?.innerText.slice(0,170)).catch(()=>undefined);
    if(child?.exitCode===null&&chrome)try{r.failure=account(child.pid,chrome.process().pid)}catch{}
  }finally{
    if(child?.pid&&child.exitCode===null){
      const done=once(child,'exit');
      try{process.kill(-child.pid,'SIGTERM')}catch{}
      const timer=setTimeout(()=>{try{process.kill(-child.pid,'SIGKILL')}catch{}},3000);
      await done;
      clearTimeout(timer);
    }
    if(chrome)await chrome.kill().catch(()=>{});
    if(client)await client.close().catch(()=>{});
  }
  for(const field of ['start','open','total','edit','create','dom','save','close']){
    const times=r.samples.map(s=>s[field]).filter(Number.isFinite);
    if(times.length>=20)r[field]={p50:percentile(times,.5),p95:percentile(times,.95)};
  }
  return r;
}
