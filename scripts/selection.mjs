// Resolve syntax ranges only while inspecting. Served builds never contain these markers.
import {parse as jsx} from '@babel/parser';
import {parse as vue} from '@vue/compiler-sfc';
import {parse as html} from '@vue/compiler-dom';
import {createHash} from 'node:crypto';

function elements(path, source) {
  const items=[];
  const react=/\.[jt]sx$/.test(path);
  function walk(node,repeated=false) {
    if(!node||typeof node!=='object') return;
    if(react){
      repeated ||= node.type==='CallExpression' && node.callee?.property?.name==='map';
      if(node.type==='JSXElement' && /^[a-z]/.test(node.openingElement.name.name??'')){
        const {name,attributes}=node.openingElement;
        items.push({start:node.start,end:node.end,tag:name.name,at:name.end,repeated,
          texts:node.children.filter(c=>c.type==='JSXText'&&c.value.trim()).map(c=>[c.start,c.end]),
          attrs:attributes.map(a=>[a.name?.name,a.value?.type==='StringLiteral'?[a.value.start,a.value.end]:null])});
      }
      for (const value of Object.values(node)) {
        if(Array.isArray(value)) for(const v of value) walk(v,repeated);
        else if(value?.type) walk(value,repeated);
      }
    }else{
      if(node.type===1){
        repeated ||= node.props.some(p=>p.type===7&&p.name==='for');
        const span=c=>[c.loc.start.offset,c.loc.end.offset];
        const [start,end]=span(node);
        if(node.tagType===0)items.push({start,end,tag:node.tag,at:start+1+node.tag.length,repeated,
          texts:node.children.filter(c=>c.type===2&&c.content.trim()).map(span),
          attrs:node.props.map(p=>p.type===6?[p.name,p.value?span(p.value):null]:[p.arg?.content,null])});
      }
      for(const child of node.children??[])walk(child,repeated);
    }
  }
  if(react)walk(jsx(source,{sourceType:'module',plugins:['typescript','jsx']}).program);
  else if(path.endsWith('.vue'))walk(vue(source,{filename:path}).descriptor.template?.ast);
  else if(path.endsWith('.html'))walk(html(source,{comments:true}));
  return items;
}

export function mark(files){
  const output={};
  for(const [path,source] of Object.entries(files)){
    let text=source;
    for(const {at,start,tag} of elements(path,source).reverse()){
      // Marking a script changes its signature and forces an unnecessary reload.
      if(tag.toLowerCase()==='script')continue;
      text=text.slice(0,at)+' data-lp-source="'+path+'#'+start+'"'+text.slice(at);
    }
    if(text!==source)output[path]=text;
  }
  return output;
}

export function select({path,source,query}){
  const {target={},index,tag}=query;
  const items=elements(path,source).filter(n=>!tag||n.tag===tag);
  const item=target.start!=null?items.find(n=>n.start===target.start):items[index??0];
  if(!item)throw Error('No matching element');
  if(target.start==null && index==null && items.length!==1)throw Error('Ambiguous element');
  const {start,end,at,repeated,attrs,texts}=item;
  const hash=createHash('sha256').update(source).digest('hex');
  const range={path,start,end,hash,tag:item.tag,repeated,base:query.base};
  if(!query.field)return {target:range,excerpt:source.slice(start,Math.min(end,start+512)),
    byteStart:Buffer.byteLength(source.slice(0,start)),byteEnd:Buffer.byteLength(source.slice(0,end))};
  if(target.base!==query.base||target.hash!==hash||target.tag!==item.tag||target.end!==end)throw Error('Stale source target');
  if((item.repeated||target.instances>1)&&query.scope!=='all')throw Error('Shared element. Choose scope all or edit the data source.');
  const {value,field}=query;
  if(!['text','class','href','src'].includes(field)||typeof value!=='string')throw Error('Unsupported edit');
  if((field==='href'||field==='src')&&/^\s*(javascript|vbscript|data):/i.test(value))throw Error('Unsupported URL');
  const escape=s=>s.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;').replaceAll('{','&#123;').replaceAll('}','&#125;');
  let from,to,insert;
  if(field==='text'){
    if(texts.length!==1)throw Error('Select one literal text node. Dynamic values require a source edit.');
    [from,to]=texts[0];
    const old=source.slice(from,to);
    insert=old.match(/^\s*/)[0]+escape(value)+old.match(/\s*$/)[0];
  }else{
    const key=field==='class'&&path.endsWith('x')?'className':field;
    const found=attrs.filter(([name])=>key===name);
    if(found.length>1||attrs.some(([name])=>!name)||found.some(([,span])=>!span))
      throw Error('Dynamic or ambiguous attribute. Edit the expression in source.');
    [from,to]=found[0]?.[1]??[at,at];
    insert=(found.length?'':' '+key+'=')+'"'+escape(value)+'"';
  }
  const updated=source.slice(0,from)+insert+source.slice(to);
  if(updated===source)throw Error('No change');
  elements(path,updated);
  return {updated};
}
