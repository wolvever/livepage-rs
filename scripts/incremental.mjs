// A single private snapshot is owned by one serial build worker. Only that
// worker changes it. Never watch the user's checkout or write dist here.
import {dirname,resolve} from 'node:path';
import {statSync,utimesSync,realpathSync} from 'node:fs';
import {createRequire} from 'node:module';

const adapters=new Set(['vite:vue','vite:react-babel','vite:react-refresh-fbm',
  'vite:react-refresh','vite:react:refresh-wrapper','vite:react:config-post','vite:react-virtual-preamble']);
const configured=value=>Array.isArray(value)?value.length!==0:!!value;

// Accept only methods whose sole branch operates on their arguments and
// string literals. No closures, watch-mode reads or extra lifecycle hooks.
const literal=node=>node?.type==='Literal'&&typeof node.value==='string';
const member=(node,param,key)=>node?.type==='MemberExpression'&&!node.computed&&
  node.object.type==='Identifier'&&node.object.name===param&&node.property.name===key;
const call=(node,param,key,count)=>node?.type==='CallExpression'&&member(node.callee,param,key)&&
  node.arguments.length===count&&node.arguments.every(literal);
function pureMethod(method,key){
  if(!method?.method||method.computed||method.key.name!==key)return false;
  const {params,body,async,generator}=method.value;
  if(async||generator||params.some(p=>p.type!=='Identifier')||body.body.length!==1)return false;
  const [branch]=body.body;
  if(branch.type!=='IfStatement'||branch.alternate)return false;
  const {test,consequent}=branch, [a,b]=params.map(p=>p.name);
  if(key==='transform')return params.length===2&&call(test,b,'endsWith',1)&&
    consequent.type==='ReturnStatement'&&call(consequent.argument,a,'replace',2);
  if(params.length!==1||test.type!=='BinaryExpression'||test.operator!=='==='||!literal(test.right))return false;
  if(key==='Declaration'){
    const expr=consequent.expression;
    return member(test.left,a,'value')&&expr?.type==='AssignmentExpression'&&expr.operator==='='&&
      member(expr.left,a,'value')&&literal(expr.right);
  }
  return test.left.type==='Identifier'&&test.left.name===a&&consequent.type==='ReturnStatement'&&literal(consequent.argument);
}
function staticHooks(vite,tool){
  try{
    return Object.getPrototypeOf(tool)===Object.prototype&&Reflect.ownKeys(tool).every(key=>{
      if(key==='name')return typeof Object.getOwnPropertyDescriptor(tool,key).value==='string';
      if(!['resolveId','load','transform'].includes(key))return false;
      const fn=Object.getOwnPropertyDescriptor(tool,key).value;
      const method=vite.parseAst('({'+Function.prototype.toString.call(fn)+'})').body[0].expression.properties[0];
      return pureMethod(method,key);
    });
  }catch{return false}
}

// Only static PostCSS declarations and Tailwind 3 with its stock utilities
// qualify. A change in generated utilities needs a clean process because
// Tailwind retains old rules in the same process after class removals.
const plain={accepts:()=>true};
function stylePolicy(vite,root,files){
  if(files['package.json']?.includes('postcss')){
    try{if(Object.hasOwn(JSON.parse(files['package.json']),'postcss'))return}catch{return}
  }
  const configs=Object.keys(files).filter(name=>/^(?:(?:postcss|tailwind)\.config\.|\.postcssrc)/.test(name));
  if(!configs.length)return plain;
  if(configs.length!==1||!/^postcss\.config\.m?js$/.test(configs[0]))return;
  try{
    const body=vite.parseAst(files[configs[0]]).body;
    const exported=body.at(-1);
    if(exported.type!=='ExportDefaultDeclaration')return;
    const prop=(node,key)=>node?.type==='ObjectExpression'&&node.properties.length===1&&
      !node.properties[0].computed&&node.properties[0].key?.name===key&&node.properties[0].value;
    const list=prop(exported.declaration,'plugins');
    if(list.type!=='ArrayExpression'||list.elements.length!==1)return;
    const [tool]=list.elements;
    if(body.length===1&&tool.type==='ObjectExpression'&&tool.properties.length===2&&
      tool.properties.some(p=>!p.computed&&p.key?.name==='postcssPlugin'&&literal(p.value))&&
      tool.properties.some(p=>pureMethod(p,'Declaration')))return plain;
    const [imp]=body;
    if(body.length!==2||imp.type!=='ImportDeclaration'||imp.source.value!=='tailwindcss'||
      imp.specifiers.length!==1||imp.specifiers[0].type!=='ImportDefaultSpecifier'||
      tool.type!=='CallExpression'||tool.callee.type!=='Identifier'||tool.callee.name!==imp.specifiers[0].local.name||
      tool.arguments.length!==1)return;
    const content=prop(tool.arguments[0],'content');
    // Only local content can be checked against this private checkout.
    if(content.type!=='ArrayExpression'||!content.elements.every(p=>literal(p)&&
      /^(?:\.\/)?(?:index\.html|src\/[\w.*?/-]+(?:\.\{[\w,]+\})?)$/.test(p.value)&&
      !p.value.includes('..')))return;
    // Custom layers, Sass and Vue styles can introduce utilities that the
    // default compiler cannot identify from the script candidates alone.
    for(const path in files){
      if(/\.(?:vue|s[ac]ss|less|styl|pcss|postcss)$/.test(path))return;
      if(path.endsWith('.css')&&!/^(?:\s*@tailwind\s+(?:base|components|utilities);)*\s*$/.test(files[path]))return;
    }
    return tailwindPolicy(root);
  }catch{return}
}

