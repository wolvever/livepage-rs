// Exercise unpacked output on its own origin. Keep URLs, DOM text and PNGs private.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {setTimeout as wait} from 'node:timers/promises';
import {openChrome} from './sandbox-browser.mjs';

function visibleText(origin,previous,expected){
  const body=document.body;
  if(location.origin!==origin||performance.timeOrigin===previous||!body)return false;
  const text=body.innerText.trim();
  if(!text||!text.includes(expected))return false;
  const walker=document.createTreeWalker(body,NodeFilter.SHOW_TEXT);
  const range=document.createRange();
  while(walker.nextNode()){
    const node=walker.currentNode;
    if(!node.data.trim()||!node.parentElement.checkVisibility({checkOpacity:true,checkVisibilityCSS:true}))continue;
    range.selectNodeContents(node);
    const {top,bottom,left,right}=range.getBoundingClientRect();
    if(bottom>0&&top<innerHeight&&right>0&&left<innerWidth&&bottom>top&&right>left)return true;
  }
  return false;
}

export async function inspectExport(bin,dist,expected='',interact){
  const root=mkdtempSync(join(tmpdir(),'lp-export-'));
  const start=performance.now();
  const elapsed=()=>Math.round(performance.now()-start);
  const child=spawn(resolve(bin),['preview','--dist',resolve(dist),'--json'],{stdio:['ignore','pipe','inherit']});
  const exit=once(child,'exit');
  let browser;
  try{
    let url;
    const address=Promise.race([once(child.stdout,'data',{signal:AbortSignal.timeout(10000)}),
      exit.then(()=>{throw Error('Static server exited before reporting its address')})])
      .then(([line])=>{url=JSON.parse(line).url;return elapsed()});
    const requests=new Map(),failed=new Set(),external=new Set(),externalTypes=new Set();
    let exceptions=0,errors=0;
    const chrome=openChrome(root,'body',(event,p)=>{
      if(event==='Runtime.exceptionThrown')exceptions++;
      if(event==='Runtime.consoleAPICalled'&&p.type==='error')errors++;
      if(event==='Network.requestWillBeSent')requests.set(p.requestId,p.request.url);
      if(event==='Network.responseReceived'&&p.response.status>=400||
         event==='Network.loadingFailed'&&!p.canceled){
        const target=requests.get(p.requestId);
        if(!url)return;
        if(target?.startsWith(url)&&!target.endsWith('/favicon.ico'))failed.add(target);
        if(target?.startsWith('http')&&!target.startsWith(url)){
          external.add(target);
          externalTypes.add(p.type);
        }
      }
    });
    // Bind the static server and launch the browser in parallel. Finish both
    // attempts before cleanup, including when one of them fails.
    const setup=chrome.then(async b=>{
      browser=b;
      await Promise.all([...['Network','Runtime','Page'].map(domain=>b.cdp(domain+'.enable')),
        b.cdp('Emulation.setDeviceMetricsOverride',{width:1280,height:720,deviceScaleFactor:1,mobile:false})]);
      return elapsed();
    });
    await Promise.allSettled([address,setup]);
    const [serverMs,chromeMs]=await Promise.all([address,setup]);
    const origin=new URL(url).origin;
    const {cdp,evaluate}=browser;
    async function view(width,height,mobile){
      const previous=mobile?await evaluate('performance.timeOrigin'):0;
      if(mobile)await cdp('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile});
      const begin=elapsed();
      if(mobile)await cdp('Page.reload');
      else await browser.navigate(url);
      const probe='('+visibleText+')(...'+JSON.stringify([origin,previous,expected])+')';
      const deadline=performance.now()+16000;
      // Wait inside the renderer rather than polling the document from Node.
      // A reload can discard the execution context while this is pending.
      const ready='new Promise(resolve=>{const end=performance.now()+1000;function check(){if('+probe+')resolve(true);else if(performance.now()>=end)resolve(false);else requestAnimationFrame(check)}check()})';
      while(performance.now()<deadline&&!await evaluate(ready).catch(()=>false))await wait(5);
      const ms=elapsed()-(mobile?begin:0);
      await wait(1200);
      const visible=await evaluate(probe);
      const paint=await evaluate('Math.round(performance.getEntriesByName("first-contentful-paint")[0]?.startTime)||null');
      const text=await evaluate('document.body.innerText');
      const broken=await evaluate('Array.from(document.images).filter(i=>i.src&&i.complete&&!i.naturalWidth&&i.src.startsWith(location.origin+"/")).length');
      const {data}=await cdp('Page.captureScreenshot',{format:'png',optimizeForSpeed:true});
      const b=Buffer.from(data,'base64');
      const png=b.subarray(0,8).toString('hex')==='89504e470d0a1a0a'&&b.readUInt32BE(16)===width&&b.readUInt32BE(20)===height;
      return {visible,ms,png,text,broken,begin,paint};
    }
    const desktop=await view(1280,720,false);
    // Never submit a form or follow an arbitrary link in a supplied app.
    await cdp('Input.dispatchKeyEvent',{type:'rawKeyDown',key:'Tab',code:'Tab',windowsVirtualKeyCode:9});
    await cdp('Input.dispatchKeyEvent',{type:'keyUp',key:'Tab',code:'Tab',windowsVirtualKeyCode:9});
    const focused=await evaluate('!!document.activeElement&&document.activeElement!==document.body');
    const before=await evaluate('scrollY');
    await cdp('Input.dispatchMouseEvent',{type:'mouseWheel',x:300,y:380,deltaX:0,deltaY:420});
    await wait(120);
    const scrolled=(await evaluate('scrollY'))>before;
    const mobile=await view(390,844,true);
    let action;
    if(interact){
      const start=elapsed();
      const passed=await interact({cdp,evaluate});
      action={passed:passed===true,ms:elapsed()-start};
    }
    const brokenImages=desktop.broken+mobile.broken;
    const ok=desktop.visible&&desktop.png&&mobile.visible&&mobile.png&&!exceptions&&!failed.size&&!brokenImages&&(!action||action.passed);
    return {text:[desktop.text,mobile.text],result:{ok,serverMs,chromeMs,firstMs:desktop.ms,
      navigationMs:desktop.ms-desktop.begin,paintMs:desktop.paint,desktop:desktop.visible,desktopPng:desktop.png,action,
      focused,scrolled,mobile:mobile.visible,reloadMs:mobile.ms,mobilePng:mobile.png,brokenImages,
      exceptions,errors,localFailures:failed.size,externalFailures:external.size,externalTypes:[...externalTypes]}};
  }finally{
    if(child.exitCode===null)child.kill();
    await exit.catch(()=>{});
    await browser?.close();
    rmSync(root,{recursive:true,force:true,maxRetries:3});
  }
}

if(import.meta.main){
  const [bin,dist,expected]=process.argv.slice(2);
  if(!dist)throw Error('Expected LIVEPAGE EXTRACTED_DIR [EXPECTED_TEXT]');
  const {result}=await inspectExport(bin,dist,expected);
  console.log(JSON.stringify(result));
  if(!result.ok)process.exitCode=1;
}
