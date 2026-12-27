import {rowLiteral} from './repeated.mjs';
// Resolve syntax ranges only while inspecting. Served builds never contain these markers.
import {parse as jsx} from '@babel/parser';
import {parse as vue} from '@vue/compiler-sfc';
import {parse as html} from '@vue/compiler-dom';
import {createHash} from 'node:crypto';

const isJSX=path=>/\.(?:[jt]sx|js)$/.test(path);

function elements(path, source) {
  const items=[];
  const react=isJSX(path);
  function options(attr){
    const obj=attr.value?.expression;
    if(attr.name?.name!=='option'||obj?.type!=='ObjectExpression')return;
    const extra=[];
    for(const prop of obj.properties){
      if(prop.type!=='ObjectProperty'||prop.computed)return;
      const key=prop.key.name??prop.key.value;
      if(!['lat','lng','address','zoom'].includes(key))extra.push(source.slice(prop.start,prop.end));
      else if(!['NumericLiteral','StringLiteral'].includes(prop.value.type)&&!(prop.value.operator==='-'&&prop.value.argument?.type==='NumericLiteral'))return;
    }
    return {range:[attr.value.start,attr.value.end],extra};
  }
  function walk(node,repeated=false) {
    if(!node||typeof node!=='object') return;
    if(react){
      repeated ||= node.type==='CallExpression' && node.callee?.property?.name==='map';
      if(node.type==='JSXElement' && node.openingElement.name.type==='JSXIdentifier'){
        const {name,attributes}=node.openingElement;
        items.push({start:node.start,end:node.end,tag:name.name,at:name.end,repeated,
          texts:node.children.filter(c=>c.type==='JSXText'&&c.value.trim()).map(c=>[c.start,c.end]),
          attrs:attributes.map(a=>[a.name?.name,a.value?.type==='StringLiteral'?[a.value.start,a.value.end]:null,source.slice(a.start,a.end),options(a)])});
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
          attrs:node.props.map(p=>{
            if(p.type===6)return [p.name,p.value?span(p.value):null,p.loc.source];
            const literal=p.name==='bind'&&p.arg?.isStatic&&!p.modifiers?.length&&
              /^(['"])[^'"\\]*\1$/.test(p.exp?.content?.trim());
            return [p.arg?.isStatic?p.arg.content:null,literal?span(p):null,p.loc.source,null,literal];
          })});
      }
      for(const child of node.children??[])walk(child,repeated);
    }
  }
  if(react)walk(jsx(source,{sourceType:'module',plugins:['typescript','jsx']}).program);
  else if(path.endsWith('.vue'))walk(vue(source,{filename:path}).descriptor.template?.ast);
  else if(/\.html?$/.test(path))walk(html(source,{comments:true}));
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
  const row=repeated&&isJSX(path)?rowLiteral(source,start,target.rendered):null;
  if(row)range.rendered=target.rendered;
  if(!query.field){
    const offset=row?.start??start;
    const lines=source.slice(0,offset).split('\n');
    return {target:range,location:{path,line:lines.length,column:lines.at(-1).length+1,kind:row?'data':'element'},excerpt:source.slice(start,Math.min(end,start+512)),
    byteStart:Buffer.byteLength(source.slice(0,start)),byteEnd:Buffer.byteLength(source.slice(0,end))};
  }
  if(target.base!==query.base||target.hash!==hash||target.tag!==item.tag||target.end!==end)throw Error('Stale source target');

  const {value,field}=query;
  const escape=s=>s.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;').replaceAll('{','&#123;').replaceAll('}','&#125;');
  const replace=(from,to,insert)=>{
    const updated=source.slice(0,from)+insert+source.slice(to);
    if(updated===source)throw Error('No change');
    elements(path,updated);
    return {updated};
  };
  if(query.scope==='one'&&repeated){
    if(!row||field!=='text'||typeof value!=='string')throw Error('No unique literal row. Edit the data source.');
    return replace(row.start,row.end,JSON.stringify(value));
  }
  if((repeated||target.instances>1)&&query.scope!=='all')throw Error('Shared element. Choose scope all or edit the data source.');
  if(field==='delete')return replace(start,end,'');
  if(field==='copy'){
    const node=source.slice(start,end);
    if(/\s(?:id|key)\s*=/.test(node))throw Error('Copy would duplicate an id or key');
    return replace(end,end,node);
  }
  const url=s=>{
    if(typeof s!=='string'||!s.trim()||/[\x00-\x1f\x7f\\]/.test(s)||
       !['http:','https:'].includes(new URL(s,'https://local.invalid/').protocol))throw Error('Unsupported URL');
    return escape(s);
  };
  if(field==='text'){
    if(typeof value!=='string'||texts.length!==1)throw Error('Select one literal text node. Dynamic values require a source edit.');
    const [from,to]=texts[0];
    const old=source.slice(from,to);
    return replace(from,to,old.match(/^\s*/)[0]+escape(value)+old.match(/\s*$/)[0]);
  }
  if(field==='icon'&&item.tag!=='img'){
    if(!/^(svg|i|[A-Z]\w*)$/.test(item.tag))throw Error('Select an icon');
    // Keep presentation and accessibility attributes when replacing an icon.
    const keep=attrs.filter(([name,,raw])=>raw&&/^(className|class|width|height|style|title|aria-label)$/.test(name)).map(a=>a[2]);
    return replace(start,end,'<img alt="" '+[...keep,'src="'+url(value)+'"'].join(' ')+'/>');
  }
  const changes=[];
  function attribute(key,encoded,object=false){
    const found=attrs.filter(([name])=>key===name);
    if(found.length>1||attrs.some(([name])=>!name)||found.some(([,span,,props])=>!span&&!(object&&props)))
      throw Error('Dynamic or ambiguous attribute. Edit the expression in source.');
    const [from,to]=found[0]?.[1]??found[0]?.[3]?.range??[at,at];
    changes.push([from,to,(found.length&&!found[0][4]?'':(found.length?'':' ')+key+'=')+encoded]);
  }
  const src=s=>attribute('src','"'+url(s)+'"');
  if(field==='class'||field==='style'){
    if(typeof value!=='string')throw Error('Expected a class list');
    attribute(isJSX(path)?'className':'class','"'+escape(value)+'"');
  }else if(field==='href'||field==='link'){
    attribute('href','"'+url(value)+'"');
  }else if(field==='src'||field==='icon'||field==='image'&&item.tag==='img'){
    src(value);
  }else if(field==='video'&&item.tag==='video'){
    src(typeof value==='string'?value:value?.src);
    if(value?.poster!=null)attribute('poster','"'+url(value.poster)+'"');
  }else if(field==='map'&&item.tag==='iframe'){
    src(value);
  }else if(field==='map'&&isJSX(path)&&/Map$/.test(item.tag)){
    const {lat,lng,address,zoom=15}=value??{};
    if(!Number.isFinite(lat)||Math.abs(lat)>90||!Number.isFinite(lng)||Math.abs(lng)>180||
      !Number.isFinite(zoom)||zoom<0||zoom>24||typeof address!=='string'||!address.trim())throw Error('Invalid map location');
    const opts=attrs.find(a=>a[0]==='option');
    if(opts&&!opts[3])throw Error('Dynamic map options. Edit the expression in source.');
    const extra=opts?.[3].extra??[];
    attribute('option','{{'+[...extra,JSON.stringify({lat,lng,address,zoom}).slice(1,-1)].join(',')+'}}',true);
  }else throw Error('Unsupported edit for '+item.tag);
  let updated=source;
  for(const [from,to,insert] of changes.sort((a,b)=>b[0]-a[0]))updated=updated.slice(0,from)+insert+updated.slice(to);
  if(updated===source)throw Error('No change');
  elements(path,updated);
  return {updated};
}
