import {pathToFileURL} from 'node:url';

export async function projectVite(project) {
  // Vite 4 resolves to a CommonJS wrapper with no statically named exports.
  const mod=await import(pathToFileURL(project.resolve('vite')));
  return mod.createServer&&mod.build?mod:mod.default??mod;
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
    // Avoid a second JS heap for a single stylesheet in an isolated worker.
    if(!last.declaration.properties.some(p=>(p.key.name??p.key.value)==='css')&&
       Object.keys(files).filter(p=>/\.(?:less|s[ac]ss|styl(?:us)?|vue)$/.test(p)).length<=1)
      options.css={preprocessorMaxWorkers:0};
    return options;
  }catch{return {}}
}
