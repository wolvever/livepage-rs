import {snapshot} from './snapshot.mjs';
import * as modules from 'node:module';
import {resolve} from 'node:path';
import {projectVite} from './vite-api.mjs';

// Resolve framework integrations from the installed project. The web preset
// deliberately ignores vite.config.*. Its options are never supplied by a client.
function webPreset(project,files){
  function optional(name){
    let path;
    try{path=project.resolve(name)}catch(err){
      if(err.code==='MODULE_NOT_FOUND'||err.code==='ERR_PACKAGE_PATH_NOT_EXPORTED')return;
      throw err;
    }
    const mod=project(path);
    return mod.default??mod;
  }
  const plugins=[];
  const framework=Object.keys(files).some(path=>path.endsWith('.vue'))?'vue':'react';
  const adapter=optional('@vitejs/plugin-'+framework);
  if(adapter)plugins.push(adapter());
  const transform=optional('miaoda-sc-plugin')?.miaodaDevPlugin;
  if(transform)plugins.push(transform());
  const svg=optional('vite-plugin-svgr');
  if(svg)plugins.push(svg({svgrOptions:{icon:true,exportType:'named',namedExport:'ReactComponent'}}));
  const sentry=optional('miaoda-react-devkit/vite')?.withSentryBuild;
  if(sentry)plugins.push(sentry());
  return plugins;
}

// The tool worker serializes builds and expires after an idle burst. Hold at
// most one production context. No development hooks are added to releases.
let active,started=false;
export const hasBuilder=()=>!!active;
export function closeBuilder(){
  const prior=active;
  active=undefined;
  prior?.close();
}

function changes(previous,next){
  if(Object.keys(previous).length!==Object.keys(next).length)return;
  const edits=Object.create(null);
  for(const [name,data] of Object.entries(next)){
    if(previous[name]===data)continue;
    if(!Object.hasOwn(previous,name))return;
    edits[name]=data;
  }
  return edits;
}

export async function buildSite(files,base='./',preset=false,binary=[],preview=false,owner,restart,incremental) {
  let start=process.env.LIVEPAGE_PROFILE==='1'?performance.now():undefined;
  function mark(stage){
    if(start===undefined)return;
    const now=performance.now();
    console.error('livepage vite-build-'+stage+' '+(now-start).toFixed(2)+' ms');
    start=now;
  }
  const project=modules.createRequire(resolve('package.json'));
  const {build,createBuilder}=await projectVite(project);
  mark('import');
  const reuse=owner&&!preview&&!preset&&createBuilder&&process.env.LIVEPAGE_BUILD_REUSE!=='0';
  // The worker sends a delta only for the exact retained checkout. Direct
  // callers supply the full tree. Config imports require a fresh builder.
  const edits=reuse&&active?.owner===owner&&active.base===base&&
    (incremental?files:active.files&&changes(active.files,files));
  if(edits&&Object.keys(edits).every(name=>
    /^src\/.*\.(?:[mc]?[jt]sx?|vue|css)$/.test(name)&&!active.configFiles.has(resolve(active.root,name)))){
    const cwd=process.cwd();
    try{
      active.sync(edits,binary);
      process.chdir(active.root);
      mark('sync');
      const output=await active.compile(mark);
      if(active.files)active.files=files;
      return output;
    }catch(error){
      process.chdir(cwd);
      closeBuilder();
      throw error;
    }finally{process.chdir(cwd)}
  }
  // Framework modules may cache process.cwd() at import. Once this worker
  // has used a checkout, a different root requires a fresh module cache.
  if(incremental||started&&restart)return restart;
  started=true;
  closeBuilder();
  const context=reuse?{owner,base,files:incremental===undefined?files:undefined}:undefined;
  const output=await snapshot(files,binary,async root=>{
    mark('snapshot');
    const input=Object.keys(files).filter(name=>!name.includes('/')&&name.endsWith('.html'));
    const previewTools=preview&&!preset?await import('./bindings.mjs'):null;
    const config={
      root,base,logLevel:'silent',
      ...(preset?{configFile:false,resolve:{alias:{'@':resolve('src')}}}:{}),
      build:{
        ...(preset?{target:'es2022',...(input.length>1?{rollupOptions:{input}}:{})}:{}),
        // Let the project and Vite decide which preview assets to inline.
        // A large optional image should not delay parsing the entry script.
        write:false,copyPublicDir:false,reportCompressedSize:false,...(preview?{}:{assetsInlineLimit:()=>true})
      },
      plugins:preset?webPreset(project,files):previewTools?[previewTools.bindings(root,files,project),previewTools.vueComponents(root,files)]:[],
    };
    if(!context){
      try{return collect(await build(config),mark)}
      catch(error){
        // An unused component can have missing imports. Retry only speculative
        // preparation. Normal source errors still fail the regular build.
        const catalog=preview&&!preset&&config.plugins[0].api;
        if(!catalog?.active)throw error;
        catalog.cleanup();
        const {bindings}=await import('./bindings.mjs');
        return collect(await build({...config,plugins:[bindings(root,files,project,false)]}),mark);
      }
    }
    const builder=await createBuilder(config,true);
    const environment=Object.values(builder.environments)[0];
    const deps=builder.config?.configFileDependencies??environment.config.configFileDependencies??[];
    context.configFiles=new Set(deps.map(path=>resolve(root,path)));
    mark('config');
    context.compile=async profile=>collect(await builder.build(environment),profile);
    return context.compile(mark);
  },undefined,undefined,context);
  active=context;
  return output;
}

function collect(results,mark){
  mark('compile');
  const output={};
  for(const result of [results].flat())for(const file of result.output){
    if(file.fileName.endsWith('.map'))continue;
    // Some project builds emit fonts and images despite the inline limit.
    // Match the binary representation used by checkout assets and ZIP export.
    if(file.type==='chunk')output[file.fileName]=file.code;
    else if(/\.(?:html?|txt|xml|webmanifest|json|csv|css|svg|m?js)$/.test(file.fileName))
      output[file.fileName]=typeof file.source==='string'?file.source:new TextDecoder('utf-8',{fatal:true}).decode(file.source);
    else output[file.fileName]=Buffer.from(file.source).toString('base64');
  }
  return output;
}
