// Tests and benchmarks must never persist agent changes into tracked examples.
import {cp, mkdtemp, symlink, rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve, join} from 'node:path';

export async function exampleCopy(example) {
  const root=await mkdtemp(join(tmpdir(),'livepage-example-'));
  await cp(example,root,{recursive:true,filter:path=>!path.includes('.livepage')});
  await symlink(resolve('node_modules'),join(root,'node_modules'),'dir');
  return {root, remove:()=>rm(root,{recursive:true,force:true})};
}
