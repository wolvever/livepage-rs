// A pod may supply a fresh private overlay of a prepared, read-only layer.
// The owner of the mount owns its lifetime. Never remove a mounted directory.
import {mkdtempSync,mkdirSync,rmSync,symlinkSync,writeFileSync,readFileSync,realpathSync,lstatSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {dirname,join,resolve,sep} from 'node:path';
import {tmpdir} from 'node:os';

export async function snapshot(files,binary,run,mount){
  const original=process.cwd();
  const root=mount?realpathSync(mount):mkdtempSync(join(tmpdir(),'livepage-build-'));
  const cleanup=()=>{if(!mount)rmSync(root,{recursive:true,force:true})};
  process.once('exit',cleanup);
  function sync(next,binary,fresh=false){
    const encoded=new Set(binary);
    const directories=new Set([root]);
    for(const [name,data] of Object.entries(next)){
      const dest=resolve(root,name);
      if(!dest.startsWith(root+sep)||name.split('/').some(s=>s==='node_modules'||s.startsWith('.')))throw Error('invalid build path');
      if(!fresh)for(let p=dest;p!==root;p=dirname(p))
        if(lstatSync(p,{throwIfNoEntry:false})?.isSymbolicLink())throw Error('symlink in build path');
      if(data===null){rmSync(dest,{force:true});continue}
      const dir=dirname(dest);
      if(!directories.has(dir)){
        mkdirSync(dir,{recursive:true});
        directories.add(dir);
      }
      writeFileSync(dest,data,encoded.has(name)?'base64':'utf8');
    }
  }
  try{
    let changes=files;
    if(mount){
      if(root===original)throw Error('the private overlay must be separate from the checkout');
      const index=JSON.parse(readFileSync(join(root,'.livepage-layer'),'utf8'));
      writeFileSync(join(root,'.livepage-claimed'),'',{flag:'wx'});
      changes=Object.create(null);
      for(const [name,data] of Object.entries(files))
        if(index[name]!==createHash('sha256').update(data).digest('hex'))changes[name]=data;
      for(const name of Object.keys(index))if(!Object.hasOwn(files,name))changes[name]=null;
    }
    sync(changes,binary,!mount);
    symlinkSync(join(original,'node_modules'),join(root,'node_modules'),'junction');
    process.chdir(root);
    return await run(root,sync);
  }finally{
    process.off('exit',cleanup);
    try{process.chdir(original)}finally{cleanup()}
  }
}
