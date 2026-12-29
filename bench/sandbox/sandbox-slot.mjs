// node sandbox-slot.mjs FIXTURE APP OUT LIVEPAGE CACHE [web/preview.js]
// Linux cgroup v2. Supply an unused output directory and an installed project.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {readFileSync,writeFileSync,appendFileSync,mkdirSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {setTimeout as wait} from 'node:timers/promises';
import {openChrome} from './sandbox-browser.mjs';
import {measure} from './sandbox-metrics.mjs';

const [fixture,root,output,binary,cache,script]=process.argv.slice(2);
const {file,selector,label,edit}=await import(pathToFileURL(resolve(fixture)));
const source=readFileSync(script??new URL('../../web/preview.js',import.meta.url),'utf8');
const dir=resolve(output),count=Number(process.env.SAMPLES??20);
mkdirSync(dir);
const chrome=await openChrome(dir,selector);
const server=spawn(resolve(binary),['serve',resolve(root),'--pool','--cache',resolve(cache)],{
  env:{...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_STORE:join(dir,'journal')},
  stdio:['ignore','pipe','inherit']
});

// This runs in the editor. Inspect both the viewer and the actual app frame.
function editor(slot,url,selector,label){
  let warmed;
  function content(frame){
    const shell=frame.contentDocument;
    const child=shell?.querySelector('iframe[data-livepage]');
    const app=child?.contentDocument;
    const el=app?.querySelector(selector);
    if(el?.innerText===label&&el.offsetWidth>0&&el.checkVisibility({opacityProperty:true,visibilityProperty:true}))
      return {el,child,app,shell};
  }
  window.prepare=async()=>{
    if(!await slot.warm(url))return false;
    const deadline=performance.now()+20000;
    while(performance.now()<deadline){
      const state=content(slot.pending);
      if(state){warmed=state.el;return true}
      await new Promise(requestAnimationFrame);
    }
    return false;
  };
  window.reveal=async()=>{
    const frame=slot.open();
    await new Promise(requestAnimationFrame);
    const state=content(frame);
    if(!state?.child||state.el!==warmed||frame.inert||frame.src!==url)return null;
    const {el,child,app,shell}=state;
    const box=el.getBoundingClientRect();
    let x=box.left+box.width/2,y=box.top+box.height/2;
    if(!el.contains(app.elementFromPoint(x,y)))return null;
    const inner=child.getBoundingClientRect();
    x+=inner.left;
    y+=inner.top;
    if(shell.elementFromPoint(x,y)!==child)return null;
    const outer=frame.getBoundingClientRect();
    if(document.elementFromPoint(x+outer.left,y+outer.top)!==frame)return null;
    return true;
  };
  window.discard=()=>{warmed=null;slot.close()};
}

try{
  const [line]=await once(server.stdout,'data',{signal:AbortSignal.timeout(15000)});
  const pool=JSON.parse(line);
  const response=await fetch(pool.url+'v2/workspaces',{
    method:'POST',headers:{authorization:'Bearer '+pool.token,'content-type':'application/json'},
    body:JSON.stringify({files:[file]})
  });
  if(!response.ok)throw Error('Workspace request failed '+response.status);
  const {previewUrl,directory}=await response.json();
  // Navigating to a script as a text document establishes the workspace
  // origin without starting the app. The owner token stays in Node.
  await chrome.navigate(new URL('/app.js',previewUrl).href);
  if(!await chrome.evaluate(`document.readyState==='complete'||new Promise(r=>addEventListener('load',()=>r(true),{once:true}))`))
    throw Error('Host failed to load');
  const args=[previewUrl,selector,label].map(v=>JSON.stringify(v)).join(',');
  await chrome.evaluate(`(()=>{
    document.body.replaceChildren();
    document.body.style.cssText='position:fixed;inset:0;margin:0';
    ${source.replace('export function previewSlot','function previewSlot')}
    (${editor})(previewSlot(document.body),${args});
  })()`);
  for(let n=1;n<=count;n++){
    const warm=await measure(async()=>{
      if(!await chrome.evaluate('prepare()'))throw Error('Preview content missing');
    });
    const reveal=await measure(async()=>{
      if(!await chrome.evaluate('reveal()'))throw Error('Revealed preview failed text or hit test');
    });
    // An app served without its viewer looks correct but cannot receive updates.
    if(n===count){
      const path=join(directory,file);
      const {source,text}=edit(readFileSync(path,'utf8'),'text',1);
      writeFileSync(path,source,{flush:true});
      const received=await chrome.evaluate(`new Promise(resolve=>{
        const start=performance.now();
        function check(){
          const frame=document.querySelector('iframe').contentDocument.querySelector('iframe[data-livepage]');
          const el=frame?.contentDocument?.querySelector(${JSON.stringify(selector)});
          if(el?.innerText===${JSON.stringify(text)}&&el.offsetWidth>0)return resolve(true);
          if(performance.now()-start>5000)return resolve(false);
          requestAnimationFrame(check);
        }
        check();
      })`);
      if(!received)throw Error('Live update failed');
    }
    await chrome.evaluate('discard()');
    for(const [kind,row] of [['warm',warm],['reveal',reveal]])
      appendFileSync(join(dir,'samples.jsonl'),JSON.stringify({kind,n,...row})+'\n');
    await wait(20);
  }
  console.log('OK');
}finally{
  server.kill();
  await chrome.close();
}
