import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {createRequire} from 'node:module';
import {projectVite} from '../scripts/vite-api.mjs';

for(const [file,body] of [
  ['index.cjs','const api={build(){},createServer(){}}; module.exports=Object.assign({},api)'],
  ['index.mjs','export function build(){} export function createServer(){}']
])test('load project Vite server and build from '+file,async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-vite-'));
  t.after(()=>rm(root,{recursive:true,force:true}));
  const dir=join(root,'node_modules/vite');
  await mkdir(dir,{recursive:true});
  await writeFile(join(dir,'package.json'),JSON.stringify({main:file}));
  await writeFile(join(dir,file),body);
  const vite=await projectVite(createRequire(join(root,'package.json')));
  assert.equal(typeof vite.createServer,'function');
  assert.equal(typeof vite.build,'function');
});
