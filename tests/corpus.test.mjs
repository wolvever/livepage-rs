import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,rmSync,symlinkSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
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
