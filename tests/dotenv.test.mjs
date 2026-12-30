import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdir,mkdtemp,readFile,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {rpc,request,asset} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const env={...process.env,VITE_LP_ARG:'from-process',LIVEPAGE_BROWSER_WARM:'0'};
async function fixture(t){
  const root=await mkdtemp(join(tmpdir(),'lp-env-'));
  t.after(()=>rm(root,{recursive:true,force:true,maxRetries:5}));
  await mkdir(join(root,'src'));
  await symlink(resolve('node_modules'),join(root,'node_modules'),'dir');
  const put=(name,text)=>writeFile(join(root,name),text);
  await put('package.json','{"type":"module","scripts":{"dev":"vite"}}');
  await put('package-lock.json','{}');
  await put('index.html','<script type="module" src="/src/main.ts"></script>');
  await put('src/main.ts','document.title=[import.meta.env.VITE_LP_TITLE,import.meta.env.VITE_LP_ARG,import.meta.env.VITE_LP_MODE].join("/")');
  await put('.env','VITE_LP_ARG=env-overridden\nVITE_LP_TITLE=base\nPRIVATE=secret-marker\n');
  await put('.env.local','export VITE_LP_TITLE="local # title" # secret-marker\n');
  await put('.env.production','VITE_LP_MODE=prod-only\n');
  await put('.env.development','VITE_LP_MODE=dev-only\n');
  const run=(...args)=>JSON.parse(execFileSync(bin,[...args,'--json'],{cwd:root,encoding:'utf8',env}));
  const serve=async args=>{
    const child=spawn(bin,['serve',root,...args],{env,stdio:['ignore','pipe','inherit']});
    t.after(()=>child.kill());
    return JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  };
  return {root,put,run,serve};
}
function check(text,mode){
  assert.match(text,/local # title/);
  assert.match(text,/from-process/);
  assert.match(text,new RegExp(mode+'-only'));
  assert.doesNotMatch(text,/secret-marker|env-overridden/);
}
test('native preview and build load public mode variables without a Vite worker',async t=>{
  const {root,run,serve}=await fixture(t);
  const session=await serve(['--entry','src/main.ts']);
  check(await (await fetch(session.url+'app.js')).text(),'dev');
  run('build','--entry','src/main.ts','--mode','client','--outDir','out');
  check(await readFile(join(root,'out/app.js'),'utf8'),'prod');
});
test('Vite pool carries public dotenv settings through preview, edits and export',async t=>{
  const {root,put,run,serve}=await fixture(t);
  const cache=()=>run('cache','--vite');
  const first=cache();
  assert.equal(cache().hit,true);
  await put('.env','PRIVATE=changed-secret\nVITE_LP_ARG=env-overridden\nVITE_LP_TITLE=base\n');
  assert.equal(cache().hit,true);
  await put('.env.production.local','VITE_LP_MODE=override\n');
  assert.notEqual(cache().digest,first.digest);
  await rm(join(root,'.env'),{force:true});
  await rm(join(root,'.env.local'));
  const admin=await serve(['--pool','--cache',first.path]);
  const w=await rpc(admin,'workspaces',{});
  const html=await (await fetch(w.url+'site/')).text();
  const js=new URL(html.match(/src="([^"]+)"/)[1],w.url+'site/');
  check(await (await fetch(js)).text(),'dev');
  const saved=await rpc(w,'editor/draft',{base:0,changes:{'src/main.ts':'document.body.textContent=import.meta.env.VITE_LP_TITLE+import.meta.env.VITE_LP_ARG+import.meta.env.VITE_LP_MODE'}});
  assert.equal(saved.savedRevision,1);
  check(await (await fetch(w.url+'site/src/main.ts')).text(),'dev');
  const bundle=await rpc(w,'build',{base:1,mode:'vite'});
  check(await asset(bundle,bundle.changed.find(x=>x.endsWith('.js'))),'prod');
  const source=await request(w,'GET editor/source.zip');
  assert.equal(source.status,200);
  assert.doesNotMatch(await source.text(),/secret-marker|changed-secret|VITE_LP_TITLE=|VITE_LP_MODE=/);
  assert.equal((await readFile(join(root,'.livepage/cache/.sources'))).includes('secret-marker'),false);
});
