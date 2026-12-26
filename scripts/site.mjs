import {createRequire} from 'node:module';
import {relative,resolve} from 'node:path';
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

export async function buildSite(files,base='./',preset=false) {
  const project=createRequire(resolve('package.json'));
  const {build}=await import(pathToFileURL(project.resolve('vite')));
  const results=await build({
    base,logLevel:'silent',
    ...(preset?{configFile:false,resolve:{alias:{'@':resolve('src')}}}:{}),
    build:{...(preset?{target:'es2022'}:{}),write:false,copyPublicDir:false,assetsInlineLimit:()=>true},
    plugins:[{
      name:'livepage-draft',enforce:'pre',
      load(id){
        if(id.includes('?'))return;
        const path=relative(process.cwd(),id);
        if(Object.hasOwn(files,path))return files[path];
      },
      transformIndexHtml:{order:'pre',handler(html){return files['index.html']??html}},
    },...(preset?webPreset(project,files):[])],
  });
  const output={};
  for(const result of [results].flat())for(const file of result.output){
    if(file.fileName.endsWith('.map'))continue;
    output[file.fileName]=file.type==='chunk'?file.code:
      typeof file.source==='string'?file.source:new TextDecoder('utf-8',{fatal:true}).decode(file.source);
  }
  return JSON.stringify(output);
}
