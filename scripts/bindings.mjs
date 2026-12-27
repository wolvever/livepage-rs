// Only the prepared preview has live text bindings. Deployment builds always
// consume the unmodified app. Keep the binding inside the framework tree.
import {createHash} from 'node:crypto';
import {relative} from 'node:path';
import {parse as jsx} from '@babel/parser';
import {parse as sfc} from '@vue/compiler-sfc';

const tags=/^(?:a|b|button|div|em|h[1-6]|label|li|p|small|span|strong|td|th)$/;
const runtime={
  react:`import {useSyncExternalStore} from 'react';
    const subscribe=notify=>{addEventListener('lp:value',notify);return ()=>removeEventListener('lp:value',notify)};
    export function LiveText({id,value}) {
      return useSyncExternalStore(subscribe,()=>globalThis.__lpValues?.[id]??value);
    }`,
  vue:`import {shallowRef} from 'vue';
    const values=shallowRef(globalThis.__lpValues);
    addEventListener('lp:value',()=>{values.value=globalThis.__lpValues});
    export function liveText(id,value){return values.value?.[id]??value}`
};

function reactLeaves(node,add){
  if(!node||typeof node.type!=='string')return;
  if(node.type==='JSXElement'&&tags.test(node.openingElement.name.name)&&node.children.length===1){
    const child=node.children[0];
    if(child.type==='JSXText')add(child.start,child.end);
  }
  for(const key in node){
    const value=node[key];
    if(Array.isArray(value))for(const v of value)reactLeaves(v,add);
    else if(value?.type)reactLeaves(value,add);
  }
}

function vueLeaves(node,add){
  if(!node?.children)return;
  if(node.type===1&&tags.test(node.tag))for(const child of node.children){
    if(child.type!==2)continue;
    const {start,end}=child.loc;
    add(start.offset,end.offset);
  }
  for(const child of node.children)vueLeaves(child,add);
}

export function bindings(root,files,project){
  const supported=new Set();
  for(const [name,min] of [['vue',3],['react',18]]){
    try{if(parseInt(project(name+'/package.json').version)>=min)supported.add(name)}catch{}
  }
  return {
    name:'livepage-bindings',enforce:'pre',
    resolveId(id){if(id==='livepage:react'||id==='livepage:vue')return '\0'+id},
    load(id){if(id.startsWith('\0livepage:'))return runtime[id.slice(10)]},
    transform(src,id){
      const vue=id.endsWith('.vue');
      if(!(vue||/\.[jt]sx$/.test(id))||!supported.has(vue?'vue':'react')||src.length>131072
        ||src.includes('__LpText')||src.includes('@jsxImportSource')||src.includes('v-pre'))return;
      const name=relative(root,id).replaceAll('\\','/');
      if(files[name]!==src)return;
      const changes=[];
      const add=(start,end)=>{
        const text=src.slice(start,end).trim();
        if(!text||text.length>512||/[<>&{}"'\\\r\n]/.test(text)||changes.length>=128)return;
        const key='lp-'+createHash('sha256').update(name+'\0'+src.slice(0,start)+'\0'+src.slice(end)).digest('hex').slice(0,32);
        const value=JSON.stringify(text);
        const replacement=vue?'{{ __LpText("'+key+'", '+value+') }}':'<__LpText id="'+key+'" value={'+value+'} />';
        changes.push({start,end,code:src.slice(start,end).replace(text,()=>replacement)});
      };
      try{
        if(vue){
          const {descriptor,errors}=sfc(src,{filename:name});
          if(errors.length||descriptor.template?.lang||descriptor.scriptSetup?.src||descriptor.script?.src)return;
          if(!descriptor.scriptSetup&&(!descriptor.script||descriptor.script.lang))return;
          vueLeaves(descriptor.template?.ast,add);
          const at=descriptor.scriptSetup?.loc.start.offset??src.length;
          const code="\nimport {liveText as __LpText} from 'livepage:vue';\n";
          if(changes.length)changes.push({start:at,end:at,code:descriptor.scriptSetup?code:'<script setup>'+code+'</script>'});
        }else{
          reactLeaves(jsx(src,{sourceType:'module',plugins:['jsx','typescript']}),add);
          if(changes.length)src+="\nimport {LiveText as __LpText} from 'livepage:react';";
        }
      }catch{return}
      if(!changes.length)return;
      for(const {start,end,code} of changes.sort((a,b)=>b.start-a.start))src=src.slice(0,start)+code+src.slice(end);
      return {code:src,map:null};
    }
  };
}
