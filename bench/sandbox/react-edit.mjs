// Use a real component in the checkout. Leave the bootstrap and all the
// original children intact. A proof button exercises the new import.
import {parse} from '@babel/parser';

export function componentEdit(source){
  const {body}=parse(source,{sourceType:'module',plugins:['typescript','jsx']}).program;
  let fn=body.find(n=>n.type==='ExportDefaultDeclaration')?.declaration;
  if(fn?.type==='Identifier'){
    const name=fn.name;
    fn=body.find(n=>n.type==='FunctionDeclaration'&&n.id.name===name)??
      body.flatMap(n=>n.declarations??[]).find(d=>d.id.name===name)?.init;
  }
  const outputs=[];
  function collect(node){
    if(!node?.type||/Function|Method|Class/.test(node.type))return;
    if(node.type==='ReturnStatement'){
      const jsx=node.argument;
      if(jsx&&['JSXElement','JSXFragment'].includes(jsx.type))outputs.push(jsx);
      return;
    }
    for(const value of Object.values(node)){
      if(Array.isArray(value))value.forEach(collect);
      else if(value?.type)collect(value);
    }
  }
  if(fn?.body?.type==='BlockStatement')collect(fn.body);
  else if(['JSXElement','JSXFragment'].includes(fn?.body?.type))outputs.push(fn.body);
  if(!outputs.length)throw Error('Expected a component with a JSX return');
  // An early loading or login screen can be the entire offline journey.
  // Cover every JSX return of this function, never a nested component.
  outputs.sort((a,b)=>b.start-a.start);
  const proof='<button id="lp-proof" style={{position:"fixed",zIndex:2147483647,top:0,left:0,background:"white",color:"black"}} onClick={e=>{e.currentTarget.textContent=currentLabel(5)}}>{currentLabel(4)}</button>';
  let code=source;
  for(const jsx of outputs)code=code.slice(0,jsx.start)+'<>\n'+code.slice(jsx.start,jsx.end)+'\n'+proof+'\n</>'+code.slice(jsx.end);
  return path=>"import {label as currentLabel} from "+JSON.stringify(path)+";\n"+code;
}
