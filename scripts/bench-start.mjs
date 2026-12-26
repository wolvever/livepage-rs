// Use a disposable project. Pass project, relative JSX file and its literal heading.
import {openBrowser} from './headless.mjs';
import {checkpoint} from './bench-checkpoint.mjs';
import {spawn,execFileSync} from 'node:child_process';
import {once} from 'node:events';
import {createServer,request} from 'node:http';
import {mkdtemp,readFile,writeFile,rm,stat} from 'node:fs/promises';
import {resolve,join,dirname} from 'node:path';
import {tmpdir} from 'node:os';
import {setTimeout as delay} from 'node:timers/promises';
import assert from 'node:assert/strict';

const [root,source,heading,mode='native',outDir='dist']=process.argv.slice(2);
const api=outDir==='--api';
// Start Chrome alongside the first edit, just as an independent preview
// client would. Keep the original blank-page-first trial for comparison.
const parallel=process.argv.includes('--parallel');
const immediate=outDir==='--immediate'||api;
assert(['native','vite','react','vue','html','static','preview'].includes(mode));
const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const temp=await mkdtemp(join(tmpdir(),'lp-start-'));
const empty=['html','react','vue'].includes(mode);
const cwd=empty?temp:resolve(root);
const vite=mode==='vite'||mode==='preview';
const built=mode==='static'||mode==='preview';
const file=empty?join(cwd,({html:'index.html',react:'App.tsx',vue:'App.vue'})[mode]):resolve(cwd,source);
assert(!api||empty);
assert(!parallel||empty&&immediate);
let control,saved;
async function post(path,data){
  const req=request(control.url+'v2/editor/draft',{method:path==='save'?'PUT':'POST',headers:{authorization:'Bearer '+control.token,'content-type':'application/json'}});
  const pending=once(req,'response');
  req.end(JSON.stringify(data));
  const [response]=await pending;
  assert.equal(response.statusCode,200);
  let body='';
  for await(const chunk of response)body+=chunk;
  const result=JSON.parse(body);
  assert.equal(result.error,null);
  return result;
}
const component=join(dirname(file),'LivepageBenchTitle.tsx');
const original=empty?'':await readFile(file,'utf8');
if(!empty)assert.equal(original.split(heading).length,2);
assert(!await stat(component).catch(()=>null));
const now=()=>performance.now();
const ms=start=>Number((now()-start).toFixed(2));
let active,browser,page;
const report={mode,api,parallel};
const browserStart=now();
async function open(){
  browser=await openBrowser('chrome');
  page=await browser.newPage({viewport:{width:1280,height:720}});
  await page.route('**/*',r=>new URL(r.request().url()).hostname==='127.0.0.1'?r.continue():r.abort());
  await page.exposeFunction('livepageMeasured',(text,frame)=>{
    if(!active||active.label!==text)return;
    if(!frame)active.dom??=ms(active.start);
    else if(active.dom!=null){
      if(immediate)report.frameSignalMs=ms(start);
      active.finish([active.dom,ms(active.start)]);
    }
  });
  await page.addInitScript(()=>{
    let last;
    new MutationObserver(()=>{
      const title=document.querySelector('h1')?.textContent.trim();
      if(!title||title===last)return;
      last=title;
      window.livepageMeasured(title,false);
      requestAnimationFrame(()=>requestAnimationFrame(()=>window.livepageMeasured(title,true)));
    }).observe(document,{subtree:true,childList:true,characterData:true});
  });
  report.browser=browser.version();
  report.blankPageMs=ms(browserStart);
}
const ready=open();
if(!parallel)await ready;
async function writeTitle(title,first){
  const code=mode==='html'?'<h1>'+title+'</h1>':mode==='vue'?'<template><h1>'+title+'</h1></template>':
    'export default function LivepageBenchTitle(){return <'+(empty?'h1':'span')+'>'+title+'</'+(empty?'h1':'span')+'>}';
  if(api){
    const result=await post('edit',{base:0,changes:{[file.slice(cwd.length+1)]:code},draft:true});
    const saveStart=now();
    saved=post('save',{base:result.revision}).then(value=>{
      report.launchToSaveMs=ms(start);
      report.saveMs=ms(saveStart);
      assert.equal(value.savedRevision,1);
    });
    return;
  }
  await writeFile(empty?file:component,code);
  if(empty&&immediate)saved=checkpoint(cwd).then(()=>report.launchToSaveMs=ms(start));
  if(!empty&&first)await writeFile(file,'import LivepageBenchTitle from "./LivepageBenchTitle";\n'+original.replace(heading,'<LivepageBenchTitle/>'));
}
const cli=args=>JSON.parse(execFileSync(bin,[...args,'--json'],{cwd,encoding:'utf8',timeout:60000}));
const start=parallel?browserStart:now();
const service=spawn(vite?join(cwd,'node_modules/.bin/vite'):bin,vite?
  [...(built?['preview','--outDir',outDir]:['dev']),'--host','127.0.0.1','--port','0']:
  api?['serve','.']:[...(built?['preview','--dist',outDir]:['dev']),'--json'],
  {cwd,stdio:['ignore','pipe','inherit'],env:{...process.env,NO_COLOR:'1'}});
