// Stage a single immutable source archive before starting an upstream tool.
// Only the archive lives on the mock mount. Its unpacked tree stays local.
import {execFileSync,spawnSync} from 'node:child_process';
import {mkdirSync,readFileSync,unlinkSync} from 'node:fs';
import {dirname,join} from 'node:path';
import {setTimeout as sleep} from 'node:timers/promises';
import {inventory} from './corpus.mjs';

export async function stage(source,dest,temp){
  const archive=join(temp,'source.tar.gz');
  const {files,bytes,links}=inventory(source,false);
  execFileSync('tar',['-czf',archive,'-C',source,'.'],{env:{...process.env,COPYFILE_DISABLE:'1'}});
  const start=performance.now();
  await sleep(20);
  const data=readFileSync(archive);
  await sleep(Math.ceil(data.length/5000));
  const transferMs=+(performance.now()-start).toFixed(1);
  const unpack=performance.now();
  mkdirSync(dest,{recursive:true});
  execFileSync('tar',['-xzf','-','-C',dest],{input:data});
  const unpackMs=+(performance.now()-unpack).toFixed(1);
  unlinkSync(archive);
  return {files,bytes,links,metadata:1,reads:1,readBytes:data.length,writes:0,transferMs,unpackMs};
}

// The Vite path has a native content-addressed cache. Charge the transfer
// once and keep the same mock active through all subsequent workspace edits.
export function prefetch(bin,app,snapshot,cache){
  const env={LIVEPAGE_NFS_MODE:'delay',LIVEPAGE_NFS_ROOT:dirname(snapshot.path),
    LIVEPAGE_SNAPSHOT_CACHE:cache,LIVEPAGE_SNAPSHOT_DIGEST:snapshot.digest};
  const t=performance.now();
  const run=spawnSync(bin,['cache',app,'--snapshot',snapshot.path,'--json'],{
    env:{...process.env,...env},encoding:'utf8',timeout:120000});
  const transferMs=+(performance.now()-t).toFixed(1);
  if(run.status!==0)throw Error(run.error?.message||run.stdout||run.stderr);
  const line=run.stderr.split('\n').find(s=>s.startsWith('livepage-io '));
  if(!line)throw Error('Build livepage with --features bench-nfs');
  const io=JSON.parse(line.slice(12));
  if(!io.delay||io.metadata!==1||io.readBytes!==snapshot.bytes||JSON.parse(run.stdout).hit)
    throw Error('expected one uncached snapshot transfer');
  return {env,io:{...io,transferMs}};
}
