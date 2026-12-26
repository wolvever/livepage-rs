import {createRequire} from 'node:module';
import {relative,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

// Use the project's Vite installation and configuration only for compatibility builds.
export async function buildSite(files) {
  const project=createRequire(resolve('package.json'));
  const {build}=await import(pathToFileURL(project.resolve('vite')));
  const results=await build({
    base:'./',logLevel:'silent',configLoader:'runner',
    build:{write:false,copyPublicDir:false,assetsInlineLimit:()=>true},
    plugins:[{
      name:'livepage-draft',enforce:'pre',
      load(id){
        if(id.includes('?'))return;
        const path=relative(process.cwd(),id);
        if(Object.hasOwn(files,path))return files[path];
      },
      transformIndexHtml:{order:'pre',handler(html){return files['index.html']??html}},
    }],
  });
  const output={};
  for(const result of [results].flat())for(const file of result.output){
    if(file.fileName.endsWith('.map'))continue;
    output[file.fileName]=file.type==='chunk'?file.code:
      typeof file.source==='string'?file.source:new TextDecoder('utf-8',{fatal:true}).decode(file.source);
  }
  return JSON.stringify(output);
}
