const params = new URLSearchParams(location.search);
const paired = params.get('paired');
const sandbox=params.get('sandbox')==='1';
const viewer = !sandbox && (paired || params.get('preview'));
const channel = (location.protocol==='https:'?'wss://':'ws://') + location.host;
const dataNode=document.getElementById('lp-first');
if(dataNode){first=JSON.parse(dataNode.textContent);dataNode.textContent='';dataNode.remove()}
const query = [first?'seen='+first.revision:'',globalThis.__packages?'':'runtime',paired?'paired='+encodeURIComponent(paired):''].filter(Boolean);
const socket = sandbox ? null : new WebSocket(channel+'/events'+(query.length?'?'+query.join('&'):''));
let bar, download;
if (viewer) {
  const host = document.createElement('div');
  host.dataset.livepageToolbar='';
  document.body.append(host);
  const shadow = host.attachShadow({mode:'open'});
  shadow.innerHTML = `<style>
    aside{position:fixed;right:16px;bottom:16px;z-index:2147483647;display:flex;align-items:center;
      gap:14px;background:#16222c;color:white;border-radius:10px;box-shadow:0 4px 18px #0003;padding:10px 14px;font:500 13px/20px system-ui}
    span:before{content:"";display:inline-block;width:7px;height:7px;border-radius:50%;background:#5be4ac;margin:0 8px 1px 0}
    a{padding:5px 10px;border-radius:6px;text-decoration:none;background:#c9f5e6;color:#10392f;font-weight:650}
    a:hover{background:white}
  </style><aside><span role="status">Connecting</span><a download hidden>Download ZIP</a></aside>`;
  bar = shadow.querySelector('span');
  if(!globalThis.__packages)bar.textContent='Waiting for an entry file';
  download = shadow.querySelector('a');
  socket.onclose = () => { bar.textContent = 'Disconnected'; download.hidden = true; };
}
let preview;
if(socket)socket.onmessage = async ({data}) => {
  const message = JSON.parse(data);
  if(first){
    if(message.received!==first.revision)return location.reload();
    first=null;
    socket.send(await initialReceipt);
    return;
  }
  const frame = message.template ? await (await fetch('/template.json')).json() : message;
  if (frame.reload) return location.reload();
  const receipt=await display(frame);
  if(receipt)socket.send(receipt);
};
async function display(frame){
  if (!globalThis.__packages) {
    if (frame.site) globalThis.__packages={};
    else if(frame.runtime){
      const script=document.createElement('script');
      script.text=frame.runtime;
      document.head.append(script);
      script.remove();
    }else {
      const vendor=document.createElement('script');
      vendor.src='/vendor.js';
      await new Promise(resolve=>{vendor.onload=vendor.onerror=resolve;document.head.append(vendor)});
      if (!globalThis.__packages) return location.reload();
    }
  }
  if(!frame.site)preview ??= createPreview(frame.entry, frame.env, !sandbox);
  attempted=frame.revision;
  issues.length=0;
  network.length=0;
  let error;
  try {
    if(frame.site)await showSite(frame);
    else applyPatch(preview, frame);
  } catch (err) {
    error = String(err);
    console.error(err);
  }
  const heading = sandbox?'':(site?.contentDocument??document).querySelector('h1')?.textContent.trim().slice(0,240) ?? '';
  if (bar) {
    bar.textContent = error ? 'Render failed' : (frame.incomplete ? 'Draft' : 'Live') + ' · revision ' + frame.revision;
    download.hidden = Boolean(error || frame.incomplete);
    download.href = '/download/' + encodeURIComponent(viewer) + '/' + frame.revision;
  }
  if(!error)mounted=frame.revision;
  // Give post-mount errors one frame to arrive. Repeated inspections of
  // a settled page and awaited binding updates need no new delay.
  if(sandbox)settleUntil=performance.now()+(frame.binding?0:16);
  if(!error&&frame.vite&&!frame.hmr&&parent!==window&&frame.revision===0)
    parent.postMessage('livepage:ready','*');
  publish();
  if(!sandbox)return JSON.stringify({revision:frame.revision, error, heading});
}

