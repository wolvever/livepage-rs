import {snapshot} from './snapshot.mjs';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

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

export async function buildSite(files,base='./',preset=false,binary=[]) {
  const project=createRequire(resolve('package.json'));
  const {build}=await import(pathToFileURL(project.resolve('vite')));
  return snapshot(files,binary,async root=>{
    const input=Object.keys(files).filter(name=>!name.includes('/')&&name.endsWith('.html'));
    const results=await build({
      root,base,logLevel:'silent',
      ...(preset?{configFile:false,resolve:{alias:{'@':resolve('src')}}}:{}),
      build:{
        ...(preset?{target:'es2022',...(input.length>1?{rollupOptions:{input}}:{})}:{}),
        write:false,copyPublicDir:false,assetsInlineLimit:()=>true
      },
      plugins:preset?webPreset(project,files):[],
    });
    const output={};
    for(const result of [results].flat())for(const file of result.output){
      if(file.fileName.endsWith('.map'))continue;
      output[file.fileName]=file.type==='chunk'?file.code:
        typeof file.source==='string'?file.source:new TextDecoder('utf-8',{fatal:true}).decode(file.source);
    }
    return JSON.stringify(output);
  });
}
