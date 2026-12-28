// Build the touch fixture into a separate Expo project. Metro serves only
// generated files, with no LivePage session or editor credentials.
import {execFileSync} from 'node:child_process';
import {cp,mkdir,mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {resolve,join} from 'node:path';
import {tmpdir} from 'node:os';
import {fileURLToPath} from 'node:url';
import {generate} from './generate.mjs';
import {cases} from './round4.mjs';

if(!process.argv[2])throw Error('Use mobile.mjs NEW_DIRECTORY');
const out=resolve(process.argv[2]);
const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const root=await mkdtemp(join(tmpdir(),'lp-webview-'));
try{
  await mkdir(out);
  await cp(new URL('./expo/',import.meta.url),out,{recursive:true,filter:p=>!p.endsWith('/node_modules')});
  const api={source:`const url=location.origin+'/fixture/data';
    export const load=()=>fetch(url).then(r=>r.json());
    export const save=value=>fetch(url,{method:'POST',body:String(value)}).then(r=>r.text());`};
  const app=generate(cases[3],api);
  await mkdir(join(root,'src'));
  for(const [path,data] of Object.entries(app.files))await writeFile(join(root,path),data);
  await cp(new URL('package.json',import.meta.url),join(root,'package.json'));
  await symlink(fileURLToPath(new URL('node_modules',import.meta.url)),join(root,'node_modules'),'dir');
  execFileSync(bin,['build',root,'--vite','--base','./','--outDir',join(out,'fixture')],{stdio:'inherit'});
}finally{
  await rm(root,{recursive:true,force:true});
}
