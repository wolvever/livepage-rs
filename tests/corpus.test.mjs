import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdirSync,mkdtempSync,readFileSync,rmSync,symlinkSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {stage} from '../bench/stage.mjs';
import {inventory,projects,verify} from '../bench/corpus.mjs';

test('evaluation uses distinct pinned projects and relative app paths',()=>{
  assert(projects.length>=20&&projects.length<=50);
  assert.equal(new Set(projects.map(p=>p.repo.toLowerCase())).size,projects.length);
  assert(new Set(projects.map(p=>p.stack)).size>=10);
  for(const p of projects) {
    assert.match(p.repo,/^[\w.-]+\/[\w.-]+$/);
    assert.match(p.sha,/^[0-9a-f]{40}$/);
    assert.match(p.tree,/^[0-9a-f]{64}$/);
    for(const name of [p.repo,p.root,p.sample]){
      assert(!name.startsWith('/')&&!name.includes('\\')&&!name.split('/').includes('..'));
    }
    if(p.stack!=='HTML')assert(p.dev&&p.build);
  }
});

test('corpus integrity covers source and symlinks without following them',t=>{
  const root=mkdtempSync(join(tmpdir(),'lp-corpus-'));
  t.after(()=>rmSync(root,{force:true,recursive:true}));
  const sample='main.js';
  writeFileSync(join(root,sample),'original');
  writeFileSync(join(root,'package.json'),'{"scripts":{"dev":"vite","build":"vite build"}}');
  if(process.platform!=='win32')symlinkSync('missing',join(root,'link'));
  const p={repo:'org/app',sample,root:'.',dev:'dev',build:'build',tree:inventory(root).tree};
  const {files,links}=verify(root,p);
  assert.equal(files,2);
  assert.equal(links,process.platform==='win32'?0:1);
  assert.throws(()=>verify(root,{...p,dev:'start'}),/missing script/);
  writeFileSync(join(root,sample),'modified');
  assert.throws(()=>verify(root,p),/differs/);
});

test('NFS staging charges one source archive and edits stay local',async t=>{
  const root=mkdtempSync(join(tmpdir(),'lp-stage-'));
  t.after(()=>rmSync(root,{force:true,recursive:true}));
  const source=join(root,'source'),dest=join(root,'app');
  mkdirSync(source);
  writeFileSync(join(source,'app.js'),'original');
  writeFileSync(join(source,'.env.example'),'sample');
  const io=await stage(source,dest,root);
  assert.equal(io.files,2);
  assert.deepEqual([io.metadata,io.reads,io.writes],[1,1,0]);
  assert.ok(io.readBytes>0&&io.transferMs>=19);
  assert.equal(readFileSync(join(dest,'.env.example'),'utf8'),'sample');
  writeFileSync(join(dest,'app.js'),'edit');
  assert.equal(readFileSync(join(source,'app.js'),'utf8'),'original');
});

test('the growth fixture adds only the requested modules and uses each in its checksum',async t=>{
  const {grow}=await import('../bench/growth.mjs');
  const root=mkdtempSync(join(tmpdir(),'lp-growth-'));
  t.after(()=>rmSync(root,{recursive:true,force:true}));
  const file=join(root,'Page.tsx'),source='export default ()=><h3>Starter</h3>';
  writeFileSync(file,source);
  assert.equal(grow(file,0),'');
  assert.equal(readFileSync(file,'utf8'),source);
  assert.equal(grow(file,500),' · checksum 125250');
  assert.equal(inventory(root,false).files,501);
  const text=readFileSync(file,'utf8');
  for(let i=1;i<=500;i++){
    assert.ok(text.includes(`import item${i} from "./growth/item${i}";`));
    assert.ok(text.includes(`item${i}(input)`));
  }
});
