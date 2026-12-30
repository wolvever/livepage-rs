// Vite remains responsible for URL rewriting, CSS modules and dependency
// invalidation. Offload only a standard, fully specified PostCSS pipeline.
import {resolve} from 'node:path';
import {Worker} from 'node:worker_threads';
import {once} from 'node:events';

const standard=/^\s*export\s+default\s*\{\s*plugins\s*:\s*\{\s*tailwindcss\s*:\s*\{\s*\}\s*,\s*autoprefixer\s*:\s*\{\s*\}\s*,?\s*\}\s*,?\s*\}\s*;?\s*$/;
export function parallelCss(root,files,project){
  if(!standard.test(files['postcss.config.js']??'')||!files['tailwind.config.js'])return;
  const names=Object.keys(files);
  if(!names.some(k=>k.endsWith('.css')&&files[k].includes('@tailwind'))||
    names.some(k=>k!=='postcss.config.js'&&/(?:^|\/)(?:postcss\.config\.|\.postcssrc)/.test(k)))return;
  try{
    const pkg=JSON.parse(files['package.json']);
    if(pkg.type!=='module'||'postcss' in pkg||
       !/^3\.4\./.test(project('tailwindcss/package.json').version)||
       !/^10\./.test(project('autoprefixer/package.json').version)||
       !/^8\./.test(project('postcss/package.json').version))return;
  }catch{return}
  let worker,processor,active=false,pending=Promise.resolve();
  function close(){
    const current=worker;
    worker=undefined;
    return current?.terminate();
  }
  function start(){
    try{
      worker=new Worker(new URL('./vite-css-worker.mjs',import.meta.url),{
        workerData:resolve(root,'package.json'),stdout:true
      });
      const current=worker;
      current.stdout.pipe(process.stderr,{end:false});
      current.once('error',()=>{if(worker===current)worker=undefined});
      current.once('exit',()=>{if(worker===current)worker=undefined});
      current.unref();
    }catch{worker=undefined}
  }
  async function compile(tree,result){
    const {from}=result.opts;
    if(worker&&from?.endsWith('.css')&&!from.endsWith('.module.css')&&!result.opts.map&&
      !result.messages.length&&tree.source?.input.file===from&&
      !/@(?:import|config)\b|sourceMappingURL/.test(tree.source.input.css)){
      const source=tree.toString();
      if(source===tree.source.input.css){
        const child=worker;
        const abort=new AbortController();
        let output;
        try{
          const reply=once(child,'message',{signal:abort.signal});
          const exit=once(child,'exit',{signal:abort.signal});
          child.postMessage({source,from});
          [output]=await Promise.race([reply,exit]);
        }catch{/* Local processing supplies Vite diagnostics. */}
        finally{abort.abort()}
        if(output?.css!=null){
          const next=project('postcss').parse(output.css,{from});
          tree.removeAll();
          tree.raws=next.raws;
          tree.append(next.nodes);
          result.messages.push(...output.messages);
          return;
        }
        await close();
      }
    }
    processor??=project('postcss')([project('tailwindcss')({}),project('autoprefixer')({})]);
    const processed=await processor.process(tree,result.opts);
    result.messages.push(...processed.messages);
  }
  const pipeline={postcssPlugin:'livepage-css',Once(tree,{result}){
    const task=pending.then(()=>compile(tree,result));
    pending=task.catch(()=>{});
    return task;
  }};
  return {
    name:'livepage:css',enforce:'post',
    config:{order:'post',handler(config){
      if(config.css?.postcss!=null||config.css?.devSourcemap||config.css?.transformer==='lightningcss'||
        config.build?.sourcemap||config.build?.ssr||config.build?.lib||config.environments)return;
      active=true;
      return {css:{postcss:{plugins:[pipeline]}}};
    }},
    configResolved(config){
      if(active&&config.css.postcss?.plugins?.includes(pipeline))start();
    },
    closeBundle:close
  };
}