// The write credential stays outside the page. Only an explicit preview opens this channel.
let mounted, mappedRevision, selected, attempted, settleUntil=0;
const issues=[],network=[];
let publish=()=>{};
let fullVersion;
const environment=()=>{
  const m=/(?:Edg|Firefox|HeadlessChrome|Chrome|Version)\/([\d.]+)/.exec(navigator.userAgent);
  const browser=navigator.userAgent.includes('Edg/')?'Edge':m?.[0].split('/')[0]??'Other';
  return {browser:browser==='Version'?'Safari':browser,version:fullVersion??/Edg\/([\d.]+)/.exec(navigator.userAgent)?.[1]??m?.[1]??'',
    width:innerWidth,height:innerHeight,dpr:devicePixelRatio,language:navigator.language,online:navigator.onLine};
};
const record=message=>{
  const line=String(message).replace(/Bearer +[^\s]+/gi,'Bearer [redacted]').replace(/(https?:\/\/[^\s?#]+)[?#]\S*/g,'$1').slice(0,500);
  if(!line||issues.at(-1)===line)return;
  if(issues.length===8)issues.shift();
  issues.push(line);
  publish();
};
function observe(win){
  if(viewer&&win.PerformanceObserver){
    // Resource Timing exposes status and duration without intercepting requests.
    // Keep only bounded same-origin paths. Never collect search strings or bodies.
    const observer=new win.PerformanceObserver(list=>{
      for(const e of list.getEntries()){
        if((!e.responseStatus||e.responseStatus<400)&&e.duration<1000)continue;
        const url=new URL(e.name);
        if(url.origin!==location.origin||/^\/(?:v2|download|review|mapped|actions)\//.test(url.pathname))continue;
        if(network.length===8)network.shift();
        network.push({path:url.pathname.slice(0,180),status:e.responseStatus,ms:Math.round(e.duration)});
        publish();
      }
    });
    observer.observe({type:'resource',buffered:true});
  }
  win.addEventListener('error',e=>{
    if(e.message)return record(e.message);
    const path=e.target?.src||e.target?.href;
    if(path)record('Load failed '+new URL(path,win.location.href).pathname);
  },true);
  win.addEventListener('unhandledrejection',e=>record(e.reason));
  const previous=win.console.error;
  win.console.error=(...args)=>{
    previous.apply(win.console,args);
    record(args.map(v=>typeof v==='string'||v instanceof win.Error?String(v):typeof v).join(' '));
  };
}
const doc=()=>document.querySelector('iframe[data-livepage]')?.contentDocument??document;
// Resolve against the app document for both the viewer and the private browser.
function rendered(node){
  if(node.closest('[hidden],[inert],[aria-hidden=true]'))return false;
  // A transparent ancestor leaves the child’s own computed opacity at 1.
  if(node.checkVisibility)return node.checkVisibility({checkOpacity:true,checkVisibilityCSS:true});
  const style=node.ownerDocument.defaultView.getComputedStyle(node);
  return !!node.getClientRects().length&&style.visibility==='visible'&&style.opacity!=='0';
}
function controlName(node){
  const ids=node.getAttribute('aria-labelledby');
  const label=ids?.split(/\s+/).map(id=>node.ownerDocument.getElementById(id)?.textContent).join(' ').trim();
  return (label||node.getAttribute('aria-label')||node.labels?.[0]?.innerText||node.placeholder||node.innerText||'').trim();
}
function appMatches(root,key){
  if(!key.startsWith('role:'))return root.querySelectorAll(key);
  const [,role,label]=/^role:([a-z-]+)(?:=([\s\S]*))?$/.exec(key)??[];
  if(!role)throw Error('Use role:ROLE or role:ROLE=LABEL');
  const native={emphasis:'em,[data-streamdown=em]',heading:'h1,h2,h3,h4,h5,h6',button:'button,input[type=submit]',textbox:'input:not([type]),input[type=text],textarea',
    searchbox:'input[type=search]',link:'a[href]',checkbox:'input[type=checkbox]',strong:'strong,[data-streamdown=strong]'};
  const selectors=['[role="'+role+'"]',Object.hasOwn(native,role)&&native[role]].filter(Boolean);
  return Array.from(root.querySelectorAll(selectors.join(','))).filter(n=>rendered(n)&&(!n.hasAttribute('role')||n.getAttribute('role')===role)&&(label==null||controlName(n)===label));
}
// DOM mutations can make a target ready between frames. Keep a timer for
// visibility changes driven by CSS or layout, and disconnect on either wake.
function waitForChange(stop){
  return new Promise(resolve=>{
    const observer=new MutationObserver(done);
    const timer=setTimeout(done,Math.min(16,Math.max(0,stop-performance.now())));
    function done(){
      observer.disconnect();
      clearTimeout(timer);
      resolve();
    }
    observer.observe(doc(),{subtree:true,childList:true,characterData:true,attributes:true});
  });
}
const controls=sandbox?sandboxControls():null;
const route=()=>doc().location.href==='about:srcdoc'?site.dataset.path:doc().location.pathname;
if(viewer || sandbox){
  observe(window);
  globalThis.livepageInspect=(query={})=>{
    const root=doc();
    const result={environment:environment(),revision:attempted,displayed:mounted,route:route(),title:root.title,issues:[...issues]};
    if(network.length)result.network=[...network];
    try{
      if(query.route && query.route!==result.route)throw Error('Wrong route');
      if(attempted!==mounted)throw Error('Render failed');
      const matches=query.selector?appMatches(root,query.selector):[root.body];
      result.matches=matches.length;
      if(!matches.length){
        result.text=root.body.innerText.trim().slice(0,240);
        throw Error('No matching element');
      }
      const el=matches[0],rect=el.getBoundingClientRect();
      const style=root.defaultView.getComputedStyle(el);
      result.text=(el.innerText??el.textContent).trim().slice(0,4096);
      result.visible=rendered(el);
      result.bounds={x:rect.x,y:rect.y,width:rect.width,height:rect.height};
      result.style={color:style.color,background:style.backgroundColor,fontSize:style.fontSize};
      result.controls=[];
      for(const node of el.querySelectorAll('a,button,input,textarea,select,[role=button]')){
        if(!rendered(node))continue;
        result.controls.push({ref:controls?.ref(node),tag:node.localName,label:controlName(node).slice(0,100),disabled:!!node.disabled});
        if(result.controls.length===40)break;
      }
      if(query.expect!=null&&!result.visible)throw Error('Matching element is hidden');
      if(query.expect!=null&&!result.text.includes(query.expect))throw Error('Expected text missing');
      result.ok=!issues.length;
    }catch(e){result.ok=false;result.error=e.message}
    return result;
  };
}
if(viewer){
  const id=paired||crypto.randomUUID();
  const actions=new WebSocket(channel+'/actions/'+encodeURIComponent(viewer)+'/'+id);
  function diagnostics(){
    const report={event:'diagnostics',revision:attempted,displayed:mounted,environment:environment(),
      issues:[...issues],network:network.length?network:undefined,route:route().slice(0,240)};
    let text=JSON.stringify(report);
    // Match the server's 16 KiB limit after JSON escaping and UTF-8 encoding.
    // Large issues must not hide the newest error or truncate the live DOM report.
    if(text.length*3>16384){
      const encoder=new TextEncoder();
      while(report.issues.length>1&&encoder.encode(text).length>16384){
        report.issues.shift();
        text=JSON.stringify(report);
      }
    }
    return text;
  }
  let scheduled=false;
  publish=()=>{
    if(scheduled||attempted==null||actions.readyState!==WebSocket.OPEN)return;
    scheduled=true;
    setTimeout(()=>{
      scheduled=false;
      if(actions.readyState===WebSocket.OPEN&&actions.bufferedAmount<32768)
        actions.send(diagnostics());
    },30);
  };
  actions.onopen=publish;
  if(paired&&navigator.userAgentData?.getHighEntropyValues){
    navigator.userAgentData.getHighEntropyValues(['fullVersionList']).then(info=>{
      const versions=info.fullVersionList??[];
      fullVersion=(versions.find(v=>/Google Chrome|Microsoft Edge/.test(v.brand))??
        versions.find(v=>v.brand==='Chromium'))?.version;
      if(fullVersion)publish();
    }).catch(()=>{}); // A browser may expose only its reduced version.
  }
  for(const name of ['online','offline','resize','popstate'])addEventListener(name,publish);
  const button=document.createElement('button');
  button.textContent='Select';
  button.style.cssText='font:inherit;color:white;background:none;border:1px solid #789;border-radius:6px;padding:4px 10px;cursor:pointer';
  bar.after(button);
  if(paired){
    const disconnect=document.createElement('button');
    disconnect.textContent='Disconnect agent';
    disconnect.onclick=async()=>{
      const response=await fetch('/v2/connect',{method:'DELETE',body:paired});
      if(response.ok){disconnect.remove();actions.close();socket.close()}
    };
    button.after(disconnect);
  }
  async function mark(){
    if(mappedRevision===mounted)return;
    const r=await fetch('/mapped/'+encodeURIComponent(viewer)+'/'+mounted+(site&&route().startsWith('/site/')?'?'+route().slice(6):''));
    if(!r.ok)throw Error(await r.text());
    const patch=await r.json();
    if(patch.revision!==mounted)throw Error('View changed');
    if(patch.html!=null){
      const body=new DOMParser().parseFromString(patch.html,'text/html').body;
      const all=doc().body.querySelectorAll('*'), annotated=body.querySelectorAll('*');
      if(all.length!==annotated.length||[...all].some((el,i)=>el.tagName!==annotated[i].tagName))throw Error('Runtime structure differs from source');
      all.forEach((el,i)=>{if(annotated[i].dataset.lpSource)el.dataset.lpSource=annotated[i].dataset.lpSource;});
    }else applyPatch(preview,patch);
    mappedRevision=mounted;
  }
  function anchor(el){
    const marker=el?.getAttribute('data-lp-source');
    if(!marker)throw Error('No literal source owner');
    const [path,start]=marker.split('#');
    return {path,start:Number(start),rendered:el.textContent.trim().slice(0,256),instances:doc().querySelectorAll('[data-lp-source="'+CSS.escape(marker)+'"]').length};
  }
  button.onclick=async()=>{
    button.disabled=true;
    try{
      await mark();
      const rev=mounted;
      bar.textContent='Click an element';
      doc().addEventListener('click',e=>{
        e.preventDefault();e.stopImmediatePropagation();
        try{
          if(rev!==mounted)throw Error('View changed');
          selected={...anchor(e.target.closest('[data-lp-source]')),base:rev};
          bar.textContent=e.target.tagName.toLowerCase()+' selected';
        }catch(err){bar.textContent=err.message;}
        button.disabled=false;
      },{capture:true,once:true});
    }catch(err){bar.textContent=err.message;button.disabled=false;}
  };
  actions.onmessage=async({data})=>{
    const q=JSON.parse(data);
    const send=result=>actions.send(JSON.stringify({viewer:id,revision:mounted,route:route(),issues,...result}));
    try{
      if(q.action==='page'){
        const stop=performance.now()+(q.waitMs??0);
        if(q.expect==null&&q.waitMs)await new Promise(resolve=>setTimeout(resolve,q.waitMs));
        let result=globalThis.livepageInspect(q);
        while(q.expect!=null&&result.error&&performance.now()<stop){
          await waitForChange(stop);
          result=globalThis.livepageInspect(q);
        }
        return send(result);
      }
      if(mounted!==q.base||q.route&&q.route!==route())throw Error('Wrong viewer revision or route');
      if(q.action==='selection'){
        if(selected?.base!==mounted)throw Error('Select an element first');
        return send({anchor:selected});
      }
      if(q.action==='locate')await mark();
      const find=selector=>{
        const matches=doc().querySelectorAll(selector);
        if(matches.length!==1)throw Error('Expected one element. Found '+matches.length);
        return matches[0];
      };
      let el=find(q.selector);
      if(q.action==='click')el.click();
      // Allow click handlers to commit queued state before reading the DOM.
      if(q.action==='click')await new Promise(resolve=>setTimeout(resolve,0));
      const stop=performance.now()+1800;
      let text;
      for(;;){
        el=find(q.after??q.selector);
        text=el.textContent.trim().slice(0,1024);
        if(q.expect==null||q.expect===text||performance.now()>=stop)break;
        await waitForChange(stop);
      }
      if(q.expect!=null&&q.expect!==text)throw Error('Unexpected text '+text);
      send({text,tag:el.localName,visible:!!el.getClientRects().length,anchor:q.action==='locate'?anchor(el):undefined});
    }catch(e){send({error:e.message});}
  };
}

// Update text and attributes in place when scripts and the page structure are unchanged.
let site=document.querySelector('iframe[data-livepage]'), lastHTML;
async function showSite(frame){
  if(frame.unchanged)return;
  if(!site){
    site=document.createElement('iframe');
    site.dataset.livepage='';
    site.title='Page preview';
    site.style.cssText='position:fixed;inset:0;border:0;height:100%;width:100%';
    document.getElementById('root').append(site);
  }
  const location=site.contentWindow.location;
  // History routers strip the Vite base and expect the root route on startup.
  const path=(frame.hmr||frame.vite)&&frame.site==='index.html'?'':frame.site;
  const current=location.origin===window.location.origin;
  const url=frame.root&&!path?(current?location.href:'/'):current&&location.pathname.startsWith('/site/')?location.href:'/site/'+path;
  if(lastHTML==='compiled'&&frame.binding){
    const document=site.contentDocument;
    if(frame.text){
      const [key,value]=frame.text, win=site.contentWindow;
      win.__lpValues={[key]:value};
      win.dispatchEvent(new win.Event('lp:value'));
      await win.__lpReady;
      return;
    }
    // A plain entry may import CSS without mounting a React component.
    // Install the stylesheet handler only for a live update in this frame.
    // A skipped revision may carry both a stylesheet and an async import.
    // Keep the two completions independent and wait for both before the ack.
    let stylesheet;
    if(frame.patch?.startsWith('/*lp-css*/'))site.contentWindow.__lpStyle=(path,version)=>{
      const old=[...document.querySelectorAll('link[rel=stylesheet]')].find(el=>new URL(el.href).pathname.endsWith('/'+path));
      if(!old){stylesheet=Promise.reject(Error('No stylesheet for '+path));return}
      if(new URL(old.href).searchParams.get('lp')===version)return;
      stylesheet=new Promise((resolve,reject)=>{
        const link=old.cloneNode();
        link.onload=()=>{old.remove();resolve()};
        link.onerror=()=>{link.remove();reject(Error('Failed to update '+path))};
        link.href=old.href.split('?')[0]+'?lp='+version;
        old.after(link);
      });
    };
    const script=document.createElement('script');
    try{
      if(frame.patch&&!document.querySelector('meta[http-equiv="Content-Security-Policy" i]')){
        script.text=frame.patch;
        document.head.append(script);
        await Promise.all([stylesheet,site.contentWindow.__lpReady]);
        return;
      }
      script.src='/site/__lp_value.js?r='+frame.revision;
      await new Promise((resolve,reject)=>{
        script.onload=resolve;
        script.onerror=()=>reject(Error('Failed to update the compiled preview'));
        document.head.append(script);
      });
      await site.contentWindow.__lpReady;
    }finally{script.remove()}
    return;
  }
  if(!lastHTML||(frame.vite&&!frame.hmr)||(frame.hmr&&lastHTML!==true)||(!frame.hmr&&frame.scripts)){
    // On the first edit to a prepared site, navigate only the inner frame.
    // Keep the viewer, diagnostics and control socket alive.
    const loading=!lastHTML&&site.hasAttribute('src');
    site.dataset.path=url;
    await new Promise(resolve=>{
      let pending;
      const done=()=>{
        cancelAnimationFrame(pending);
        site.onload=null;
        resolve();
      };
      const prepared=frame.vite&&!frame.hmr;
      const previous=loading?null:site.contentDocument;
      const isNew=doc=>doc!==previous&&doc.URL!=='about:blank';
      site.onload=()=>{
        const doc=site.contentDocument;
        if(!prepared||!doc||isNew(doc))done();
      };
      if(!loading){
        if(frame.document)site.srcdoc=frame.document;
        else site.src=url;
      }
      if(loading||prepared){
        // A slow image must not block the next edit. After assigning src
        // the old document can stay visible until navigation commits.
        const ready=()=>{
          const doc=site.contentDocument;
          if(!doc)return; // A cross-origin navigation still fires load.
          if(isNew(doc)&&(doc.readyState==='complete'||
            doc.defaultView.performance.getEntriesByType('navigation')[0]?.domContentLoadedEventEnd))done();
          else if(prepared)pending=requestAnimationFrame(ready);
        };
        ready();
      }
    });
    if(viewer||sandbox)observe(site.contentWindow);
    if(frame.vite&&!frame.hmr){
      const win=site.contentWindow;
      // Wait for imports used by the current revision only. A text check
      // does not need every optional library from the prepared catalogue.
      await win.__lpReady;
    }
    // A live Vite server owns all subsequent updates. No DOM diff is needed.
    lastHTML=frame.hmr?true:frame.vite?'compiled':site.contentDocument.cloneNode(true);
    return;
  }
  if(frame.hmr)return;
  const response=await fetch(url);
  if(!response.ok)throw Error('Missing page');
  const html=await response.text();
  if(!html.trim())return;
  const next=new DOMParser().parseFromString(html,'text/html');
  const doc=site.contentDocument;
  const parts=root=>[...root.querySelectorAll('script')].map(s=>s.outerHTML).join('');
  function sync(old,a,b){
    if(!old||old.nodeName!==a.nodeName||a.nodeName!==b.nodeName)return false;
    if(b.nodeType===3&&a.data!==b.data)old.data=b.data;
    if(b.nodeType===1){
      for(const attr of a.attributes)if(!b.hasAttribute(attr.name))old.removeAttribute(attr.name);
      for(const attr of b.attributes)if(a.getAttribute(attr.name)!==attr.value)old.setAttribute(attr.name,attr.value);
    }
    return old.childNodes.length===b.childNodes.length&&a.childNodes.length===b.childNodes.length&&
      [...b.childNodes].every((child,i)=>sync(old.childNodes[i],a.childNodes[i],child));
  }
  const previous=lastHTML;
  lastHTML=next;
  if(previous&&parts(previous)===parts(next)&&parts(doc)===parts(next)&&
      sync(doc.documentElement,previous.documentElement,next.documentElement)){
    for(const link of doc.querySelectorAll('link[rel="stylesheet"]')){
      const url=new URL(link.href);
      url.searchParams.set('revision',frame.revision);
      link.href=url.href;
    }
    return;
  }
  await new Promise(resolve=>{site.onload=resolve;site.src=url;site.removeAttribute('srcdoc')});
  if(viewer||sandbox)observe(site.contentWindow);
}

// Mount the first frame while the socket connects.
let initialReceipt=!sandbox&&first&&display(first);

// Called only in an isolated sandbox context. Wait for the application instead
// of polling the full DOM while the browser is still parsing its scripts.
if(sandbox)globalThis.livepageCheck=(q,patch)=>{
  // Keep settled reads synchronous. The DOM can change between two reads
  // of the same revision, so never cache a selector result.
  if(q&&!patch&&initialReceipt&&!q.steps&&!q.screenshot&&(!q.waitMs||q.expect!=null)&&
      performance.now()>=settleUntil&&attempted!=null&&attempted===mounted){
    const result=livepageInspect(q);
    if(!result.error||q.expect==null||!q.waitMs)return result;
  }
  return checkPage(q,patch);
};
async function checkPage(q,patch){
  const pause=ms=>new Promise(resolve=>setTimeout(resolve,ms));
  if(!initialReceipt&&first){
    // An edit may arrive after the scripts loaded and before the first check.
    // Mount only the latest revision. Never run effects from obsolete code.
    if(patch&&!patch.site){
      first.revision=patch.revision;
      first.css=patch.css??first.css;
      Object.assign(first.changes,patch.changes);
      patch=null;
    }
    initialReceipt=display(first);
    first=null;
  }
  await initialReceipt;
  if(patch)await display(patch);
  if(q==null){
    if(patch)return {revision:mounted};
    // Module evaluation can finish before React or Vue commits its first
    // render. Only a speculative mount waits for the next paint opportunity.
    // Bound the wait for empty apps and throttled animation frames.
    const root=doc().querySelector('#root,#app');
    const stop=performance.now()+400;
    while(root?.isConnected&&!root.hasChildNodes()&&performance.now()<stop)await waitForChange(stop);
    // A reserved iframe can have painted while the previous page was active.
    const painted=doc().defaultView.performance.getEntriesByName('first-contentful-paint','paint').length;
    if(!painted)await Promise.race([new Promise(resolve=>requestAnimationFrame(()=>setTimeout(resolve,0))),pause(100)]);
    else settleUntil=0;
    return {revision:attempted};
  }
  const deadline=performance.now()+10000;
  while(attempted==null&&performance.now()<deadline)await pause(10);
  if(q.steps&&q.base!==attempted)return {...livepageInspect(),started:false,completed:0,ok:false,error:'Revision changed before actions'};
  const stop=performance.now()+(q.waitMs??(q.steps?750:0));
  const actions=q.steps?await controls.run(q.steps,stop):null;
  if(actions?.error)return {...livepageInspect(),...actions};
  if(q.waitMs && q.expect==null && !q.steps)await pause(q.waitMs);
  const settle=Math.min(stop,settleUntil)-performance.now();
  if(q.expect!=null&&settle>0)await pause(Math.ceil(settle));
  let result=livepageInspect(q);
  while(q.expect!=null&&result.error&&performance.now()<stop){
    await waitForChange(stop);
    result=livepageInspect(q);
  }
  if(actions)Object.assign(result,actions);
  if(q.screenshot&&!result.error){
    const root=doc();
    // Allow one frame for an imminent font swap. A remote font can take seconds.
    // Recheck the live bounds after a font swap, without replaying actions.
    if(root.fonts.status==='loading'){
      await Promise.race([root.fonts.ready,pause(16)]);
      result=livepageInspect(q);
      if(actions)Object.assign(result,actions);
      if(result.error)return result;
    }
    // A deferred stylesheet can still be in flight before FontFaceSet
    // knows about it. Capture the current text without polling the network.
    if(root.fonts.status==='loading'||root.querySelector('link[data-lp-font][media="print"]'))result.fontsPending=true;
    const win=root.defaultView;
    if(q.selector){
      const box=result.bounds;
      const frame=win.frameElement?.getBoundingClientRect();
      result.clip={x:box.x+(frame?.x??win.scrollX),y:box.y+(frame?.y??win.scrollY),width:box.width,height:box.height};
    }else{
      result.clip={x:0,y:0,width:document.documentElement.scrollWidth,height:document.documentElement.scrollHeight};
    }
  }
  return result;
}
