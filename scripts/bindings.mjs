// Only the prepared preview has live bindings. Deployment builds always
// consume the unmodified app. Keep the binding inside the framework tree.
import {catalog} from './precompile.mjs';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {relative} from 'node:path';

// These synchronous hooks use LivePage's parsers only for eligible modules.
const require=createRequire(import.meta.url);
let babel;
const jsx=(src,options)=>(babel??=require('@babel/parser')).parse(src,options);
// Vite normally loads this compiler during configuration. Reuse it only
// when its version matches ours. Never load a second project dependency.
function vueCompiler(root){
  try{
    const path=require.resolve('vue/compiler-sfc',{paths:[root]});
    const loaded=require.cache[path]?.exports;
    if(loaded?.version===require('@vue/compiler-sfc/package.json').version)return loaded;
  }catch{}
  return require('@vue/compiler-sfc');
}

const tags=/^(?:a|b|button|div|em|h[1-6]|label|li|p|small|span|strong|td|th)$/;
const runtime={
  react:`import * as React from 'react';
    import * as jsx from 'react/jsx-runtime';
    const {useSyncExternalStore}=React;
    // Only sandbox Chrome warms installed browser libraries. User components
    // and non-sandbox previews always load on demand.
    globalThis.__lpWarm=()=>Promise.allSettled(['lucide-react','streamdown','date-fns']
      .filter(id=>Object.hasOwn(optional,id)).map(id=>optional[id]()));
    const load=async change=>{
      const loaded=globalThis.__lpVersion===change.version?[]:await Promise.all(Object.keys(change.imports).map(async id=>{
        const mod=await optional[id]();
        for(const name of change.imports[id])
          if(!Object.hasOwn(mod,name))throw Error(id+' has no export '+name);
        return [id,mod];
      }));
      if(change!==globalThis.__lpEdit)return;
      let style=document.querySelector('style[data-lp-edit]');
      if(!style){
        style=document.createElement('style');
        style.dataset.lpEdit='';
        document.head.append(style);
      }
      if(style.textContent!==change.css)style.textContent=change.css;
      if(globalThis.__lpVersion!==change.version){
        globalThis.__lpVersion=change.version;
        const modules=Object.fromEntries(loaded);
        globalThis.__lpComponents={[change.key]:lookup=>change.factory(id=>{
          if(!Object.hasOwn(modules,id))return lookup(id);
          const exports=Object.create(modules[id]);
          Object.defineProperty(exports,'__esModule',{value:true});
          return exports;
        }),family:change.family};
        dispatchEvent(new Event('lp:value'));
      }
    };
    globalThis.__lpApply=()=>globalThis.__lpReady=load(globalThis.__lpEdit);
    if(globalThis.__lpEdit)globalThis.__lpApply();
    // An entry owns the document. Never run both bootstraps in one realm.
    export function start(key,imports,env){
      const patch=globalThis.__lpEntry;
      if(!patch||patch.key!==key)return false;
      const deps=imports();
      patch.run(id=>id==='react'?React:id==='react/jsx-runtime'?jsx:deps[id],env);
      return true;
    }
    export function component(key,original,imports){
      let current=original,version;
      // Keep a stable owner for compatible state/ref hooks. A different
      // signature mounts just the new component, leaving its parent intact.
      function Family({render,props}){return render(props)}
      const snapshot=()=>{
        const load=globalThis.__lpComponents?.[key];
        if(load&&load!==version){
          const deps=imports();
          current=load(id=>id==='react'?React:id==='react/jsx-runtime'?jsx:
            Object.hasOwn(prepared,id)?{__esModule:true,...prepared[id],...deps[id]}:deps[id]);
          version=load;
        }
        return current;
      };
      // Hydrate against the original server markup. React reads the edited
      // snapshot after it attaches the existing DOM nodes.
      const serverSnapshot=()=>original;
      return function LiveComponent(props){
        const render=useSyncExternalStore(subscribe,snapshot,serverSnapshot);
        const key=render===original?'base':globalThis.__lpComponents?.family;
        return key&&!render.defaultProps&&!render.contextTypes
          ?React.createElement(Family,{key,render,props})
          :React.createElement(render,props);
      }
    }
    // One browser listener per runtime, independent of the number of leaves.
    const listeners=new Set();
    addEventListener('lp:value',()=>{for(const notify of [...listeners])notify()});
    const subscribe=notify=>{listeners.add(notify);return ()=>listeners.delete(notify)};
    export function LiveText({id,value}) {
      return useSyncExternalStore(subscribe,()=>globalThis.__lpValues?.[id]??value,()=>value);
    }`,
  vue:`import {shallowRef,h} from 'vue';
    import * as Vue from 'vue';
    const edits=shallowRef(globalThis.__lpVue);
    addEventListener('lp:value',()=>{edits.value=globalThis.__lpVue});
    export function component(key,original,imports){
      let last,current=original;
      return {name:original.name||original.__name,inheritAttrs:false,
        setup(_,ctx){return ()=>{
          const load=edits.value?.[key];
          if(load&&last!==load){
            const deps=imports();
            current=load(id=>id==='vue'?Vue:deps[id]);
            // Reuse the project's scoped selectors and compiled CSS module map.
            for(const k of ['__scopeId','__cssModules'])if(original[k])current[k]=original[k];
            last=load;
          }
          return h(current,ctx.attrs,ctx.slots);
        }}
      };
    }
    const values=shallowRef(globalThis.__lpValues);
    addEventListener('lp:value',()=>{values.value=globalThis.__lpValues});
    export function liveText(id,value){return values.value?.[id]??value}`
};

