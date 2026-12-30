// A single worker owns Tailwind's content cache for this private checkout.
import {parentPort,workerData} from 'node:worker_threads';
import {createRequire} from 'node:module';
const project=createRequire(workerData);
const processCss=project('postcss')([project('tailwindcss')({}),project('autoprefixer')({})]);
parentPort.on('message',async({source,from})=>{
  try{
    const {css,root,messages}=await processCss.process(source,{from,to:from});
    // Reparsing would change the base path for imported declarations. Let
    // Vite run the pipeline locally if any URL came from another stylesheet.
    let safe=messages.every(m=>m.type==='dependency'||m.type==='dir-dependency');
    root.walkDecls(decl=>{
      if(/url\s*\(|image-set\s*\(/i.test(decl.value)&&decl.source?.input.file!==from)safe=false;
    });
    parentPort.postMessage(safe?{css,messages}:null);
  }catch{parentPort.postMessage(null)}
});