function tailwindPolicy(root){
  const project=createRequire(resolve(root,'package.json'));
  if(!project('tailwindcss/package.json').version.startsWith('3.4.'))return;
  const config=project('tailwindcss/resolveConfig')({content:[]});
  const extract=project('tailwindcss/lib/lib/defaultExtractor').defaultExtractor({tailwindConfig:config});
  const tokens=src=>new Set(src.split('\n').flatMap(line=>extract(line.trim())));
  const inputs=new Map();
  let ctx;
  function accepts(edits){
    try{
      for(const [path,src] of Object.entries(edits)){
        const previous=inputs.get(resolve(root,path));
        if(typeof src!=='string'||previous===undefined)return false;
        const changed=tokens(previous).symmetricDifference(tokens(src));
        if(!changed.size)continue;
        ctx??=project('tailwindcss/lib/lib/setupContextUtils').createContext(config);
        if(ctx.getClassOrder([...changed]).some(([,order])=>order!==null))return false;
      }
      return true;
    }catch{return false}
  }
  return {inputs,accepts};
}

const glob=/\bimport\s*\.\s*meta\s*\.\s*glob|\b(?:import|new\s+URL)\s*\((?!\s*['"])/;

// A non-watching builder still resolves and links the entire graph. Reuse
// its config for explicit relative imports, never for implicit file discovery.
export function fullUpdates(vite,root,files,project){
  let helpers=/^8\.[234]\./.test(vite.version)&&!Object.values(files).some(source=>glob.test(source));
  const sheets=Object.keys(files).filter(name=>name.endsWith('.css')&&files[name].includes('@tailwind'));
  function imported(edits,added){
    // A burst can leave unused helpers on disk. A full relink sees the
    // entire final tree, including files only read by the CSS scanner.
    for(const [name,source] of Object.entries(edits)){
      const lang=name.match(/\.([jt]sx?)$/)?.[1];
      if(!lang||added.has(name))continue;
      const body=vite.parseAst(source,{lang},name).body;
      for(const node of body){
        if(node.type!=='ImportDeclaration'||node.importKind==='type'||!node.source.value.startsWith('.'))continue;
        const target=resolve(root,dirname(name),node.source.value);
        for(const path of added){
          const file=resolve(root,path);
          if(target===file||target===file.slice(0,file.lastIndexOf('.')))return true;
        }
      }
    }
    return false;
  }
  return (edits,added)=>{
    try{
      if(helpers&&Object.values(edits).some(source=>glob.test(source)))helpers=false;
      if(added.size&&(!helpers||!imported(edits,added)))return false;
      for(const [name,source] of Object.entries(edits)){
        if(name.endsWith('.css')&&sheets.includes(name)!==source.includes('@tailwind'))return false;
      }
      // Tailwind 3 tracks only new candidates until the stylesheet changes.
      // Advance the private CSS dependency's timestamp to remove stale rules.
      if(sheets.length&&project('tailwindcss/package.json').version.startsWith('3.4.')){
        for(const name of sheets){
          const path=resolve(root,name);
          if(realpathSync(path)!==path)return false;
          const {mtimeMs,atime}=statSync(path);
          utimesSync(path,atime,new Date(Math.ceil(mtimeMs)+1));
          if(statSync(path).mtimeMs<=mtimeMs)return false;
        }
      }
      return true;
    }catch{return false}
  };
}

export function productionGraph(vite,root,files){
  // Other Vite/Rolldown pairs use the normal builder. In particular, older
  // watchers can skip generateBundle when skipWrite is set.
  if(!/^8\.4\./.test(vite.version)||!/^1\.3\./.test(vite.rolldownVersion))return;
  const styles=stylePolicy(vite,root,files);
  if(!styles)return;
  let watcher,request,previous,custom=false;
  const seen=new Set();
  const hooks=[{
    name:'livepage:inputs',enforce:'pre',
    config(options){
      // A user hook can have different behavior under watch or emit assets
      // after our capture. Keep it on the regular production path.
      custom=options.plugins.flat(Infinity).some(p=>p&&!hooks.includes(p)&&!adapters.has(p.name)&&!staticHooks(vite,p));
    },
    transform:{order:'pre',filter:{id:/\.[cm]?[jt]sx?$|\.vue$/},handler(code,id){
      if(!request||!id.startsWith(root+'/src/'))return;
      seen.add(id);
      styles.inputs?.set(id,code);
      if(request.inputs.get(id)===code)request.read.add(id);
    }}
  },{
    name:'livepage:output',enforce:'post',
    generateBundle:{order:'post',handler(_,bundle){
      if(request)request.output=request.collect({output:Object.values(bundle)});
    }}
  }];
  async function close(){
    const current=watcher;
    watcher=undefined;
    await current?.close();
  }
  function event(e){
    if(!request)return;
    if(e.code==='ERROR')request.done();
    if(e.code==='BUNDLE_START'){
      // Only a missing notification should time out. Slow linking on a
      // large graph must not start a duplicate full build.
      clearTimeout(request.timer);
      request.output=undefined;
      request.read.clear();
    }
    if(e.code==='BUNDLE_END'){
      const {inputs,output,read}=request;
      // A notification alone does not prove the requested bytes were used.
      if(output?.['index.html']&&read.size===inputs.size&&
        (!previous||Object.keys(output).some(k=>previous[k]!==output[k])))
        request.done(output);
      else request.done();
    }
  }
  async function build(builder,env,edits,collect){
    const options=env.config.build, input=options.rolldownOptions;
    const inputs=new Map(Object.entries(edits??{}).map(([name,src])=>[resolve(root,name),src]));
    if(watcher&&!inputs.size)return previous;
    if(custom||env.name!=='client'||options.ssr||options.lib||options.manifest||
      options.ssrManifest||options.license||options.watch||options.write||!input||
      configured(input.plugins)||configured(input.output?.plugins)||env.config.css?.postcss||
      Array.isArray(input.output)||input.input||input.experimental?.incrementalBuild!=null||
      (edits&&(!watcher||![...inputs.keys()].some(id=>seen.has(id)))))return;
    const {watch}=options,{experimental}=input;
    let timer;
    try{
      const result=new Promise(done=>{
        request={done,collect,inputs,read:new Set()};
        timer=request.timer=setTimeout(done,edits?250:30000);
      });
      if(!watcher){
        options.watch={skipWrite:true,buildDelay:0,exclude:['**/node_modules/**']};
        input.experimental={...experimental,incrementalBuild:true};
        watcher=await builder.build(env);
        watcher.on('event',event);
      }
      previous=await result;
      return previous;
    }finally{
      clearTimeout(timer);
      request=undefined;
      options.watch=watch;
      input.experimental=experimental;
    }
  }
  // Vite also expands dynamic import and URL templates to glob lookups.
  // A new file can change an untouched importer's generated module list.
  let discovery=styles!==plain||Object.values(files).some(source=>glob.test(source));
  function accepts(edits){
    if(!discovery&&Object.values(edits).some(source=>glob.test(source)))discovery=true;
    return styles.accepts(edits);
  }
  return {hooks,close,build,accepts,acceptsNew:()=>!discovery,contains:id=>seen.has(id)};
}