// Keep the requested named exports in the preview's own Vite graph. Vite
// resolves and tree-shakes these imports. No extra requests on a hot edit.
function prepareImports(files){
  const entries=JSON.parse(files['package.json']??'{}').livepage?.imports??{};
  const imports=[],registry=[];
  for(const [id,names] of Object.entries(entries)){
    if(!/^(?:@[\w.-]+\/)?[\w.-]+(?:\/[\w.-]+)*$/.test(id)||id.split('/').some(p=>p.startsWith('.'))||
        !Array.isArray(names)||names.some(n=>typeof n!=='string'||!/^[$A-Z_a-z][$\w]*$/.test(n)))
      throw Error('Use package names and arrays of exported names in livepage.imports');
    const fields=[],source=JSON.stringify(id);
    for(const name of new Set(names)){
      const alias='binding'+imports.length;
      imports.push('import {'+name+' as '+alias+'} from '+source+';');
      fields.push('['+JSON.stringify(name)+']:'+alias);
    }
    registry.push('['+source+']:{'+fields.join(',')+'}');
  }
  return imports.join('\n')+'\nconst prepared={'+registry.join(',')+'};\n';
}

function reactLeaves(node,add,used){
  if(!node||typeof node.type!=='string')return;
  if(node.type==='ImportDeclaration')return;
  if(node.type.startsWith('TS'))return reactLeaves(node.expression,add,used);
  if(node.type==='Identifier'||node.type==='JSXIdentifier')used.add(node.name);
  if(node.type==='JSXElement'&&tags.test(node.openingElement.name.name)&&node.children.length===1){
    const child=node.children[0];
    if(child.type==='JSXText')add(child.start,child.end);
  }
  for(const key in node){
    const value=node[key];
    if(Array.isArray(value))for(const v of value)reactLeaves(v,add,used);
    else if(value?.type)reactLeaves(value,add,used);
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

// Vite must resolve these expressions in the original module. Keep lazy
// factories for static specifiers, never close over component locals.
function factories(tree,src,name){
  if(!/import\s*[.(]/.test(src))return [];
  const refs=new Map();
  const literal=v=>['StringLiteral','BooleanLiteral','NumericLiteral'].includes(v?.type);
  const options=v=>v?.type==='ObjectExpression'&&v.properties.every(p=>
    p.type==='ObjectProperty'&&!p.computed&&literal(p.value));
  const url=n=>n?.type==='NewExpression'&&n.callee.name==='URL'&&n.arguments.length===2&&
    n.arguments[0].type==='StringLiteral'&&n.arguments[0].value.startsWith('.')&&
    src.slice(n.arguments[1].start,n.arguments[1].end)==='import.meta.url';
  function visit(n){
    if(!n?.type)return;
    const [arg,opts,...rest]=n.arguments??[];
    const call=n.type==='CallExpression'&&(n.callee.type==='Import'||
        src.slice(n.callee.start,n.callee.end)==='import.meta.glob')&&arg?.type==='StringLiteral';
    const worker=n.type==='NewExpression'&&n.callee.name==='Worker'&&url(arg);
    if(url(n)||(call||worker)&&!rest.length&&(!opts||options(opts))){
      const expr=src.slice(n.start,n.end);
      const id='lp-ref-'+createHash('sha256').update(name+'\0'+expr).digest('hex').slice(0,32);
      refs.set(id,JSON.stringify(id)+':()=>('+expr+')');
      return;
    }
    for(const v of Object.values(n)){
      if(Array.isArray(v))v.forEach(visit);
      else if(v?.type)visit(v);
    }
  }
  visit(tree);
  return [...refs.values()];
}

// Keep static imports in the original Vite graph. Only an unexported
// bootstrap can be replaced without invalidating its importers.
function entryBoundary(body,src,name,changes,used,namespace){
  const first=body.find(n=>n.type!=='ImportDeclaration');
  if(!first||!body.some(n=>n.type==='ImportDeclaration'&&n.source.value==='react-dom/client')||
      body.some(n=>n.type.startsWith('Export')||n.type==='ImportDeclaration'&&n.start>first.start)||
      /\b(?:await|__LpStart|__lpEntry)\b/.test(src))return;
  const deps=new Map();
  for(const n of body){
    if(n===first)break;
    if(n.importKind==='type')continue;
    const id=n.source.value;
    if(id==='react'||id==='react/jsx-runtime')continue;
    if(deps.has(id))return;
    const fields=[];
    let ns;
    for(const spec of n.specifiers){
      if(spec.importKind==='type'||!used.has(spec.local.name))continue;
      if(spec.type==='ImportNamespaceSpecifier'){
        const members=namespace?.name===name&&Object.hasOwn(namespace.members,id)&&namespace.members[id];
        if(!members)ns=spec.local.name;
        else for(const [member,access] of Object.entries(members)){
          const key=JSON.stringify(member),ref=spec.local.name+'['+key+']';
          // Let Vite handle the original receiver. A getter returning the
          // function alone would call it on the smaller object instead.
          fields.push(access==='Call'?'['+key+'](){return '+ref+'(...arguments)}':
            'get ['+key+'](){return '+ref+'}');
        }
        continue;
      }
      const prop=spec.imported?.name??spec.imported?.value??'default';
      // SWC reads properties on each use. Preserve mutable ESM exports.
      fields.push('get ['+JSON.stringify(prop)+'](){return '+spec.local.name+'}');
    }
    deps.set(id,ns??'{__esModule:true,'+fields.join(',')+'}');
  }
  const key='lp-entry-'+createHash('sha256').update(name+'\0'+src).digest('hex').slice(0,32);
  const refs=Array.from(deps,([id,value])=>'['+JSON.stringify(id)+']:'+value);
  changes.push({start:first.start,end:first.start,code:"\nimport {start as __LpStart} from 'livepage:react';\n"+
    'if(!__LpStart("'+key+'",()=>({'+refs.join(',')+'}),import.meta.env)){\n'});
  changes.push({start:src.length,end:src.length,code:'\n}'});
}

// Retain project imports so the replacement shares the original React.
function boundary(body,src,name,changes,used){
  const exported=body.find(n=>n.type==='ExportDefaultDeclaration');
  if(!exported||body.some(n=>n.type==='ExportAllDeclaration'||n.type==='ExportNamedDeclaration'&&
    n.exportKind!=='type'&& !['FunctionDeclaration','TSTypeAliasDeclaration','TSInterfaceDeclaration'].includes(n.declaration?.type)))return;
  const decl=exported.declaration;
  const fn=decl.type==='FunctionDeclaration';
  const local=fn?decl.id?.name:decl.type==='Identifier'?decl.name:null;
  if(!local||!(/^[A-Z]/.test(local))||decl.async||decl.generator)return;
  if(!fn&&!body.some(n=>n.type==='FunctionDeclaration'&&n.id?.name===local&&!n.async&&!n.generator||
    n.type==='VariableDeclaration'&&n.declarations.some(d=>
      d.id.name===local&&['ArrowFunctionExpression','FunctionExpression'].includes(d.init?.type)&&!d.init.async&&!d.init.generator)))return;
  const deps=new Map();
  for(const n of body){
    if(n.type!=='ImportDeclaration'||n.importKind==='type')continue;
    const id=n.source.value;
    if(id==='react'||id==='react/jsx-runtime')continue;
    const fields=deps.get(id)??[];
    for(const spec of n.specifiers){
      // Do not turn erased type imports or unused bindings into live imports.
      if(spec.importKind==='type'||!used.has(spec.local.name))continue;
      if(spec.type==='ImportNamespaceSpecifier')return;
      const prop=spec.imported?.name??spec.imported?.value??'default';
      fields.push('['+JSON.stringify(prop)+']:'+spec.local.name);
    }
    deps.set(id,fields);
  }
  const key='lp-module-'+createHash('sha256').update(name+'\0'+src).digest('hex').slice(0,32);
  const refs=Array.from(deps,([id,f])=>'['+JSON.stringify(id)+']:{__esModule:true,'+f.join(',')+'}');
  refs.push(...factories({type:'Program',body},src,name));
  changes.push({start:exported.start,end:fn?decl.start:exported.end,code:''});
  changes.push({start:src.length,end:src.length,code:"\nimport {component as __LpComponent} from 'livepage:react';\n"+
    'export default __LpComponent("'+key+'",'+local+',()=>({'+refs.join(',')+'}));'});
}

export function bindings(root,files,project,automatic=true,namespace){
  const imports=automatic?catalog(root,files):null;
  function supported(name,min){
    try{return parseInt(project(name+'/package.json').version)>=min}catch{return false}
  }
  const react=supported('react',18);
  let vueEnabled,compiler;
  // Keep the source markers only for React previews with global styles.
  const globalStyles=imports&&react&&Object.keys(files).some(
    path=>path.startsWith('src/')&&path.endsWith('.css')&&!path.endsWith('.module.css'));
  function transform(src,id){
    const vue=id.endsWith('.vue');
    const enabled=vue?(vueEnabled??=supported('vue',3)):react&&/\.[jt]sx$/.test(id);
    if(!enabled||src.length>131072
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
        const {descriptor,errors}=(compiler??=vueCompiler(root)).parse(src,{filename:name});
        if(errors.length||descriptor.template?.lang||descriptor.scriptSetup?.src||descriptor.script?.src)return;
        if(!descriptor.scriptSetup&&(!descriptor.script||descriptor.script.lang))return;
        vueLeaves(descriptor.template?.ast,add);
        const at=descriptor.scriptSetup?.loc.start.offset??src.length;
        const code="\nimport {liveText as __LpText} from 'livepage:vue';\n";
        if(changes.length)changes.push({start:at,end:at,code:descriptor.scriptSetup?code:'<script setup>'+code+'</script>'});
      }else{
        const parsed=jsx(src,{sourceType:'module',plugins:['jsx','typescript']});
        const used=new Set();
        reactLeaves(parsed,add,used);
        if(!src.includes('__LpComponent'))boundary(parsed.program.body,src,name,changes,used);
        if(imports&&files['index.html']?.includes(name))entryBoundary(parsed.program.body,src,name,changes,used,namespace);
        if(changes.length)src+="\nimport {LiveText as __LpText} from 'livepage:react';";
      }
    }catch{return}
    if(!changes.length)return;
    for(const {start,end,code} of changes.sort((a,b)=>b.start-a.start))src=src.slice(0,start)+code+src.slice(end);
    return {code:src,map:null};
  }
  // The optional catalogue can split the initial page into many common
  // chunks. Group the static entry graph only. Never follow dynamic imports.
  let initial;
  return {
    name:'livepage-bindings',enforce:'pre',api:imports,
    // Only prepared previews run in the modern viewer. Preserve explicit
    // project settings and leave deployment builds alone.
    config({build={},environments}){
      if(react&&imports?.large&&!environments&&!build.lib&&!build.ssr&&
         [build.rollupOptions,build.rolldownOptions].every(o=>!o?.input&&!o?.output)&&
         supported('vite',8)&&/^8\.[34]\./.test(project('vite/package.json').version)&&
         files['index.html']&&Object.keys(files).filter(p=>p.endsWith('.html')).length===1)
        initial=new Set();
      return {build:{
        ...(initial?{rolldownOptions:{output:{codeSplitting:{
          // Parse the heavy math, markdown and telemetry subgraphs in
          // parallel. Rolldown keeps their dependencies together. A raw
          // size split can break initialization order across chunks.
          groups:[
            ...['katex','streamdown','@sentry'].map((pkg,i)=>({
              name:'lp-vendor-'+i,priority:3-i,
              test:id=>initial.has(id)&&id.includes('/node_modules/'+pkg+'/')
            })),
            {name:'lp-start',test:id=>initial.has(id)}
          ]
        }}}}:{}),
        ...(globalStyles&&build.cssMinify==null?{cssMinify:false}:{}),
        ...(build.target==null?{target:'es2022'}:{}),
        ...(build.modulePreload==null?{modulePreload:{polyfill:false}}:{})
      }};
    },
    configResolved(config){if(react)imports?.configure(config)},
    buildEnd(error){
      if(error||!initial||!this.meta.rolldownVersion)return;
      const pending=[...this.getModuleIds()].filter(id=>id.endsWith('/index.html'));
      if(pending.length!==1)return;
      for(const id of pending){
        if(initial.has(id))continue;
        const info=this.getModuleInfo(id);
        if(!info||info.isExternal)continue;
        initial.add(id);
        for(const child of info.importedIds)pending.push(child);
      }
    },
    generateBundle(){imports?.emit(this)},
    transform(code,id){
      if(!globalStyles||!id.endsWith('.css')||id.endsWith('.module.css'))return;
      const name=relative(root,id).replaceAll('\\','/');
      if(!name.startsWith('src/')||files[name]!==code||code.length>131072||/@(?:import|charset|tailwind|apply|layer)|url\(/i.test(code))return;
      const mark='/*lp-'+createHash('sha256').update(name).digest('hex')+'*/';
      return {code:mark+'\n'+code+'\n'+mark,map:null};
    },
    resolveId(id){if(id==='livepage:react'||id==='livepage:vue')return '\0'+id},
    load(id){
      if(id==='\0livepage:react'){
        const source=prepareImports(files)+runtime.react;
        return imports?imports.code(this).then(code=>code+source):'const optional={};'+source;
      }
      if(id==='\0livepage:vue')return runtime.vue;
      // A project's React compiler may also run in the first transform
      // phase. Match immutable snapshot bytes before it rewrites the JSX.
      if(!/\.(vue|[jt]sx?)$/.test(id))return;
      const src=files[relative(root,id).replaceAll('\\','/')];
      if(typeof src==='string')return transform(src,id);
    }
  };
}

// Run after the project's SFC compiler. Retain only the names the compiled
// component already imports. The preview and the replacement share Vue.
export function vueComponents(root,files){
  let compiler;
  return {name:'livepage-vue-components',transform(code,id){
    if(!id.endsWith('.vue'))return;
    const name=relative(root,id).replaceAll('\\','/');
    const src=files[name];
    if(!src||src.length>131072||!src.includes('<script setup')||
        /<script(?! setup)|define(?:Props|Expose|Options|Emits|Slots|Model)|__LpVue/.test(src))return;
    const {parse,compileScript,babelParse}=compiler??=vueCompiler(root);
    let body;
    try{body=babelParse(code,{sourceType:'module',plugins:['typescript']}).program.body}catch{return}
    const out=body.find(n=>n.type==='ExportDefaultDeclaration');
    if(!out||out.declaration.type.endsWith('Declaration'))return;
    // A TS SFC may put its entire script in a sibling virtual module.
    // Read the source bindings, then let Vite resolve those exact imports.
    let imports,bound;
    try{
      const {descriptor}=parse(src,{filename:name});
      if(!descriptor.scriptSetup||descriptor.scriptSetup.src||descriptor.template?.lang)return;
      imports=compileScript(descriptor,{id:'livepage'}).imports;
      const body=descriptor.scriptSetup.content;
      bound=/import\s*[.(]/.test(body)?factories(babelParse(body,{sourceType:'module',plugins:['typescript']}).program,body,name):[];
    }catch{return}
    const deps=new Map(),declarations=[];
    for(const binding of Object.values(imports)){
      const {source,imported,isType}=binding;
      if(source==='vue'||isType)continue;
      if(imported==='*'||!/^[$\w]+$/.test(imported))return;
      const ref='__LpVueImport'+declarations.length;
      declarations.push('import {'+imported+' as '+ref+'} from '+JSON.stringify(source)+';');
      const fields=deps.get(source)??[];
      fields.push('['+JSON.stringify(imported)+']:'+ref);
      deps.set(source,fields);
    }
    const refs=Array.from(deps,([id,fields])=>'['+JSON.stringify(id)+']:{__esModule:true,'+fields.join(',')+'}');
    refs.push(...bound);
    const key='lp-vue-'+createHash('sha256').update(name+'\0'+src).digest('hex').slice(0,32);
    const decl=out.declaration;
    return {code:code.slice(0,decl.start)+'__LpVue("'+key+'",'+code.slice(decl.start,decl.end)+
      ',()=>({'+refs.join(',')+'}))'+code.slice(decl.end)+
      "\nimport {component as __LpVue} from 'livepage:vue';"+declarations.join(''),map:null};
  }};
}
