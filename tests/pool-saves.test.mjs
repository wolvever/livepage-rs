import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdir,mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {setTimeout as wait} from 'node:timers/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {rpc} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

test('a pool commits a staggered helper and importer together and recovers both after a crash',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'lp-pool-saves-'));
  const stops=[];
  t.after(async()=>{
    for(const stop of stops)await stop();
    await rm(dir,{recursive:true,force:true,maxRetries:4});
  });
  const app=join(dir,'app'),entry='src/main.tsx',helper='src/lib/new.ts';
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  const put=(name,value)=>writeFile(join(app,name),value);
  await put('package.json','{"type":"module"}');
  await put('package-lock.json','{}');
  await put('index.html','<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  const code=(imports,value)=>`import {createRoot} from 'react-dom/client';${imports}
    createRoot(document.getElementById('root')).render(<h1>{${value}}</h1>);`;
  await put(entry,code('',0));
  const pack=JSON.parse(execFileSync(bin,['cache',app,'--vite','--json']));
  const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_VITE_WARM:'0',LIVEPAGE_STORE:join(dir,'state'),PATH:''};
  async function start(){
    const child=spawn(bin,['serve',app,'--cache',pack.path,'--pool'],{env,stdio:['ignore','pipe','inherit']});
    const stop=async()=>{if(child.exitCode===null&&!child.signalCode){child.kill('SIGKILL');await once(child,'exit')}};
    stops.push(stop);
    const pool=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
    return {pool,stop};
  }
  const {pool,stop}=await start();
  const w=await rpc(pool,'workspaces',{files:[entry]});
  const other=await rpc(pool,'workspaces',{files:[entry]});
  await mkdir(join(w.directory,'src/lib'));
  await wait(80);
  const helperText='export function sum(x:number){return x+5}';
  await writeFile(join(other.directory,'src/standalone.ts'),helperText);
  await writeFile(join(w.directory,helper),helperText);
  await wait(18);
  const entryText=code("import {sum} from './lib/new';",'sum(2)');
  await writeFile(join(w.directory,entry),entryText);
  for(let i=0;i<200;i++){
    if((await rpc(w,'GET source',{path:entry})).source===entryText)break;
    await wait(15);
  }
  assert.equal((await rpc(w,'GET source',{path:entry})).source,entryText);
  const saved=await rpc(w,'preview',{});
  assert.equal(saved.savedRevision,1,saved.error);
  assert.equal(saved.revision,1);
  // A separate checkout gets no importer. Its pending helper still commits.
  for(let i=0;i<200;i++){
    if((await rpc(other,'preview',{})).savedRevision===1)break;
    await wait(15);
  }
  assert.equal((await rpc(other,'GET source',{path:'src/standalone.ts'})).source,helperText);
  assert.equal((await rpc(other,'preview',{})).savedRevision,1);
  await stop();
  const resumed=await rpc((await start()).pool,'workspaces',{id:w.id});
  assert.equal((await rpc(resumed,'GET source',{path:entry})).source,entryText);
  assert.equal((await rpc(resumed,'GET source',{path:helper})).source,helperText);
  assert.equal((await rpc(resumed,'preview',{})).savedRevision,1);
});
