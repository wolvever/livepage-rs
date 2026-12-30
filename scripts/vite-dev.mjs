// One Vite instance per local dev session. The worker owns a private
// revision tree so incomplete edits cannot overwrite the user's files.
import {createServer as http} from 'node:http';
import {createRequire} from 'node:module';
import * as modules from 'node:module';
import {resolve} from 'node:path';
import {entries,bootstrapReload,dependencyMap,externalMap,generatedAtBoot,warmGraph,sourceCache,profileHooks} from './vite-warm.mjs';
import {projectVite} from './vite-api.mjs';
import {createInterface} from 'node:readline';
import {once} from 'node:events';
import {devSlot,customOptimizer} from './vite-cache.mjs';
import {parallelCss} from './vite-css.mjs';
import {snapshot} from './snapshot.mjs';
import {respond} from './worker-output.mjs';

// Node's default signal handler skips the snapshot's synchronous exit
// cleanup when a sandbox stops the whole process group.
process.once('SIGTERM',()=>process.exit(143));
process.once('SIGINT',()=>process.exit(130));
let closed=false;
process.stdin.once('end',()=>{
  closed=true;
  // No owner remains. A third-party close hook must not hold the last
  // framework slot forever. The parent discards a nonzero exit's cache.
  setTimeout(()=>process.exit(1),1500).unref();
});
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
  const {files,binary,private:isolated,layer,slot,host,parallelStyles}=JSON.parse(first.value);
  // Local sessions own a directory lease. Keep optimized dependencies outside
  // the disposable revision, and let the project version validate its cache.
  const mount=isolated?undefined:process.env.LIVEPAGE_VITE_MOUNT;
  if ((!isolated||slot) && !process.env.NODE_COMPILE_CACHE && !process.env.NODE_DISABLE_COMPILE_CACHE)
    modules.enableCompileCache?.(resolve(slot||process.env.LIVEPAGE_CACHE_DIR||'.livepage','bytecode'));
  const {createServer,version}=await projectVite(project);
  profile('import');
  const lease=!isolated&&!mount&&!layer?devSlot(process.cwd(),files,process.env.LIVEPAGE_CACHE_DIR):undefined;
  await snapshot(files,binary,async (root,sync)=>{
    const cacheDir=lease?.cache??(slot?resolve(slot,'vite'):mount?resolve('.livepage','vite'):resolve(root,'.vite-cache'));
    profile('snapshot');
    const server=http();
    let owner=host;
    const sockets=new Set();
    if(isolated){
      server.on('connection',socket=>{
        sockets.add(socket);
        socket.once('close',()=>sockets.delete(socket));
      });
      server.on('upgrade',(req,socket)=>{
        if(!owner||req.headers.origin!=='http://'+owner)socket.destroy();
      });
    }
    server.listen(0,'127.0.0.1');
    await once(server,'listening');
    const {port}=server.address();
    const socket={server,clientPort:port,host:'127.0.0.1'};
    const [major,minor]=version.split('.').map(Number);
    const bundled=process.env.LIVEPAGE_VITE_BUNDLED==='1'&&(major>8||major===8&&minor>=1);
    const cache=sourceCache(root);
    const starts=entries(root);
    const bootstrap=new Map(starts.map(url=>[resolve(root,url.slice(1)),files[url.slice(1)]]));
    let vite,warming;
    const started=performance.now();
    const timings=process.env.LIVEPAGE_PROFILE==='1'?[{
      name:'livepage-timing',
      configResolved(config){profileHooks(config);console.error(`livepage vite-config ${(performance.now()-started).toFixed(2)} ms`)},
      configureServer(){console.error(`livepage vite-configure ${(performance.now()-started).toFixed(2)} ms`)}
    }]:[];
    // The service is the only writer of this private source tree. Deliver
    // a batch after all bytes are in place. Respect custom watcher settings.
    let managed=false,readCache=false;
    const preparing=new Set();
    const updates={
      name:'livepage-snapshot',enforce:'post',
      ...(major>=8&&!bundled?{transform:dependencyMap}:{}),
      hotUpdate({server,type,timestamp,modules,file}){
        const client=this.environment;
        if(type==='update'&&client===server.environments?.client&&bootstrap.has(file)&&
          bootstrapReload(client,starts,modules,timestamp,bootstrap.get(file)))return [];
        if(!managed||type!=='update'||client!==server.environments?.client||
          !client?.config?.dev?.preTransformRequests||!server.ws?.clients?.size||modules.length>4)return;
        // HMR runs after the hooks. Only overlap confirmed self-accepting
        // transforms with the browser round trip. Vite joins pending GETs.
        setImmediate(()=>{
          if(!server.ws.clients.size||isolated&&!owner)return;
          function prepare(mod){
            if(preparing.size>=2||preparing.has(mod)||!mod.isSelfAccepting||
              mod.lastHMRTimestamp!==timestamp||!/^\/src\/[^?]+\.(?:[mc]?[jt]sx?|vue|css)$/.test(mod.url))return;
            preparing.add(mod);
            client.transformRequest(mod.url).catch(()=>{/* Browser requests own diagnostics. */})
              .finally(()=>preparing.delete(mod));
          }
          for(const mod of modules){
            if(mod.isSelfAccepting)prepare(mod);
            // PostCSS can watch a component through a file-only node.
            else if(mod.importers.size<=4)for(const parent of mod.importers)prepare(parent);
          }
        });
      },
      config(config){
        // Integrations that generate files or install their own listeners
        // require real file events, including writes outside sync().
        if(lease?.packages&&customOptimizer(config,project,lease.packages))config.cacheDir=resolve(root,'.vite-cache');
        const extensions=config.plugins?.flat(Infinity).filter(p=>p&&!p.name?.startsWith('livepage-'))??[];
        const custom=extensions.some(p=>p?.configureServer||p?.handleHotUpdate||p?.hotUpdate);
        managed=major>=6&&!bundled&&!config.experimental?.bundledDev&&!custom&&config.server?.watch===undefined;
        readCache=managed&&!extensions.some(p=>p.load);
        // Vite drops nulls when merging a returned partial configuration.
        if(managed)(config.server??={}).watch=null;
      }
    };
    try{
      vite=await createServer({root,base:'/site/',logLevel:'error',clearScreen:false,
        cacheDir,plugins:[...timings,updates,cache.hook,
          parallelStyles&&!isolated&&!bundled&&major===8&&parallelCss(root,files,project)],
        ...(bundled?{experimental:{bundledDev:true}}:{}),
        server:{middlewareMode:true,host:'127.0.0.1',open:false,cors:false,
          ...(parseInt(version)>=8?{ws:socket}:{hmr:socket})}});
      profile('create-server');
      const tracked=managed&&vite.config.server.watch===null;
      if(process.env.LIVEPAGE_PROFILE==='1')
        console.error('livepage vite-source '+(tracked&&readCache?'memory':'disk'));
      if(!vite.config.experimental?.bundledDev){
        const t=performance.now();
        // Vite coalesces requests for a module. Let Chrome and the import
        // walk proceed together rather than putting the walk before HTML.
        warming=warmGraph(vite,starts).then(()=>{
          if(process.env.LIVEPAGE_PROFILE==='1')
            console.error('livepage vite-graph '+(performance.now()-t).toFixed(2)+' ms');
        });
      }
      // Publish the compiler bytecode to a subsequent build worker while
      // the preview is still open. Keep disk writes off the first request.
      let flush;
      if(!isolated&&modules.flushCompileCache&&modules.getCompileCacheDir?.())
        flush=setTimeout(()=>{flush=undefined;modules.flushCompileCache()},1500).unref();
      server.on('request',(req,res)=>{
        flush?.refresh();
        if(isolated&&(!owner||req.headers['x-livepage-workspace']!==owner)){
          res.writeHead(403).end();
          return;
        }
        delete req.headers['x-livepage-workspace'];
        const url=req.url;
        if(major>=6&&url.includes('/deps/')){
          const end=res.end;
          res.end=function(body,...args){
            if(res.statusCode===200&&!res.hasHeader('content-length')&&
              String(res.getHeader('cache-control')).includes('immutable'))
              body=externalMap(url,body);
            return end.call(this,body,...args);
          };
        }
        vite.middlewares(req,res);
      });
      // A graph is only reusable after in-place source changes. Generated
      // files, config edits and changes in module membership require a restart.
      const written=new Set();
      let reusable=isolated&&!vite.config.experimental?.bundledDev;
      const cleanBoot=Object.keys(files).length===0;
      function discard(reason){
        if(reusable&&process.env.LIVEPAGE_PROFILE==='1')console.error('livepage vite-discard '+reason);
        reusable=false;
      }
      if(isolated&&!tracked)vite.watcher.on('all',(event,path)=>{
        if(!path.startsWith(root+'/')||written.has(path)&&event==='change')return;
        const name=path.slice(root.length+1);
        if(cleanBoot&&!written.size&&generatedAtBoot(event,name))return;
        discard(event+' '+name);
      });
      reply({output:String(port)});
      for await(const line of lines){
        const update=JSON.parse(line);
        const added=new Set(update.added);
        const reset=update.reset;
        const t=process.env.LIVEPAGE_PROFILE==='1'?performance.now():undefined;
        if(reset){
          owner=null;
          for(const socket of sockets)socket.destroy();
          if(!reusable)throw Error('Vite needs a fresh workspace');
          await warming;
        }else owner=update.host;
        for(const [name,value] of Object.entries(update.changes)){
          const path=resolve(root,name);
          if(added.has(name)||value==null||!/^src\/.*\.(?:[mc]?[jt]sx?|vue)$/.test(name)
            ||!vite.moduleGraph.getModulesByFile(path)?.size)discard('module '+name);
          if(bootstrap.has(path))bootstrap.set(path,value);
          written.add(path);
        }
        if(reset&&!reusable)throw Error('Changed graph requires a fresh workspace');
        sync(update.changes,update.binary??binary);
        if(tracked&&readCache)cache.update(update.changes);
        if(tracked||reset)for(const [name,value] of Object.entries(update.changes)){
          const event=value===null?'unlink':added.has(name)?'add':'change';
          const path=resolve(root,name);
          // Vite waits for async watcher hooks before invalidating. A GET
          // immediately after the save must not return the old transform.
          if(event==='change')vite.moduleGraph.onFileChange(path);
          if(!tracked)continue;
          vite.watcher.emit(event,path);
          vite.watcher.emit('all',event,path);
        }
        if(t!==undefined)
          console.error('livepage vite-'+(reset?'reset':'sync')+' '+(performance.now()-t).toFixed(2)+' ms');
        reply({output:String(port)});
      }
    }catch(error){
      // A failed reset retires this worker. Release the caller before Vite
      // runs shutdown hooks that may never finish.
      fail(error);
    }finally{
      server.close();
      await vite?.close();
      await warming;
    }
  },mount,layer?{layer,slot}:undefined,undefined,lease);
}
// On a rejected reset or failed startup the worker cannot accept another
// request. Flush the error and release its slot even if project timers remain.
function fail(error){
  if(closed)return;
  closed=true;
  respond({error:error.message},()=>process.exit(1));
}
main().catch(fail);
