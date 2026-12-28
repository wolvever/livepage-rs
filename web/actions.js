// References belong to one DOM node at one displayed revision. No page scripts
// or selectors are evaluated as JavaScript. A stale reference must never retarget.
function sandboxControls(){
  const ids=new WeakMap(),refs=new Map();
  const session=crypto.randomUUID().slice(0,8);
  let serial=0,revision;
  function ref(node){
    if(revision!==mounted){
      revision=mounted;
      refs.clear();
    }
    let id=ids.get(node);
    if(!refs.has(id)){
      if(refs.size>=160)refs.delete(refs.keys().next().value);
      id='@'+session+'-'+(++serial);
      ids.set(node,id);
      refs.set(id,new WeakRef(node));
    }
    return id;
  }
  function target(key,waiting){
    let node;
    if(key.startsWith('@')){
      node=refs.get(key)?.deref();
      if(revision!==mounted||!node?.isConnected||node.ownerDocument!==doc())throw Error('Stale reference. Inspect again');
    }else{
      const nodes=appMatches(doc(),key);
      if(!nodes.length&&waiting)return;
      if(nodes.length!==1)throw Error(nodes.length+' matches. Use a unique selector or control ref');
      node=nodes[0];
    }
    if(!rendered(node)||node.matches(':disabled,[aria-disabled=true]')){
      if(waiting)return;
      throw Error('Control hidden or disabled');
    }
    node.scrollIntoView({block:'nearest',inline:'nearest',behavior:'instant'});
    const rect=node.getBoundingClientRect();
    const hit=node.ownerDocument.elementFromPoint(rect.x+rect.width/2,rect.y+rect.height/2);
    if(!hit||!node.contains(hit)){
      if(waiting)return;
      throw Error('Control covered or outside viewport. Inspect the current layout');
    }
    return node;
  }
  async function run(steps,deadline){
    const base=mounted;
    let completed=0,started=false;
    try{
      for(const step of steps){
        // Wait only before dispatch. Neither completed steps nor event delivery
        // are retried. Invalid selectors, stale refs and ambiguity fail at once.
        let el;
        while(!el){
          if(attempted!==base||mounted!==base)throw Error('Page changed during actions');
          el=target(step.click??step.fill,performance.now()<deadline);
          if(!el)await waitForChange(deadline);
        }
        if(step.click){
          if(el.matches('input[type=file]'))throw Error('File input is unavailable');
          started=true;
          el.click();
        }else{
          if(!el.matches('textarea,input,select')||el.readOnly||el.matches('input:is([type=password],[type=file],[type=checkbox],[type=radio])'))throw Error('Expected an editable field');
          const win=el.ownerDocument.defaultView;
          const setter=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el),'value').set;
          started=true;
          setter.call(el,step.value);
          for(const name of ['input','change'])el.dispatchEvent(new win.Event(name,{bubbles:true}));
        }
        completed++;
        // Let framework event handlers update controlled inputs and the DOM.
        if(globalThis.scheduler?.yield)await scheduler.yield();
        else await new Promise(resolve=>setTimeout(resolve,0));
      }
      return {started,completed};
    }catch(e){return {started,completed,ok:false,error:'Step '+(completed+1)+': '+e.message}}
  }
  return {ref,run};
}
