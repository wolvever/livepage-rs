// A pod may supply a fresh private overlay of a prepared, read-only layer.
// The owner of the mount owns its lifetime. Never remove a mounted directory.
import {constants,cpSync,mkdtempSync,mkdirSync,rmSync,symlinkSync,writeFileSync,readFileSync,realpathSync,lstatSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {dirname,join,resolve,sep} from 'node:path';
import {tmpdir} from 'node:os';

export async function snapshot(files,binary,run,mount,overlay,retain,lease){
  const original=process.cwd();
  const root=lease?.root??(overlay?join(overlay.slot,'app'):mount?realpathSync(mount):realpathSync(mkdtempSync(join(tmpdir(),'livepage-build-'))));
  const cleanup=()=>{if(!mount)rmSync(root,{recursive:true,force:true})};
  process.once('exit',cleanup);
  function sync(next,binary,fresh=false){
    const encoded=new Set(binary);
    const directories=new Set([root]);
    for(const [name,data] of Object.entries(next)){
      const dest=resolve(root,name);
      const dotenv=/^\.env(?:\.(?:development|production))?(?:\.local)?$/.test(name);
      if(!dest.startsWith(root+sep)||!dotenv&&name.split('/').some(s=>s==='node_modules'||s.startsWith('.')))throw Error('invalid build path');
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
    if(overlay){
      // FICLONE uses shared file extents on APFS, Btrfs and XFS. Node
      // falls back to copying bytes on filesystems without reflinks.
      cpSync(overlay.layer,root,{recursive:true,mode:constants.COPYFILE_FICLONE,
        filter:path=>path!==join(overlay.layer,'.livepage-layer')});
    }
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
    sync(changes,binary,!mount&&!overlay);
    symlinkSync(join(original,'node_modules'),join(root,'node_modules'),'junction');
    process.chdir(root);
    const result=await run(root,sync);
    if(retain)Object.assign(retain,{root,sync,close(){process.off('exit',cleanup);cleanup()}});
    return result;
  }finally{
    process.chdir(original);
    if(!retain?.close){process.off('exit',cleanup);cleanup()}
  }
}
