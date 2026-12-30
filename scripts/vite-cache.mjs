// Vite includes its absolute root in the optimizer hash. Reserve a stable
// name for one checkout at a time. Only generated dependencies survive exit.
import {createHash} from 'node:crypto';
import {mkdirSync,readFileSync,realpathSync,statSync} from 'node:fs';
import {resolve,join,sep} from 'node:path';

export function devSlot(cwd,files,shared){
  const local=resolve(cwd,'.livepage');
  let parent=local,packages;
  if(shared){
    try{
      // Only checkouts from the same managed install can share optimized
      // modules. Never take a writable destination from the project.
      const deps=readFileSync(join(cwd,'node_modules/.livepage-deps'),'utf8');
      if(realpathSync(join(deps,'vite'))!==realpathSync(join(cwd,'node_modules/vite')))return devSlot(cwd,files);
      const config=Object.keys(files).filter(name=>!name.includes('/')&&
        /^(?:package\.json|\.env(?:\..*)?|.*lock.*|vite\.config\..+|[jt]sconfig.*\.json)$/.test(name))
        .sort().map(name=>[name,files[name]]);
      const hash=createHash('sha256').update(JSON.stringify([deps,config,process.version,process.env.NODE_ENV])).digest('hex');
      packages=realpathSync(deps);
      parent=resolve(shared,'optimizer',hash);
    }catch{/* Unmanaged projects can still reuse their local cache. */}
  }
  try{
    mkdirSync(parent,{recursive:true,mode:0o700});
    if(realpathSync(parent)!==parent||!statSync(parent).isDirectory())return;
    const root=join(parent,'dev-source');
    // Atomic mkdir is the lease. Concurrent workers, stale checkouts and
    // symlinks all keep their contents and force a disposable fallback.
    mkdirSync(root,{mode:0o700});
    return {root,cache:join(parent,'vite'),packages};
  }catch{return}
}

// A custom resolver or optimizer can fold local source into a dependency.
export function customOptimizer(config,project,packages){
  const opts=config.optimizeDeps;
  // Some frameworks include JSX runtimes explicitly. Only accept bare
  // imports resolved inside the same read-only package installation.
  for(const id of opts?.include??[]){
    if(!/^(@[\w.-]+\/)?[\w-][\w./-]*$/.test(id)||id.includes('..'))return true;
    try{
      if(!realpathSync(project.resolve(id)).startsWith(packages+sep))return true;
    }catch{return true}
  }
  return !!(opts?.esbuildOptions?.plugins?.length||
    opts?.rolldownOptions?.plugins||opts?.rolldownOptions?.output?.plugins||
    config.environments?.client?.optimizeDeps);
}
