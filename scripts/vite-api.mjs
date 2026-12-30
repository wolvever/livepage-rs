import {pathToFileURL} from 'node:url';

export async function projectVite(project) {
  // Vite 4 resolves to a CommonJS wrapper with no statically named exports.
  const mod=await import(pathToFileURL(project.resolve('vite')));
  return mod.createServer&&mod.build?mod:mod.default??mod;
}

function usesIcons(vite,files){
  // A lazy barrel can change chunk hashes for unrelated packages.
  // Limit the optimization to real named imports in React projects.
  if(Object.keys(files).some(name=>name.endsWith('.vue')))return false;
  return Object.keys(files).some(name=>{
    if(!/\.[mc]?[jt]sx?$/.test(name)||!files[name].includes('lucide-react'))return false;
    const lang=name.match(/([jt]sx?)$/)[1];
    return vite.parseAst(files[name],{lang},name).body.some(node=>
      node.type==='ImportDeclaration'&&node.source.value==='lucide-react'&&
      node.importKind!=='type'&&node.specifiers.length>0&&
      node.specifiers.every(s=>s.type==='ImportSpecifier'&&s.importKind!=='type'));
  });
}

// Config loading and barrel traversal are independent. Let Vite resolve
// TypeScript, local imports and config functions before applying defaults.
export function barrelDefaults(vite,files){
  if(!/^8\.[234]\./.test(vite.version)||!/^1\.(?:2\.(?:[4-9]|[1-9]\d+)|3\.\d+)$/.test(vite.rolldownVersion))return;
  try{if(!usesIcons(vite,files))return}catch{return}
  return {
    name:'livepage:barrels',
    config:{order:'post',handler({build={},environments}){
      // The React adapter sets onwarn on both aliases, even without user options.
      if(environments||build.lib||build.ssr||[build.rolldownOptions,build.rollupOptions]
        .some(opts=>opts&&Object.keys(opts).some(key=>key!=='onwarn')))return;
      return {build:{rolldownOptions:{experimental:{lazyBarrel:true}}}};
    }}
  };
}

// Bundling the config tracks local dependencies and rewrites Node globals.
// Only a self-contained ESM object with standard adapters needs neither.
export function buildOptions(vite,files){
  const path='vite.config.mjs', source=files[path];
  if(!source||!/^8\./.test(vite.version)||Object.keys(files).some(p=>p!==path&&/^vite\.config\./.test(p)))return {};
  try{
    const body=vite.parseAst(source).body;
    const last=body.pop();
    if(last?.type!=='ExportDefaultDeclaration'||last.declaration.type!=='ObjectExpression')return {};
    const adapters=new Set();
    for(const statement of body){
      if(statement.type!=='ImportDeclaration'||!/^@vitejs\/plugin-(react|vue)$/.test(statement.source.value)||
        statement.specifiers.length!==1||statement.specifiers[0].type!=='ImportDefaultSpecifier')return {};
      adapters.add(statement.specifiers[0].local.name);
    }
    function plain(node){
      if(node?.type==='Literal')return true;
      if(node?.type==='ArrayExpression')return node.elements.every(plain);
      if(node?.type==='ObjectExpression')return node.properties.every(p=>
        p.type==='Property'&&!p.computed&&p.kind==='init'&&plain(p.value));
      return node?.type==='CallExpression'&&node.callee.type==='Identifier'&&
        adapters.has(node.callee.name)&&node.arguments.length===0;
    }
    if(!plain(last.declaration))return {};
    const options={configLoader:'native'};
    const configured=new Set(last.declaration.properties.map(p=>p.key.name??p.key.value));
    // Let Rolldown skip unused, side-effect-free re-exports. Project build
    // settings and other Vite/Rolldown versions retain their own defaults.
    if(/^8\.4\./.test(vite.version)&&/^1\.3\./.test(vite.rolldownVersion)&&
       !configured.has('build')&&!configured.has('environments')&&
       usesIcons(vite,files))
      options.build={rolldownOptions:{experimental:{lazyBarrel:true}}};
    // Avoid a second JS heap for a single stylesheet in an isolated worker.
    if(!configured.has('css')&&
       Object.keys(files).filter(p=>/\.(?:less|s[ac]ss|styl(?:us)?|vue)$/.test(p)).length<=1)
      options.css={preprocessorMaxWorkers:0};
    return options;
  }catch{return {}}
}
