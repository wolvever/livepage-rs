// Use public Vite hooks. Keep the project's resolver, transforms and HMR.
import {resolve,sep} from 'node:path';
import {readFileSync} from 'node:fs';

export function entries(root){
  const html=readFileSync(resolve(root,'index.html'),'utf8');
  const urls=new Set();
  for(const [,url] of html.matchAll(/<script\b[^>]*?\bsrc=["'](?:\.\/|\/)?([a-zA-Z0-9_.\/-]+)["']/gi)){
    if(!url.includes('..'))urls.add('/'+url);
    if(urls.size===4)break;
  }
  return [...urls];
}

// A refresh adapter may mark the application entry as self-accepting
// even though it exports no component. Re-running the entry mounts twice,
// then invalidates the browser while the next save is already arriving.
export function bootstrapReload(client,starts,modules,timestamp,source){
  if(!source||/\bexport\b|\bimport\s*\.\s*meta\s*\.\s*hot/.test(source)||
    !modules.some(m=>m.isSelfAccepting&&starts.includes(m.url))||
    !client.config.plugins.some(p=>p.name?.startsWith('vite:react-refresh')))return false;
  const invalidated=new Set();
  for(const mod of modules)client.moduleGraph.invalidateModule(mod,invalidated,timestamp,true);
  client.hot.send({type:'full-reload',path:'*'});
  return true;
}

// Follow resolved static imports. Limit both outstanding work and total
// transforms so a large project or a cycle cannot monopolize the pod.
export async function warmGraph(server,urls,limit=32){
  const queue=new Set(urls),seen=new Set(urls);
  const env=server.environments?.client??server;
  let count=0;
  async function visit(url){
    try{
      await env.transformRequest(url);
      // Vite's client already schedules static imports during analysis.
      // Keep the bounded walk for versions without that capability.
      if(env.config?.dev?.preTransformRequests)return;
      // A stylesheet can watch every project file for class names.
      // Watch edges must never pull build tools into the browser graph.
      if(/\.(?:css|s[ac]ss|less|styl|pcss)$/i.test(url))return;
      const mod=await env.moduleGraph.getModuleByUrl(url);
      for(const dep of mod?.importedModules??[]){
        if(count+queue.size>=limit)break;
        if(mod.staticImportedUrls&&!mod.staticImportedUrls.has(dep.url))continue;
        if(dep.url.startsWith('/')&&!dep.url.startsWith('/@')&&!dep.url.includes('node_modules')
          &&!dep.url.includes('?')&&!seen.has(dep.url)
          &&!/(?:^|\/)[^/]+\.config\.[a-z]+$|\.d\.ts$/i.test(dep.url)){
          seen.add(dep.url);
          queue.add(dep.url);
        }
      }
    }catch{/* The browser request owns the diagnostic. */}
  }
  // A slow stylesheet should only occupy one slot. Refill the others as
  // soon as a transform discovers more imports.
  const pending=new Set();
  while(pending.size||(queue.size&&count<limit)){
    while(queue.size&&pending.size<3&&count<limit){
      const url=queue.values().next().value;
      queue.delete(url);
      count++;
      const task=visit(url).finally(()=>pending.delete(task));
      pending.add(task);
    }
    await Promise.race(pending);
  }
  return count;
}

export function sourceCache(root){
  const active=new Map();
  const hook={
    name:'livepage-source',
    enforce:'pre',
    load(id){return active.get(id)}
  };
  return {hook,update(changes){
    for(const [name,text] of Object.entries(changes)){
      const path=resolve(root,name);
      if(!path.startsWith(root+sep)||!(/\.(?:[mc]?[jt]sx?|vue)$/).test(path))continue;
      active.delete(path);
      if(text!=null&&text.length<=256*1024){
        if(active.size>=16)active.delete(active.keys().next().value);
        active.set(path,text);
      }
    }
  }};
}

// Record slow hooks only in profiling mode. Preserve object hook metadata,
// synchronous return values and the caller's Vite context.
export function profileHooks(config){
  for(const p of config.plugins??[]){
    if(!p.name||/^(vite:|livepage-)/.test(p.name)||Object.isFrozen(p))continue;
    for(const key of ['configResolved','configureServer','resolveId','load','transform','handleHotUpdate','hotUpdate']){
      const hook=p[key],fn=hook?.handler??hook;
      if(typeof fn!=='function')continue;
      const name=p.name.replace(/[^a-z-]/gi,'-').toLowerCase();
      function timed(...args){
        const t=performance.now();
        const done=()=>{
          const ms=performance.now()-t;
          if(ms>=5)console.error('livepage vite-hook-'+name+'-'+key.toLowerCase()+' '+ms.toFixed(2)+' ms');
        };
        let out;
        try{out=fn.apply(this,args)}catch(e){done();throw e}
        if(out?.then)return Promise.resolve(out).finally(done);
        done();
        return out;
      }
      if(Object.getOwnPropertyDescriptor(p,key)?.writable)
        p[key]=hook.handler?{...hook,handler:timed}:timed;
    }
  }
}

const optimizedJs=/\/deps\/([a-z0-9_@.-]+\.js)(\?v=[\da-f]+)$/i;

// Vite 8 writes a separate map for each optimized dependency. Refer to
// it before the client graph retains the map and send() base64-encodes it.
// Let Vite keep its resolver, version checks and import analysis.
export const dependencyMap={
  order:'post',
  filter:{id:optimizedJs},
  handler(code,id){
    if(code.length<65536||this.environment?.name!=='client'||
       !this.environment.depsOptimizer?.isOptimizedDepFile?.(id))return;
    const match=optimizedJs.exec(id);
    if(!match||code.includes('sourceMappingURL='))return;
    return {code:code+'\n//# sourceMappingURL='+match[1]+'.map'+match[2],map:{mappings:''}};
  }
};

// Vite serves optimizer maps next to the dependency. Do not send the same
// map inline to each browser on top of the executable code.
export function externalMap(url,body){
  if(typeof body!=='string'||body.length<65536)return body;
  const match=optimizedJs.exec(url);
  if(!match)return body;
  const start=body.lastIndexOf('\n//# sourceMappingURL=data:application/json;base64,');
  if(start<0||body.indexOf('\n',start+1)>=0)return body;
  return body.slice(0,start)+'\n//# sourceMappingURL='+match[1]+'.map'+match[2];
}

// Only the pristine boot may establish generated types and hashed fonts.
// Once a workspace has written source, any extra output retires the graph.
export function generatedAtBoot(event,name){
  if(event==='addDir')return name==='public'||name.startsWith('public/');
  if(event!=='add'&&event!=='change')return false;
  return name.endsWith('.d.ts')||/^public\/.*[.-][a-f0-9]{8,64}\.(?:woff2?|ttf|otf)$/.test(name);
}