async function measure(label,change){
  const done=new Promise(finish=>{active={label,start:now(),finish}});
  await change();
  let timer;
  try{return await Promise.race([done,new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('heading timed out')),20000)})])}
  finally{clearTimeout(timer);active=null}
}
function run(args){
  const t=now(), result=cli(args);
  return {ms:ms(t),bytes:result.bytes,changed:result.changed,source:result.source};
}
try{
  let url;
  const signal=AbortSignal.timeout(45000);
  const ended=once(service,'exit',{signal}).then(([code])=>{throw Error('server exited '+code)});
  do{
    const [message]=await Promise.race([once(service.stdout,'data',{signal}),ended]);
    if(api)control=JSON.parse(message);
    url=api?control.previewUrl:vite?message.toString().match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0]:(built?JSON.parse(message):JSON.parse(message)[0]).url;
  }while(!url);
  report.startup=ms(start);
  if(immediate&&!built){
    report.openAndEdit=await measure('LivepageTrial0',()=>Promise.all([
      writeTitle('LivepageTrial0',true).then(()=>report.launchToWriteMs=ms(start)),
      ready.then(()=>{
        report.navigateMs=ms(start);
        return page.goto(url,{waitUntil:'domcontentloaded'});
      }).then(()=>report.launchToDocumentMs=ms(start))
    ]));
    report.launchToFrames=ms(start);
    if(empty){
      await saved;
      assert((await readFile(file,'utf8')).includes('LivepageTrial0'));
    }
  }else if(empty){
    await page.goto(url);
    await page.waitForFunction(()=>document.querySelector('[data-livepage-toolbar]'));
    await delay(100);
  }else{
    report.initial=await measure(heading,()=>page.goto(url,{waitUntil:'domcontentloaded'}));
    report.launchToFrames=ms(start);
    report.size=await page.locator('h1').evaluate(h=>getComputedStyle(h).fontSize);
    report.icons=await page.locator('svg').count();
  }
  if(!built&&!immediate){
    await delay(2100);
    const times=[];
    for(let i=0;i<=20;i++){
      const title='LivepageTrial'+i;
      const time=await measure(title,()=>writeTitle(title,!i));
      if(!i)report.first=time;else times.push(time);
    }
    for(const [key,n] of [['dom',0],['frames',1]]){
      const a=times.map(t=>t[n]).sort((a,b)=>a-b);
      report[key]={p50:a[9],p95:a[18]};
    }
    if(!vite){
      const out=join(temp,'dist');
      const args=['build','--outDir',out];
      report.files=run(args);
      report.repeat=run(args);
      report.zip=run(['build','--zip',join(temp,'site.zip')]);
      if(!empty){
        const viteArgs=['build','--vite','--outDir',join(temp,'vite')];
        report.viteFiles=run(viteArgs);
        report.viteRepeat=run(viteArgs);
        const html=await readFile(join(temp,'vite/index.html'),'utf8');
        const chunk=html.match(/src="\.\/(assets\/[^"]+\.js)"/);
        assert(chunk);
        assert((await readFile(join(temp,'vite',chunk[1]),'utf8')).includes('LivepageTrial20'));
      }
      const staticServer=createServer(async(req,res)=>{
        const path=new URL(req.url,'http://localhost').pathname;
        const data=await readFile(join(out,path==='/'?'index.html':path)).catch(()=>null);
        if(!data){res.writeHead(404).end();return}
        res.setHeader('Content-Type',path.endsWith('.js')?'text/javascript':path.endsWith('.css')?'text/css':'text/html');
        res.end(data);
      }).listen(0,'127.0.0.1');
      await once(staticServer,'listening');
      try{
        await page.goto('http://127.0.0.1:'+staticServer.address().port+'/');
        await page.getByText('LivepageTrial20',{exact:true}).first().waitFor({timeout:6000});
      }finally{staticServer.close()}
    }
  }
  console.log(JSON.stringify(report));
} finally {
  await browser?.close();
  if(service.exitCode===null){
    const done=once(service,'exit');
    service.kill();await done;
  }
  if(!empty&&!built){
    await writeFile(file,original);
    await rm(component,{force:true});
  }
  await rm(temp,{recursive:true,force:true});
}
