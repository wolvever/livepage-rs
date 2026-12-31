// This runs only in the private preview build. Let Vite resolve and split
// prospective imports, without running unused modules on page load.
import {existsSync,writeFileSync,unlinkSync} from 'node:fs';
import {join} from 'node:path';

function candidates(){
  const utilities='block hidden inline inline-block flex inline-flex grid relative absolute fixed sticky flex-1 flex-row flex-col flex-wrap items-center justify-center justify-between min-h-0 min-w-0 w-full h-full overflow-auto overflow-y-auto overflow-hidden sr-only rounded rounded-lg font-bold text-center text-white text-black bg-white bg-black';
  const names=new Set(utilities.split(' '));
  for(const prefix of ['sm','md','lg','xl','2xl'])
    for(const name of ['block','hidden','flex','grid'])names.add(prefix+':'+name);
  for(const prefix of ['gap','gap-x','gap-y','p','px','py','m','mx','my','-ml','-mr','w','h','grid-cols'])
    for(const n of [0,1,2,3,4,5,6,8,10,12,16,20,24,32,48,64])names.add(prefix+'-'+n);
  return [...names].join(' ');
}

export function catalog(root,files){
  const paths=Object.keys(files);
  const sources=paths.filter(p=>/\.(?:[mc]?[jt]sx?|vue)$/.test(p));
  if(sources.some(p=>/require\.context|\b(?:import|new\s+URL)\s*\((?!\s*['"])/.test(files[p])))return null;
  // A private utility file could itself match a glob. Emit only the edit
  // index. Rust verifies each changed path against the original matchers.
  const glob=sources.some(p=>/\bimport\s*\.\s*meta\s*\.\s*glob/.test(files[p]));
  const tailwind=paths.some(p=>p.endsWith('.css')&&files[p].includes('@tailwind utilities'));
  const manifest=JSON.parse(files['package.json']??'{}');
  const modules=new Map();
  let used=false,alias=false,added;
  // Include existing imports from other components and common browser libraries.
  // A bounded list avoids eagerly bundling an entire node_modules tree.
  const deps={...manifest.dependencies};
  const packages=new Set(['lucide-react','date-fns','streamdown','clsx','tailwind-merge','react-hook-form','zod']);
  for(const path of glob?[]:paths){
    if(!/^src\/components\/(ui|common)\/[\w-]+\.[jt]sx$/.test(path))continue;
    const code=files[path];
    if(path.includes("/common/")&&/from\s*['"](?:\.|@\/(?!components\/ui\/))/.test(code))continue;
    if(/import\.meta|\.css['"]|\.s[ac]ss['"]|\.svg['"]/.test(code)||modules.size>=64)continue;
    modules.set(path,'/'+path);
    for(const [,id] of code.matchAll(/\bfrom\s*['"]([@\w/-]+)['"]/g))
      if(packages.size<48&&id!=='react'&&id!=='react-dom'&&/^(?:@[\w.-]+\/)?[\w-][\w.-]*$/.test(id))packages.add(id);
  }
  // A dynamic namespace import of an already used barrel forces Vite to
  // retain all of its exports in the initial graph. Keep the named bindings
  // for those libraries and leave explicit livepage.imports to the caller.
  for(const path of glob?[]:paths){
    if(!/\.[jt]sx?$/.test(path))continue;
    for(const [,id] of files[path].matchAll(/\bimport\s*\{[^{}]*\}\s*from\s*['"](lucide-react|date-fns|react-router(?:-dom)?)['"]/g))
      packages.delete(id);
  }
  return {
    get large(){return modules.size>=16},
    get active(){return Boolean(added||used&&modules.size)},
    cleanup(){if(added)unlinkSync(added)},
    configure(config){
      alias=config.resolve.alias.some(a=>a.find==='@'&&a.replacement===join(root,'src'));
      // Use the project's own Tailwind scan and cascade. The temporary
      // candidate list never enters a source checkout or release build.
      const path='src/__lp_utilities.tsx';
      if(!glob&&tailwind&&!Object.hasOwn(files,path)&&paths.some(p=>/^src\/.*\.tsx$/.test(p))){
        writeFileSync(join(root,path),'// '+candidates(),{flag:'wx'});
        added=join(root,path);
      }
    },
    async code(ctx){
      used=true;
      if(glob)return 'const optional={};\n';
      // Only React pages with live bindings need these filesystem probes.
      for(const id of packages){
        if(Object.hasOwn(deps,id)&&!manifest.livepage?.imports?.[id]&&existsSync(join(root,'node_modules',id)))
          modules.set(id,id);
      }
      // The namespace import keeps every icon. Prefer Lucide's bundled copy
      // over traversing thousands of files. Never split an existing context
      // between ESM and CJS, or bypass a project alias.
      if(ctx?.resolve&&modules.has('lucide-react')&&
          !paths.some(p=>/\.(?:[mc]?[jt]sx?|vue)$/.test(p)&&files[p].includes('lucide-react'))){
        const entry=await ctx.resolve('lucide-react','\0livepage:react');
        if(!entry?.external&&/\/node_modules\/lucide-react\/dist\/esm\/lucide-react\.m?js$/.test(entry?.id)){
          const bundled=entry.id.replace(/esm\/lucide-react\.m?js$/,'cjs/lucide-react.js');
          if(existsSync(bundled))modules.set('lucide-react',bundled);
        }
      }
      const loaders=Array.from(modules,([key,id])=>{
        const unwrap=key==='lucide-react'&&key!==id?'.then(m=>m.default??m)':'';
        return JSON.stringify(key)+':()=>import('+JSON.stringify(id)+')'+unwrap;
      });
      return 'const optional={'+loaders.join(',')+'};\n';
    },
    emit(ctx){
      if(used)ctx.emitFile({type:'asset',fileName:'__lp_edit.json',
        source:JSON.stringify({alias,tailwind,modules:[...modules.keys()]})});
    }
  };
}
