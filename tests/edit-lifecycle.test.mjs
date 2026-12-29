import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,readFile,rm,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {test} from 'node:test';
import {request,rpc} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
async function workspace(t){
  const root=await mkdtemp(join(tmpdir(),'lp-edits-'));
  const path='index.html';
  await writeFile(join(root,path),'<h1>Ready</h1>');
  const child=spawn(bin,['serve',root,'--pool','--entry',path],{
    env:{...process.env,LIVEPAGE_STORE:join(root,'.store'),LIVEPAGE_BROWSER_WARM:'0'},
    stdio:['ignore','pipe','inherit']
  });
  const exited=once(child,'exit');
  t.after(async()=>{child.kill();await exited;await rm(root,{recursive:true,force:true,maxRetries:4})});
  const [line]=await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)});
  return rpc(JSON.parse(line),'workspaces',{});
}

test('an explicit empty source hash cannot disable the edit guard',async t=>{
  const w=await workspace(t);
  const edit={path:'index.html',old:'Ready',new:'Saved'};
  const reply=await request(w,'PATCH source',{...edit,if_sha256:''});
  assert.equal(reply.status,400);
  assert.equal((await rpc(w,'preview')).revision,0);
  assert.equal((await rpc(w,'PATCH source',edit)).savedRevision,1);
});

test('pool edits and dry runs honor the same source exclusions as disk edits',async t=>{
  const w=await workspace(t);
  for(const path of ['dist/app.js','target/index.html','public/app.js','src/node_modules/pkg/app.js','src/types.d.ts']){
    for(const dryRun of [true,false]){
      const changes={'index.html':'Changed',[path]:'export const value=1'};
      await assert.rejects(rpc(w,'editor/draft',{base:0,dryRun,changes}),/invalid source path/);
    }
  }
  assert.equal((await rpc(w,'preview')).revision,0);
});

test('a direct copy of an unchanged template file joins the writable mirror',async t=>{
  const w=await workspace(t);
  const {directory}=await rpc(w,'PUT editor/files',{paths:[]});
  const path='index.html';
  const file=join(directory,path);
  await writeFile(file,'<h1>Ready</h1>');
  const limit=Date.now()+3000;
  while(!(await rpc(w,'PUT editor/files',{paths:[]})).paths.includes(path)){
    assert.ok(Date.now()<limit,'watcher missed the new mirror path');
    await new Promise(resolve=>setTimeout(resolve,30));
  }
  const result=await rpc(w,'PATCH source',{path,old:'Ready',new:'Saved',base:0});
  assert.equal(result.savedRevision,1);
  assert.equal(await readFile(file,'utf8'),'<h1>Saved</h1>');
});
