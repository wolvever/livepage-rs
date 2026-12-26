// Vite resolves modules, globs and CSS on disk before load hooks run. Expose
// only the selected revision. Never copy the installed dependency tree.
import {mkdtempSync, mkdirSync, rmSync, symlinkSync, writeFileSync} from 'node:fs';
import {dirname, join, resolve, sep} from 'node:path';
import {tmpdir} from 'node:os';

export async function snapshot(files,binary,run){
  const original=process.cwd();
  const root=mkdtempSync(join(tmpdir(),'livepage-build-'));
  const cleanup=()=>rmSync(root,{recursive:true,force:true});
  process.once('exit',cleanup);
  function sync(next,binary){
    const encoded=new Set(binary);
    for(const [name,data] of Object.entries(next)){
      const dest=resolve(root,name);
      if(!dest.startsWith(root+sep)||name.split('/').includes('node_modules'))throw Error('invalid build path');
      if(data===null){rmSync(dest,{force:true});continue}
      mkdirSync(dirname(dest),{recursive:true});
      writeFileSync(dest,data,encoded.has(name)?'base64':'utf8');
    }
  }
  try{
    sync(files,binary);
    symlinkSync(join(original,'node_modules'),join(root,'node_modules'),'junction');
    process.chdir(root);
    return await run(root,sync);
  }finally{
    process.off('exit',cleanup);
    try{process.chdir(original)}finally{cleanup()}
  }
}
