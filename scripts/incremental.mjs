// A single private snapshot is owned by one serial build worker. Only that
// worker changes it. Never watch the user's checkout or write dist here.
import {resolve} from 'node:path';

const adapters=new Set(['vite:vue','vite:react-babel','vite:react-refresh-fbm',
  'vite:react-refresh','vite:react:refresh-wrapper','vite:react:config-post','vite:react-virtual-preamble']);
const configured=value=>Array.isArray(value)?value.length!==0:!!value;

export function productionGraph(vite,root,files){
  // Other Vite/Rolldown pairs use the normal builder. In particular, older
  // watchers can skip generateBundle when skipWrite is set.
  if(!/^8\.4\./.test(vite.version)||!/^1\.3\./.test(vite.rolldownVersion)||
    Object.keys(files).some(name=>/^(?:postcss|tailwind)\.config\./.test(name)))return;
  let watcher,request,previous,custom=false;
  const seen=new Set();
  const hooks=[{
    name:'livepage:inputs',enforce:'pre',
    config(options){
      // A user hook can have different behavior under watch or emit assets
      // after our capture. Keep it on the regular production path.
      custom=options.plugins.flat(Infinity).some(p=>p&&!hooks.includes(p)&&!adapters.has(p.name));
    },
    transform:{order:'pre',filter:{id:/\.[cm]?[jt]sx?$|\.vue$/},handler(code,id){
      if(!request||!id.startsWith(root+'/src/'))return;
      seen.add(id);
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
      (edits&&(!watcher||[...inputs.keys()].some(id=>!seen.has(id)))))return;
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
  return {hooks,close,build,contains:id=>seen.has(id)};
}
