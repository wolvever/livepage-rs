// One Vite instance per local dev session. The worker owns a private
// revision tree so incomplete edits cannot overwrite the user's files.
import {createServer as http} from 'node:http';
import {createRequire} from 'node:module';
import * as modules from 'node:module';
import {resolve} from 'node:path';
import {projectVite} from './vite-api.mjs';
import {createInterface} from 'node:readline';
import {once} from 'node:events';
import {snapshot} from './snapshot.mjs';
import {respond} from './worker-output.mjs';

// Node's default signal handler skips the snapshot's synchronous exit
// cleanup when a sandbox stops the whole process group.
process.once('SIGTERM',()=>process.exit(143));
process.once('SIGINT',()=>process.exit(130));
let closed=false;
process.stdin.once('end',()=>{closed=true});
const reply=data=>!closed&&respond(data);
const project=createRequire(resolve('package.json'));
const lines=createInterface({input:process.stdin})[Symbol.asyncIterator]();
async function main(){
  const first=await lines.next();
  if(first.done)return;
  let previous=performance.now();
  function profile(phase){
    if(process.env.LIVEPAGE_PROFILE!=='1')return;
    const now=performance.now();
    console.error(`livepage vite-${phase} ${(now-previous).toFixed(2)} ms`);
    previous=now;
  }
  const {files,binary,private:isolated}=JSON.parse(first.value);
  // Local sessions own a directory lease. Keep optimized dependencies outside
  // the disposable revision, and let the project version validate its cache.
  const cacheDir=resolve('.livepage','vite');
  if (!isolated && !process.env.NODE_COMPILE_CACHE && !process.env.NODE_DISABLE_COMPILE_CACHE)
    modules.enableCompileCache?.(resolve('.livepage','bytecode'));
  const {createServer,version}=await projectVite(project);
  profile('import');
  await snapshot(files,binary,async (root,sync)=>{
    profile('snapshot');
    const server=http();
    server.listen(0,'127.0.0.1');
    await once(server,'listening');
    const {port}=server.address();
    const socket={server,clientPort:port,host:'127.0.0.1'};
    let vite;
    const started=performance.now();
    const timings=process.env.LIVEPAGE_PROFILE==='1'?[{
      name:'livepage-timing',
      configResolved(){console.error(`livepage vite-config ${(performance.now()-started).toFixed(2)} ms`)},
      configureServer(){console.error(`livepage vite-configure ${(performance.now()-started).toFixed(2)} ms`)}
    }]:[];
    // The service is the only writer of this private source tree. Deliver
    // a batch after all bytes are in place. Respect custom watcher settings.
    let managed=false;
    const updates={
      name:'livepage-snapshot',enforce:'post',
      config(config){
        // Integrations that generate files or install their own listeners
        // require real file events, including writes outside sync().
        const custom=config.plugins?.flat(Infinity).some(p=>p?.configureServer||p?.handleHotUpdate||p?.hotUpdate);
        managed=parseInt(version)>=6&&!custom&&config.server?.watch===undefined;
        if(managed)return {server:{watch:null}};
      }
    };
    // Only pre-transform local entry points explicitly named in this page.
    const entries=[];
    for(const [_,url] of (files['index.html']??'').matchAll(/<script\b[^>]*?\bsrc=["'](?:\.\/|\/)?([a-zA-Z0-9_./-]+)["']/gi)){
      if(Object.hasOwn(files,url)&&!url.includes('..'))entries.push(url);
      if(entries.length===4)break;
    }
    try{
      vite=await createServer({root,base:'/site/',logLevel:'error',clearScreen:false,
        cacheDir:isolated?resolve(root,'.livepage-vite'):cacheDir,plugins:[...timings,updates],
        server:{middlewareMode:true,host:'127.0.0.1',open:false,cors:false,
          ...(parseInt(version)>=8?{ws:socket}:{hmr:socket})}});
      profile('create-server');
      const tracked=managed&&vite.config.server.watch===null?new Set(Object.keys(files)):null;
      for(const url of entries){
        const request=vite.warmupRequest?.('/'+url)??vite.transformRequest('/'+url);
        request.catch(()=>{}); // The real request reports transform errors.
      }
      server.on('request',vite.middlewares);
      reply({output:String(port)});
      for await(const line of lines){
        const update=JSON.parse(line);
        sync(update.changes,binary);
        if(tracked)for(const [name,value] of Object.entries(update.changes)){
          const event=value===null?'unlink':tracked.has(name)?'change':'add';
          if(value===null)tracked.delete(name);
          else tracked.add(name);
          const path=resolve(root,name);
          vite.watcher.emit(event,path);
          vite.watcher.emit('all',event,path);
        }
        reply({output:String(port)});
      }
    }finally{
      server.close();
      await vite?.close();
    }
  },isolated?undefined:process.env.LIVEPAGE_VITE_MOUNT);
}
main().catch(e=>{if(!closed){reply({error:e.message});process.exitCode=1;process.stdin.destroy()}});
