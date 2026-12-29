// Run inside a disposable Linux sandbox. See README.md for fixture format.
// node sandbox.mjs FIXTURE APP OUT LIVEPAGE CACHE
// node sandbox.mjs FIXTURE APP OUT --vite-sandbox SERVER_DIR
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {readFileSync,openSync,closeSync,fsyncSync,writeFileSync,appendFileSync,mkdirSync} from 'node:fs';
import {resolve,join,dirname,basename} from 'node:path';
import {pathToFileURL} from 'node:url';
import {setTimeout as wait} from 'node:timers/promises';
import {openChrome} from './sandbox-browser.mjs';
import {elapsed,measure} from './sandbox-metrics.mjs';
import {builds} from './sandbox-build.mjs';

const [fixture,root,output,engine,arg]=process.argv.slice(2);
if(!arg)throw Error('Expected FIXTURE APP OUT LIVEPAGE CACHE or FIXTURE APP OUT --vite-sandbox SERVER_DIR');
const {file,label,selector,edit}=await import(pathToFileURL(resolve(fixture)));
const binary=engine==='--vite-sandbox'?null:resolve(engine);
const app=resolve(root),dir=resolve(output),cache=resolve(arg);
const starts=Number(process.env.STARTS??3),count=Number(process.env.SAMPLES??20);
const steps=new Set((process.env.STEPS??'preview,edit,build').split(','));
const original=readFileSync(join(app,file),'utf8');
const baseUrl='http://127.0.0.1:18082/';
mkdirSync(dir);
const record=row=>appendFileSync(join(dir,'samples.jsonl'),JSON.stringify(row)+'\n');
const chrome=await openChrome(dir,selector);
let server,workspace,sourceFile,origin,url,revision=0;

function save(source){
  const fd=openSync(sourceFile,'w');
  try{writeFileSync(fd,source);fsyncSync(fd)}finally{closeSync(fd)}
}
async function rpc(session,path,data){
  const res=await fetch(session.url+'v2/'+path,{
    method:'POST',headers:{authorization:'Bearer '+session.token,'content-type':'application/json'},
    body:JSON.stringify(data)
  });
  if(!res.ok)throw Error('Workspace request failed '+res.status);
  return res.json();
}
async function stop(){
  if(!server||server.exitCode!==null||server.signalCode!==null)return;
  const exit=once(server,'exit');
  server.kill('SIGTERM');
  const timeout=setTimeout(()=>server.kill('SIGKILL'),6000);
  await exit;
  clearTimeout(timeout);
  server=null;
}
async function launch(n){
  await chrome.blank();
  const log=openSync(join(dir,'launch-'+n+'.log'),'w');
  const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_STORE:join(dir,'journal-'+n)};
  const result=await measure(async t=>{
    let ready;
    if(binary){
      server=spawn(binary,['serve',app,'--pool','--cache',cache],{env,stdio:['ignore','pipe',log]});
      const [buf]=await once(server.stdout,'data',{signal:AbortSignal.timeout(15000)});
      const pool=JSON.parse(buf);
      ready=elapsed(t);
      workspace=await rpc(pool,'workspaces',{files:[file]});
      url=workspace.previewUrl;
      sourceFile=join(workspace.directory,file);
    }else{
      server=spawn(process.execPath,['index.js'],{
        cwd:cache,stdio:['ignore',log,log],
        env:{...process.env,NODE_ENV:'development',SOURCE_CODE_DIR:dirname(app),AGENT_CONFIG_APP_ID:basename(app),PORT:'18082'}
      });
      url=baseUrl;
      for(;;){
        if(server.exitCode!==null||elapsed(t)>15000)throw Error('No response from vite-sandbox');
        try{if((await fetch(url,{method:'HEAD'})).ok)break}catch{}
        await wait(6);
      }
      ready=elapsed(t);
      sourceFile=join(app,file);
    }
    const assigned=elapsed(t);
    await chrome.navigate(url);
    origin=await chrome.visible(label);
    return {ready,assigned};
  });
  closeSync(log);
  record({kind:'start',n,...result});
}
async function change(kind,n){
  const {source,text}=edit(original,kind,n);
  const result=await measure(async t=>{
    save(source);
    const ack=elapsed(t);
    const seen=await chrome.visible(text);
    const visible=elapsed(t);
    const reload=seen!==origin;
    origin=seen;
    if(binary){
      const status=await rpc(workspace,'preview',{});
      if(status.savedRevision!==++revision||status.error)throw Error('Revision mismatch '+revision);
    }
    return {ack,visible,reload};
  });
  record({kind,n,...result});
}

try{
  const launches=steps.has('preview')?starts:1;
  for(let i=1;i<=launches;i++){
    await launch(i);
    if(i<launches){await chrome.blank();await stop();await wait(300)}
  }
  if(steps.has('preview'))for(let n=1;n<=count;n++){
    await chrome.blank();
    const result=await measure(async()=>{
      await chrome.navigate(url);
      origin=await chrome.visible(label);
    });
    record({kind:'open',n,...result});
  }
  if(steps.has('edit')){
    await wait(250);
    for(const kind of ['text','logic','import'])for(let n=1;n<=count;n++){
      await change(kind,n);
      await wait(65);
    }
    for(let n=1;n<=count;n++)for(const kind of ['remove','readd']){
      await change(kind,n);
      await wait(65);
    }
    if(!binary){
      save(original);
      await chrome.visible(label);
    }
  }
  if(steps.has('build')||steps.has('prebuilt')){
    await wait(350);
    await builds({binary,cache,app,dir,count,record,prebuilt:steps.has('prebuilt')});
  }
  console.log('OK');
}finally{
  try{await chrome.blank()}catch{}
  await stop();
  await chrome.close();
  if(!binary&&sourceFile&&readFileSync(sourceFile,'utf8')!==original)save(original);
}
