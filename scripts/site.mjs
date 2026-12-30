import {productionGraph,fullUpdates} from './incremental.mjs';
import {snapshot} from './snapshot.mjs';
import * as modules from 'node:module';
import {relative,resolve} from 'node:path';
import {isDeepStrictEqual} from 'node:util';
import {projectVite,buildOptions,barrelDefaults} from './vite-api.mjs';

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
export const canAdvance=()=>!!active?.graph&&!active.staged;

// After an explicit export, the next durable save may reach an idle graph
// before the next build request. Keep the Rust transfer baseline unchanged
// until an explicit export confirms exactly the same delta and options.
export async function advanceSite(owner,edits){
  if(!canAdvance()||active.owner!==owner||!active.graph.accepts(edits)||
    !Object.entries(edits).every(([path,value])=>typeof value==='string'&&
      active.graph.contains(resolve(active.root,path))&&
      /^src\/.*\.(?:[mc]?[jt]sx?|vue)$/.test(path)&&!active.configFiles.has(resolve(active.root,path))))return;
  const cwd=process.cwd();
  try{
    active.sync(edits,[]);
    process.chdir(active.root);
    const output=await active.compile(()=>{},edits);
    active.staged={edits,output};
  }catch(error){
    process.chdir(cwd);
    await closeBuilder();
    throw error;
  }finally{process.chdir(cwd)}
}
export async function closeBuilder(){
  const prior=active;
  active=undefined;
  await prior?.graph?.close();
  prior?.close();
}

function changes(previous,next){
  if(Object.keys(previous).some(name=>!Object.hasOwn(next,name)))return;
  const edits=Object.create(null);
  for(const [name,data] of Object.entries(next)){
    if(previous[name]===data)continue;
    edits[name]=data;
  }
  return edits;
}

export async function buildSite(files,base='./',preset=false,binary=[],preview=false,owner,restart,incremental,namespace) {
  let start=process.env.LIVEPAGE_PROFILE==='1'?performance.now():undefined;
  function mark(stage){
    if(start===undefined)return;
    const now=performance.now();
    console.error('livepage vite-build-'+stage+' '+(now-start).toFixed(2)+' ms');
    start=now;
  }
  const project=modules.createRequire(resolve('package.json'));
  const vite=await projectVite(project);
  const {build,createBuilder}=vite;
  mark('import');
  const reuse=owner&&!preview&&!preset&&createBuilder&&process.env.LIVEPAGE_BUILD_REUSE!=='0';
  // The worker sends a delta only for the exact retained checkout. Direct
  // callers supply the full tree. Config imports require a fresh builder.
  const edits=reuse&&active?.owner===owner&&active.base===base&&
    (incremental?files:active.files&&changes(active.files,files));
  if(active?.staged){
    if(!incremental||!isDeepStrictEqual(edits,active.staged.edits))return restart;
    const {output}=active.staged;
    active.staged=undefined;
    mark('advanced');
    return output;
  }
  if(edits&&Object.keys(edits).every(name=>
    /^src\/.*\.(?:[mc]?[jt]sx?|vue|css)$/.test(name)&&!active.configFiles.has(resolve(active.root,name)))){
    const added=new Set(Object.keys(edits).filter(name=>!active.names.has(name)));
    if(active.accepts&&!active.accepts(edits))return restart;
    let writes=edits;
    if(added.size){
      // A new file can shadow an existing extensionless import.
      if(added.size>8||active.scansFiles)return restart;
      if(active.graph&&(!active.graph.acceptsNew()||!Object.keys(edits).some(name=>
        active.graph.contains(resolve(active.root,name)))))return restart;
      // Put helpers on disk before the watcher sees the changed importer.
      writes=Object.create(null);
      for(const name of added){
        if(!/\.[jt]sx?$/.test(name)||name.endsWith('.d.ts'))return restart;
        const stem=name.slice(0,name.lastIndexOf('.'));
        for(const path of active.names){
          if(path===stem||path.startsWith(stem+'.')||path.startsWith(stem+'/'))return restart;
        }
        writes[name]=edits[name];
      }
      Object.assign(writes,edits);
    }
    if(!active.graph&&!active.fullUpdates(edits,added))return restart;
    const cwd=process.cwd();
    try{
      active.sync(writes,binary);
      for(const name of added)active.names.add(name);
      process.chdir(active.root);
      mark('sync');
      const output=await active.compile(mark,edits);
      if(active.files)active.files=files;
      return output;
    }catch(error){
      process.chdir(cwd);
      await closeBuilder();
      throw error;
    }finally{process.chdir(cwd)}
  }
  // Framework modules may cache process.cwd() at import. Once this worker
  // has used a checkout, a different root requires a fresh module cache.
  if(incremental||started&&restart)return restart;
  started=true;
  await closeBuilder();
  const context=reuse?{owner,base,files:incremental===undefined?files:undefined}:undefined;
  const output=await snapshot(files,binary,async root=>{
    mark('snapshot');
    const input=Object.keys(files).filter(name=>!name.includes('/')&&name.endsWith('.html'));
    const previewTools=preview&&!preset?await import('./bindings.mjs'):null;
    const graph=context&&restart?productionGraph(vite,root,files):undefined;
    const options=!preset&&(preview||context)?buildOptions(vite,files):{};
    const config={
      root,base,logLevel:'silent',
      ...(preview?{mode:'development'}:{}),
      ...options,
      ...(preset?{configFile:false,resolve:{alias:{'@':resolve('src')}}}:{}),
      build:{
        ...options.build,
        ...(preset?{target:'es2022',...(input.length>1?{rollupOptions:{input}}:{})}:{}),
        // Use the same asset policy for previews and releases.
        // A large optional image should not delay parsing the entry script.
        watch:false,write:false,copyPublicDir:false,reportCompressedSize:false
      },
      plugins:preset?webPreset(project,files):previewTools?[previewTools.bindings(root,files,project,true,namespace),previewTools.vueComponents(root,files)]:graph?.hooks??[],
    };
    if(!preset&&!options.build?.rolldownOptions){
      const defaults=barrelDefaults(vite,files);
      if(defaults)config.plugins.push(defaults);
    }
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
    context.names=new Set(Object.keys(files));
    context.fullUpdates=fullUpdates(vite,root,files,project);
    context.configFiles=new Set(deps.map(path=>resolve(root,path)));
    // An added module can also change values computed at config load time.
    const scan=/\b(?:readdir|opendir|glob)(?:Sync)?\b|['"](?:fast-glob|tinyglobby|globby)['"]/;
    const configFile=builder.config?.configFile??environment.config.configFile;
    if(configFile)context.configFiles.add(resolve(root,configFile));
    context.scansFiles=[...context.configFiles].some(path=>scan.test(files[relative(root,path)]??''));
    mark('config');
    context.graph=graph;
    // Tailwind can retain removed utilities even after a watcher closes.
    context.accepts=graph?.accepts;
    context.compile=async (profile,edits)=>{
      if(context.graph){
        try{
          const output=await graph.build(builder,environment,edits,result=>collect(result,profile));
          if(output){
            profile(edits?'incremental':'graph');
            return output;
          }
        }catch(error){
          if(process.env.LIVEPAGE_PROFILE==='1')console.error('livepage graph:',error);
        }
        await graph.close();
        context.graph=undefined;
        profile('fallback');
      }
      return collect(await builder.build(environment),profile);
    };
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
