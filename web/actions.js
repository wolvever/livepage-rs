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
  function target(key){
    let node;
    if(key.startsWith('@')){
      node=refs.get(key)?.deref();
      if(revision!==mounted||!node?.isConnected||node.ownerDocument!==doc())throw Error('Stale reference. Inspect again');
    }else{
      const nodes=doc().querySelectorAll(key);
      if(nodes.length!==1)throw Error(nodes.length+' matches. Use a unique selector or control ref');
      node=nodes[0];
    }
    if(!node.getClientRects().length||node.matches(':disabled,[aria-disabled=true]')||
       node.ownerDocument.defaultView.getComputedStyle(node).visibility==='hidden')throw Error('Control hidden or disabled');
    return node;
  }
  async function run(steps){
    let completed=0;
    try{
      for(const step of steps){
        if(attempted!==mounted)throw Error('Render failed');
        const el=target(step.click??step.fill);
        if(step.click){
          if(el.matches('input[type=file]'))throw Error('File input is unavailable');
          el.click();
        }else{
          if(!el.matches('textarea,input,select')||el.readOnly||el.matches('input:is([type=password],[type=file],[type=checkbox],[type=radio])'))throw Error('Expected an editable field');
          const win=el.ownerDocument.defaultView;
          const setter=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el),'value').set;
          setter.call(el,step.value);
          for(const name of ['input','change'])el.dispatchEvent(new win.Event(name,{bubbles:true}));
        }
        completed++;
        // Let framework event handlers update controlled inputs and the DOM.
        await new Promise(resolve=>setTimeout(resolve,0));
      }
      return {completed};
    }catch(e){return {completed,ok:false,error:'Step '+(completed+1)+': '+e.message}}
  }
  return {ref,run};
}
