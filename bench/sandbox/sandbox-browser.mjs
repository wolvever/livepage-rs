// Measure via a private CDP pipe. No debugging port or saved browser profile.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtempSync, rmSync, openSync, closeSync} from 'node:fs';
import {join} from 'node:path';
import {setTimeout as wait} from 'node:timers/promises';

export async function openChrome(dir,selector,onEvent){
  const profile=mkdtempSync(join(dir,'chrome-'));
  const log=openSync(join(dir,'chrome.log'),'a');
  const chrome=spawn(process.env.CHROME||'chromium',[
    '--headless=new','--no-startup-window','--no-first-run','--disable-background-networking','--disable-extensions',
    '--no-default-browser-check','--window-size=1370,880','--remote-debugging-pipe','--user-data-dir='+profile
  ],{stdio:['ignore','ignore',log,'pipe','pipe']});
  closeSync(log);
  let next=0,sessionId,recv='';
  const pending=new Map();
  function cdp(method,params={}){
    return new Promise((resolve,reject)=>{
      const id=++next;
      const timer=setTimeout(()=>{pending.delete(id);reject(Error('Chrome timeout '+method))},32000);
      pending.set(id,r=>{
        clearTimeout(timer);
        if(r.error)reject(Error(r.error.message));else resolve(r.result);
      });
      chrome.stdio[3].write(JSON.stringify({method,params,sessionId,id})+'\0');
    });
  }
  chrome.stdio[4].setEncoding('utf8');
  chrome.stdio[4].on('data',chunk=>{
    recv+=chunk;
    let end;
    while((end=recv.indexOf('\0'))>=0){
      const msg=JSON.parse(recv.slice(0,end));
      recv=recv.slice(end+1);
      if(msg.method&&msg.sessionId===sessionId)onEvent?.(msg.method,msg.params);
      pending.get(msg.id)?.(msg);
      pending.delete(msg.id);
    }
  });
  function fail(){for(const f of pending.values())f({error:{message:'Chrome exited'}});pending.clear()}
  chrome.on('error',fail);
  chrome.on('exit',fail);
  async function close(){
    if(chrome.pid&&chrome.exitCode==null&&chrome.signalCode==null){
      const ended=once(chrome,'exit');
      chrome.kill('SIGTERM');
      const timer=setTimeout(()=>chrome.kill('SIGKILL'),1600);
      await ended;
      clearTimeout(timer);
    }
    rmSync(profile,{recursive:true,force:true,maxRetries:4});
  }
  async function evaluate(expression){
    const r=await cdp('Runtime.evaluate',{awaitPromise:true,returnByValue:true,expression});
    if(r.exceptionDetails)throw Error(r.exceptionDetails.text);
    return r.result.value;
  }
  async function visible(text,{color,timeout}={}){
    const origin=await evaluate(`new Promise(resolve=>{
      const t=performance.now();
      function check(){
        const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
        const el=doc.querySelector(${JSON.stringify(selector)});
        if(el&&el.innerText===${JSON.stringify(text)}&&el.checkVisibility()&&el.offsetWidth>0&&
           (!${JSON.stringify(color)}||doc.defaultView.getComputedStyle(el).color===${JSON.stringify(color)})){
          resolve(doc.defaultView.performance.timeOrigin);
          return;
        }
        if(performance.now()-t>${Number(timeout??20000)}){resolve(null);return}
        requestAnimationFrame(check);
      }
      check();
    })`);
    if(origin===null&&timeout!=null)return null;
    if(typeof origin!=='number')throw Error('Expected visible text did not appear');
    return origin;
  }
  async function navigate(url){
    const reply=await cdp('Page.navigate',{url});
    if(reply.errorText)throw Error(reply.errorText);
  }
  async function blank(){
    await navigate('about:blank');
    await wait(20);
    if(!await evaluate("location.href==='about:blank'"))throw Error('Previous document still mounted');
  }
  try{
    const {targetId}=await cdp('Target.createTarget',{url:'about:blank'});
    ({sessionId}=await cdp('Target.attachToTarget',{targetId,flatten:true}));
    return {cdp,close,blank,visible,navigate,evaluate};
  }catch(err){await close();throw err}
}
