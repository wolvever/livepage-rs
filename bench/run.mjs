// Benchmark only the pinned corpus. A matching tree is required before running project code.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {constants,cpSync,existsSync,mkdtempSync,readFileSync,rmSync,symlinkSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {parseArgs} from 'node:util';
import {checkout,inventory,projects,verify} from './corpus.mjs';

const {positionals:[dir,...names],values}=parseArgs({allowPositionals:true,options:{
  build:{type:'boolean'},browser:{type:'string'},deps:{type:'string'}
}});
assert(dir,'npm run bench -- CORPUS [owner/repo ...] [--build] [--browser ENGINE] [--deps DIR]');
const selected=names.length?names.map(name=>{
  const p=projects.find(p=>p.repo===name);
  assert(p,'Unknown corpus project '+name);
  return p;
}):projects;

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const elapsed=start=>+(performance.now()-start).toFixed(3);

function readCost(root,p) {
  const actual=verify(root,p);
  const file=join(root,p.root,p.sample);
  const all=[],one=[];
  // Same warm file cache. Exclude integrity hashing and all browser work.
  for(let i=0;i<5;i++) {
    const start=performance.now();
    inventory(root,false);
    all.push(elapsed(start));
    for(let j=0;j<10;j++) {
      const start=performance.now();
      readFileSync(file);
      one.push(elapsed(start));
    }
  }
  const median=a=>a.sort((a,b)=>a-b)[Math.ceil(a.length/2)-1];
  return {files:actual.files,bytes:actual.bytes,links:actual.links,
    sampleBytes:readFileSync(file).length,readAllMs:median(all),readOneMs:median(one)};
}

function build(app,out) {
  const start=performance.now();
  const r=spawnSync(bin,['build',app,'--outDir',out,'--json'],{encoding:'utf8',timeout:60000});
  const ms=elapsed(start);
  if(r.error?.code==='ENOENT')throw r.error;
  const error=r.error?.message||r.stderr||r.stdout;
  return r.status===0?{status:'emitted',ms}:{status:'error',ms,error:error.trim().slice(0,300)};
}

async function evaluate(p) {
  const root=checkout(resolve(dir),p);
  const record={repo:p.repo,sha:p.sha,stack:p.stack,...readCost(root,p)};
  if(!values.build&&!values.browser)return record;
  const deps=values.deps&&resolve(values.deps,p.repo,'node_modules');
  const installed=!!deps&&existsSync(deps);
  record.dependencies=installed?'provided':p.stack==='HTML'?'static':'absent';
  const scratch=mkdtempSync(join(tmpdir(),'lp-eval-'));
  try {
    const copy=join(scratch,'checkout');
    cpSync(root,copy,{recursive:true,verbatimSymlinks:true,mode:constants.COPYFILE_FICLONE});
    const app=join(copy,p.root);
    if(installed)symlinkSync(deps,join(app,'node_modules'),'junction');
    if(values.build)record.build=build(app,join(scratch,'out'));
    if(values.browser){
      const {measure}=await import('./browser.mjs');
      record.browser=await measure(p,app,values.browser,bin);
    }
    return record;
  } finally { rmSync(scratch,{recursive:true,force:true}) }
}

for(const p of selected) {
  try {
    const record=await evaluate(p);
    console.log(JSON.stringify(record));
    if(record.build?.status==='error'||record.browser?.status==='error')process.exitCode=1;
  }
  catch(e) {
    console.log(JSON.stringify({repo:p.repo,sha:p.sha,error:e.message}));
    process.exitCode=1;
  }
}
