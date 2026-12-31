import {createHash} from 'node:crypto';
import {stripVTControlCharacters} from 'node:util';
import {tmpdir} from 'node:os';
import {cpSync,mkdtempSync,readFileSync,writeFileSync,mkdirSync,rmSync,statSync} from 'node:fs';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {join,resolve} from 'node:path';
import {setTimeout as wait} from 'node:timers/promises';
import {request,rpc} from '../../tests/http.mjs';
import {pageProbe} from './page-check.mjs';
import {openChrome} from './sandbox-browser.mjs';
// Use an isolated Linux sandbox. Source and dependencies must already exist.
const [executable,checkout,cache,mode,component]=process.argv.slice(2);
const stock=mode==='stock',paired=stock||mode==='compare';
if(!['auto','instant','live','manual','compare','stock'].includes(mode)||!cache||!checkout||!executable||stock&&cache!=='-')
  throw Error('Usage: node preview-build.mjs LIVEPAGE APP PACK.lp|- auto|instant|live|manual|compare|stock [component.tsx]');
const bin=resolve(executable),source=resolve(checkout);
const html=readFileSync(join(source,'index.html'),'utf8');
// A starter may retain an unused TSX file after switching to a standalone page.
const standalone=!/<script\b[^>]*\bsrc\s*=/i.test(html);
const entry=component??(standalone?'index.html':'src/main.tsx');
const orig=readFileSync(join(source,entry),'utf8');
const editComponent=component?(await import('./react-edit.mjs')).componentEdit(orig):null;
const pack=cache==='-'?null:resolve(cache);
const dir=mkdtempSync(join(tmpdir(),'preview-build-')),children=[];
const app=pack?source:join(dir,'checkout');
const vite=join(app,'node_modules/vite/bin/vite.js');
// Each pair imports the same helper paths and bytes. The marker remains local.
const marker='lp'+createHash('sha256').update(orig).digest('hex').slice(0,12);
const omit=new Set(['.livepage','dist','node_modules/.vite','node_modules/.vite-temp'].map(path=>join(source,path)));
const editFirst=mode==='live'||mode==='manual';
const env={...process.env,LIVEPAGE_CACHE_DIR:join(dir,'cache'),LIVEPAGE_STORE:join(dir,'db'),TMPDIR:dir,LIVEPAGE_BROWSER_WARM:'0',BROWSER:'none'};
const now=()=>performance.now(),ms=t=>Math.round(now()-t);
const stat=(file,key)=>Number(readFileSync('/sys/fs/cgroup/'+file,'utf8').match(new RegExp('^'+key+' (\\d+)','m'))[1]);
const cpu=()=>stat('cpu.stat','usage_usec')/1000;
const r={mode,phase:'chrome',err:0,bad:0,edits:[],anonMiB:0};
let b,w,base,monitor,from,rev=0;
function sample(){
  r.anonMiB=Math.max(r.anonMiB,Math.round(stat('memory.stat','anon')/1048576));
  r.totalMiB=Math.max(r.totalMiB??0,Math.round(Number(readFileSync('/sys/fs/cgroup/memory.current','utf8'))/1048576));
}
async function launch(args,dev=false){
  const child=spawn(dev?process.execPath:bin,args,{cwd:app,env,stdio:['ignore','pipe','inherit']});
  children.push(child);
  let str='';
  return new Promise((ok,fail)=>{
    const timer=setTimeout(()=>fail(Error('boot timeout')),20000);
    child.once('exit',()=>{clearTimeout(timer);fail(Error('boot exit'))});
    child.stdout.on('data',s=>{
      if(str===null)return;
      str+=s;
      if(dev){
        const url=stripVTControlCharacters(str).match(/Local:\s+(http:\/\/127\.0\.0\.1:\d+\/\S*)\s/)?.[1];
        if(url){clearTimeout(timer);str=null;ok({previewUrl:url,directory:app})}
        return;
      }
      if(str.includes('\n')){
        clearTimeout(timer);
        const line=str.split('\n')[0];str=null;
        try{ok(JSON.parse(line))}catch{fail(Error('boot json'))}
      }
    });
  });
}
async function see(expected,previous=0){
  const q=pageProbe({origin:base,root:standalone?'body':'#root',previous,...(expected?{selector:'#lp-proof',expected}:{})});
  const deadline=now()+14000;
  do{
    const verdict=await b.evaluate(q).catch(()=>null);
    if(verdict?.ok)return;
    if(['error-screen','overlay'].includes(verdict?.reason))r.reason=verdict.reason;
    await wait(8);
  }while(now()<deadline);
  throw Error('visibility');
}
async function go(url,expected){
  const prev=await b.evaluate('performance.timeOrigin');
  base=new URL(url).origin;
  await b.navigate(url);await see(expected,prev);
}
async function run(executable,args){
  const child=spawn(executable,args,{cwd:app,env,stdio:['ignore','ignore','inherit']});
  const [code]=await once(child,'exit');
  if(code!==0)throw Error('build');
}
// Keep Chrome and the development server running while a clean Vite CLI
// produces each release. Match LivePage's stored ZIPs, including file writes.
const storeZip=`
from pathlib import Path
from zipfile import ZipFile
import sys
root=Path(sys.argv[1])
with ZipFile(sys.argv[2],'w') as z:
    for p in sorted(root.rglob('*')):
        if p.is_file(): z.writestr(p.relative_to(root).as_posix(),p.read_bytes())
`;
async function archive(name){
  const t=now(),cut=cpu(),o=r[name]={};
  if(mode==='auto'&&name!=='repeat'){
    o.ready=false;
    do{
      const q=await rpc(w,'preview',{});
      if(q.buildReady&&q.savedRevision===rev&&q.revision===rev){o.ready=true;break}
      await wait(20);
    }while(ms(t)<10000);
  }
  o.wait=ms(t);
  const start=now(),before=cpu();
  const path=join(dir,name+'.zip');
  if(stock){
    const out=join(dir,name+'-build');
    await run(process.execPath,[vite,'build','--base','./','--outDir',out,'--emptyOutDir']);
    o.compile=ms(start);
    await run('python3',['-c',storeZip,out,path]);
  }else{
    const res=await request(w,'build',{vite:true,base:rev},{accept:'application/zip'});
    if(!res.ok){o.status=res.status;throw Error('build')}
    writeFileSync(path,Buffer.from(await res.arrayBuffer()));
  }
  o.zip=ms(start);o.wall=ms(t);o.bytes=statSync(path).size;o.zipCpu=Math.round(cpu()-before);o.cpu=Math.round(cpu()-cut);
  return path;
}
// Compare extracted names and bytes, independent of ZIP timestamp and order.
// Reading every member also checks every CRC. Never print project filenames.
const verifyZip=`
import hashlib,sys,zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
    digest=hashlib.sha256()
    names=z.namelist()
    if len(names)!=len(set(names)) or not z.read('index.html'): raise ValueError('invalid site')
    for name in sorted(names):
        digest.update(hashlib.sha256(name.encode()).digest())
        digest.update(hashlib.sha256(z.read(name)).digest())
    if len(sys.argv)>2: z.extractall(sys.argv[2])
    print(digest.hexdigest())
`;
function verify(path,dist){
  return execFileSync('python3',['-c',verifyZip,path,...(dist?[dist]:[])],{env,encoding:'utf8',stdio:'pipe'}).trim();
}
async function checkExport(name,path,index){
  r.phase=name+'-crc';
  const dist=join(dir,name+'-static');
  r.digests[name]=verify(path,dist);
  r.phase=name+'-static';
  const built=await launch(['preview','--dist',dist,'--json']);
  const tag=marker+'r'+index;
  await go(built.url,tag+'-12');await wait(350);await see(tag+'-12');
  r.phase=name+'-click';await b.evaluate("document.getElementById('lp-proof').click()");
  await see(tag+'-15');
}
try{
  if(!pack)cpSync(source,app,{
    recursive:true,verbatimSymlinks:true,
    filter:path=>!omit.has(path)
  });
  b=await openChrome(dir,'body',(m,p)=>{
    if(m==='Runtime.exceptionThrown')r.err++;
    if(m==='Network.responseReceived'&&p.response.url.startsWith(base+'/')&&p.response.status>=400&&!p.response.url.endsWith('favicon.ico'))r.bad++;
  });
  await Promise.all(['Network','Runtime','Page'].map(x=>b.cdp(x+'.enable')));
  await b.cdp('Network.setBlockedURLs',{urls:['https://*','wss://*']});
  from=cpu();monitor=setInterval(sample,80);sample();
  r.phase='start';const start=now();
  const flags=mode==='manual'?[]:['--build'];
  if(stock){
    w=await launch([vite,'--host','127.0.0.1','--port','0','--clearScreen','false','--logLevel','info'],true);
  }else if(pack){
    const admin=await launch(['serve',app,'--pool','--cache',pack,...flags]);
    r.pool=ms(start);w=await rpc(admin,'workspaces',{files:[entry]});
  }else{
    const [status]=await launch(['dev',app,'--vite',...flags,'--json']);
    w={...JSON.parse(readFileSync(join(app,'.livepage/session.json'),'utf8')),directory:app,previewUrl:status.url};
  }
  r.ready=ms(start);
  r.phase='preview';await go(w.previewUrl);r.visible=ms(start);r.openCpu=Math.round(cpu()-from);
  r.phase='first';const first=editFirst?null:await archive('first');
  if(first)r.startToZip=ms(start);
  // Read navigation milestones after the timed first request. Never store
  // resource names or page contents. Each duration uses the top page clock.
  const navigation=()=>b.evaluate(`(()=>{
    const win=document.querySelector('iframe[data-livepage]')?.contentWindow??window;
    const p=win.performance;
    const [n]=p.getEntriesByType('navigation');
    if(!n)return null;
    const offset=p.timeOrigin-performance.timeOrigin;
    const stamp=t=>t?Math.round(offset+t):null;
    const obs=new win.PerformanceObserver(()=>{});
    obs.observe({type:'longtask',buffered:true});
    const long=obs.takeRecords().map(t=>t.duration);
    obs.disconnect();
    const scripts=p.getEntriesByType('resource').filter(e=>/\\.m?js(?:[?#]|$)/.test(e.name));
    return {frame:Math.round(offset),response:stamp(n.responseEnd),interactive:stamp(n.domInteractive),
      dom:stamp(n.domContentLoadedEventEnd),scripts:scripts.length,
      maxTask:Math.round(Math.max(0,...long)),
      cached:scripts.filter(e=>!e.transferSize&&e.decodedBodySize).length,
      transfer:Math.round(scripts.reduce((a,e)=>a+e.transferSize,0)/1024),
      kb:Math.round(scripts.reduce((a,e)=>a+e.decodedBodySize,0)/1024)};
  })()`).catch(()=>null);
  if(paired)r.navigation=await navigation();
  if(component)await b.evaluate('(document.querySelector("iframe[data-livepage]")?.contentWindow??window).__lpProbeDocument=true');
  let initialEdit,lastEdit;
  for(let j=0;j<3;j++){
    r.phase='edit'+j;
    const tag=marker+'r'+j,nd='feature_'+tag,sub=join(w.directory,'src',nd,'nested');
    const prefix=standalone?'./src/':'./';
    const proof='import {label as currentLabel} from "'+prefix+nd+'/nested/value";\n{const badge=document.createElement("button");badge.id="lp-proof";badge.textContent=currentLabel(4);badge.onclick=()=>{badge.textContent=currentLabel(5)};badge.style.cssText="position:fixed;z-index:2147483647;top:0;left:0;display:block;background:white;color:black";document.getElementById("lp-proof")?.remove();document.body.appendChild(badge);}\n';
    const code=editComponent?editComponent('./'+nd+'/nested/value'):standalone?orig.replace(/<\/body\s*>/i,()=>'<script type="module">'+proof+'</script></body>'):orig+'\n'+proof;
    const cut=cpu(),t=now();
    lastEdit=t;
    mkdirSync(sub,{recursive:true});
    writeFileSync(join(sub,'value.ts'),'export function label(k:number){return "'+tag+'-"+(k*3)}\n',{flush:paired});
    writeFileSync(join(w.directory,entry),code,{flush:paired});
    await see(tag+'-12');
    const event={visible:ms(t)};
    r.edits.push(event);
    // Stock Vite has no checkpoint API. Only LivePage can confirm one.
    if(!stock){
      do{
        const saved=await rpc(w,'preview',{});
        if(saved.revision>rev&&saved.savedRevision===saved.revision&&!saved.error){
          rev=event.rev=saved.revision;event.confirm=ms(t);break
        }
        await wait(8);
      }while(ms(t)<15000);
      if(!event.rev)throw Error('durability');
    }
    event.cpu=Math.round(cpu()-cut);
    if(paired&&j===0){
      r.phase='initialEdit';initialEdit=await archive('initialEdit');
      r.initialEdit.endToEnd=ms(t);
      r.editNavigation=await navigation();
      if(component)r.sameDocument=await b.evaluate('!!(document.querySelector("iframe[data-livepage]")?.contentWindow??window).__lpProbeDocument');
    }
  }
  r.phase='edited';const edited=await archive('edited');
  r.edited.endToEnd=ms(lastEdit);
  r.phase='repeat';const repeat=await archive('repeat');
  r.flowCpu=Math.round(cpu()-from);sample();r.flowAnonMiB=r.anonMiB;r.flowTotalMiB=r.totalMiB;
  r.phase='crc';
  r.digests={repeat:verify(repeat)};
  if(first)r.digests.first=verify(first);
  if(initialEdit)await checkExport('initialEdit',initialEdit,0);
  await checkExport('edited',edited,2);
  r.stable=r.digests.repeat===r.digests.edited;
  if(!stock&&!readFileSync(edited).equals(readFileSync(repeat)))throw Error('unstable');
  if(r.err||r.bad)throw Error('browser');
  r.phase='done';
}catch(e){r.error=e.name;process.exitCode=1}
finally{
  clearInterval(monitor);sample();if(from)r.cpu=Math.round(cpu()-from);
  console.log(JSON.stringify(r));
  if(b)await b.close().catch(()=>{});
  for(const c of children.reverse())if(c.exitCode===null&&c.signalCode===null){
    const done=once(c,'exit');c.kill('SIGTERM');const timer=setTimeout(()=>c.kill('SIGKILL'),2000);await done.catch(()=>{});clearTimeout(timer)
  }
  rmSync(dir,{recursive:true,force:true,maxRetries:4});
}
