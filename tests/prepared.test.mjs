import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,mkdir,symlink,writeFile,readFile,rm,cp,stat,readdir} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {chromium} from 'playwright-core';
import {snapshot} from '../scripts/snapshot.mjs';
import {checks} from '../bench/checks.mjs';
import {projects} from '../bench/corpus.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const env={...process.env,LIVEPAGE_BROWSER_WARM:'0'};
const run=(argv,options={})=>JSON.parse(execFileSync(bin,[...argv,'--json'],{env,encoding:'utf8',...options}));
async function fixture(t){
  const dir=await mkdtemp(join(tmpdir(),'lp-prepared-'));
  // The stopped Node worker can finish writing its bytecode cache on exit.
  t.after(()=>rm(dir,{recursive:true,force:true,maxRetries:4}));
  const app=join(dir,'app'),layer=join(dir,'layer'),mount=join(dir,'mounted');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  await writeFile(join(app,'package.json'),JSON.stringify({type:'module',scripts:{dev:'vite',build:'vite build'}}));
  await writeFile(join(app,'package-lock.json'),'{}');
  // Some integrations print progress directly, bypassing console.log.
  await mkdir(join(app,'vite'));
  await mkdir(join(app,'locales'));
  await writeFile(join(app,'locales/en.yml'),'hello: welcome');
  await writeFile(join(app,'vite/config.mts'),"import {readFileSync} from 'node:fs'; readFileSync('locales/en.yml'); export default {}");
  await writeFile(join(app,'vite.config.mjs'),"process.stdout.write('config loaded\\n'); export {default} from './vite/config.mts'");
  await writeFile(join(app,'index.html'),'<h1></h1><script type="module" src="/src/main.ts"></script>');
  const file=join(app,'src/main.ts');
  await writeFile(file,'document.querySelector("h1").textContent="Before"');
  return {app,layer,mount,file};
}
async function launch(app,args=[],overrides={}){
  const child=spawn(bin,['dev',app,'--json',...args],{detached:true,env:{...env,...overrides},stdio:['ignore','pipe','inherit']});
  const stop=async()=>{
    if(child.exitCode!==null||child.signalCode!==null)return;
    const done=once(child,'exit');
    process.kill(-child.pid,'SIGTERM');
    await done;
  };
  try{
    const [line]=await once(child.stdout,'data',{signal:AbortSignal.timeout(30000)});
    const [status]=JSON.parse(line);
    assert(!status.error,status.error);
    return {url:status.url,stop};
  }catch(e){await stop();throw e}
}
test('each pinned project has a concrete visibility check',()=>{
  assert.deepEqual(Object.keys(checks).sort(),projects.map(p=>p.repo).sort());
  for(const [,file,text] of Object.values(checks))assert(file&&text&&!file.includes('..'));
});

test('prepared page starts without Node and rejects changed source, lock and corrupted cache',async t=>{
  const {app,file}=await fixture(t);
  run(['cache',app,'--vite']);
  const reused=run(['cache',app,'--vite'],{env:{...env,PATH:''}});
  assert.equal(reused.hit,true);
  assert.throws(()=>run(['cache',app,'--vite','--refresh'],{env:{...env,PATH:''}}));
  const launchNoNode=()=>launch(app,['--vite'],{PATH:''});
  const cached=await launchNoNode();
  try {
    const [again]=run(['dev',app,'--vite','-d']);
    assert.equal(again.url,cached.url);
    assert.equal(again.prepared,true);
    assert.match(await (await fetch(cached.url)).text(),/<iframe data-livepage/);
    assert.equal((await fetch(new URL('/site/',cached.url))).status,200);
  }
  finally{await cached.stop()}
  for(const path of [file,join(app,'package-lock.json'),reused.path]){
    const bytes=await readFile(path);
    await writeFile(path,'changed');
    await assert.rejects(launchNoNode);
    await writeFile(path,bytes);
  }
});

test('a single cache command populates one reusable file and rejects a redirected parent',async t=>{
  const {app,layer}=await fixture(t);
  const local=join(app,'.livepage');
  await mkdir(layer);
  await symlink(layer,local,'dir');
  assert.throws(()=>run(['cache',app],{stdio:'pipe'}),e=>/symlink/.test(JSON.parse(e.stdout).error));
  await rm(local);
  const first=run(['cache',app]);
  assert.equal(first.path,join(local,'cache',first.digest+'.lp'));
  const again=run(['cache',app],{env:{...env,PATH:''}});
  assert.equal(again.hit,true);
  assert.equal(again.path,first.path);
  await assert.rejects(stat(join(local,'cache','vite-page')),{code:'ENOENT'});
});

test('a private layer leaves unchanged files alone and switches the first page to live Vite on edit',async t=>{
  const {app,layer,mount,file}=await fixture(t);
  run(['cache',app,'--vite','--layer',layer]);
  // A disposable copy exercises the mounted directory contract without privileges.
  await cp(layer,mount,{recursive:true});
  const original=(await stat(join(mount,'index.html'))).mtimeMs;
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  const s=await launch(app,['--vite'],{LIVEPAGE_VITE_MOUNT:mount});
  try {
    await page.goto(s.url);
    const frame=page.frameLocator('iframe[data-livepage]');
    await frame.getByText('Before',{exact:true}).waitFor({timeout:8000});
    await page.evaluate(()=>{window.shell='same'});
    for(const text of ['First','Second']){
      await writeFile(file,'document.querySelector("h1").textContent="'+text+'"');
      await frame.getByText(text,{exact:true}).waitFor({timeout:12000});
    }
    assert.equal(await page.evaluate(()=>window.shell),'same');
    assert.equal((await stat(join(mount,'index.html'))).mtimeMs,original);
    assert.match(await readFile(join(mount,'src/main.ts'),'utf8'),/Second/);
    assert.match(await readFile(join(layer,'src/main.ts'),'utf8'),/Before/);
    await assert.rejects(snapshot({},[],()=>{},mount),/EEXIST/);
  } finally {await s.stop()}
});

test('foreground project scripts use the mounted checkout directly',async t=>{
  const {app,file}=await fixture(t);
  const out=run(['build',app,'--project']);
  assert.equal(out.output,'dist');
  assert((await readFile(join(app,'dist/index.html'),'utf8')).includes('assets'));
  const worker=await launch(app,['--project']);
  try{
    const get=async()=>await (await fetch(new URL('/src/main.ts',worker.url))).text();
    assert.match(await get(),/Before/);
    await writeFile(file,'document.title="Live"');
    for(let i=0;i<60;i++){
      if((await get()).includes('Live'))return;
      await new Promise(r=>setTimeout(r,50));
    }
    assert.fail('mounted file did not update');
  }finally{await worker.stop()}
});

test('the shared Vite page remains immutable when two workspace workers diverge',async t=>{
  const {app}=await fixture(t);
  run(['cache',app,'--vite']);
  const {rpc}=await import('./http.mjs');
  const child=spawn(bin,['serve',app,'--pool','--vite'],{
    env:{...env,LIVEPAGE_MAX_FRAMEWORKS:'1',LIVEPAGE_STORE:join(app,'.livepage-store')},
    stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)}))[0]);
  const a=await rpc(admin,'workspaces',{});
  const b=await rpc(admin,'workspaces',{});
  const shell=await (await fetch(a.url)).text();
  assert.match(shell,/id="lp-first"/);
  assert(!shell.includes('src="./app.js"'));
  const initial=await (await fetch(a.url+'site/')).text();
  assert(initial.includes('assets/'));
  const changed=await rpc(a,'editor/draft',{base:0,changes:{'src/main.ts':'document.title="Only A"'}});
  assert.equal(changed.savedRevision,1);
  assert.match(await (await fetch(a.url+'site/src/main.ts')).text(),/Only A/);
  assert.equal(await (await fetch(b.url+'site/')).text(),initial);
  const blocked=await rpc(b,'editor/draft',{base:0,changes:{'src/main.ts':'document.title="Only B"'}});
  assert.match(blocked.error,/limit reached/);
  assert.equal(await (await fetch(b.url+'site/')).text(),initial);
});

test('stopping a project also closes the process started by npm',async t=>{
  const {app}=await fixture(t);
  await writeFile(join(app,'package.json'),JSON.stringify({scripts:{dev:'node app.cjs'}}));
  await writeFile(join(app,'app.cjs'),"require('node:http').createServer((q,s)=>s.end('running')).listen(+process.env.PORT,'127.0.0.1')");
  const child=spawn(bin,['dev',app,'--project','--json'],{env,detached:true,stdio:['ignore','pipe','inherit']});
  t.after(()=>{try{process.kill(-child.pid,'SIGTERM')}catch(e){if(e.code!=='ESRCH')throw e}});
  const [data]=await once(child.stdout,'data',{signal:AbortSignal.timeout(30000)});
  const [{url}]=JSON.parse(data);
  const get=()=>fetch(url,{headers:{Connection:'close'}});
  assert.equal(await (await get()).text(),'running');
  const done=once(child,'exit');
  child.kill();
  await done;
  await assert.rejects(get);
});

test('Vite preserves binary assets and manifests in the prepared site and release',async t=>{
  const {app}=await fixture(t);
  await writeFile(join(app,'vite.config.mjs'),`export default {plugins:[{
    name:'binary-example',generateBundle(){
      this.emitFile({type:'asset',fileName:'tiny@locale.woff2',source:new Uint8Array([0,255,1,254])});
      this.emitFile({type:'asset',fileName:'site.webmanifest',source:'{}'});
    }
  }]}`);
  run(['cache',app,'--vite']);
  const result=run(['build',app,'--vite']);
  assert(result.output);
  const expected=Buffer.from([0,255,1,254]);
  assert.deepEqual(await readFile(join(app,'dist/tiny@locale.woff2')),expected);
  const s=await launch(app,['--vite'],{PATH:''});
  try{
    const asset=await fetch(new URL('/site/tiny@locale.woff2',s.url));
    assert.equal(asset.headers.get('content-type'),'font/woff2');
    const tag=asset.headers.get('etag');
    assert(tag);
    const revalidate=value=>fetch(asset.url,{headers:{'If-None-Match':value}});
    assert.equal((await revalidate(tag)).status,304);
    assert.equal((await revalidate('"other"')).status,200);
    assert.deepEqual(Buffer.from(await asset.arrayBuffer()),expected);
    assert.equal(await (await fetch(new URL('/site/site.webmanifest',s.url))).text(),'{}');
  }finally{await s.stop()}
});

test('project readiness waits for HTTP after a transient port check',async t=>{
  const {app}=await fixture(t);
  await writeFile(join(app,'package.json'),JSON.stringify({scripts:{dev:'node app.cjs'}}));
  await writeFile(join(app,'app.cjs'),`
    const port=+process.env.PORT;
    const probe=require('node:net').createServer(s=>s.destroy());
    probe.listen(port,'127.0.0.1',()=>setTimeout(()=>probe.close(()=>{
      require('node:http').createServer((q,s)=>{
        if(!q.url.startsWith('/'))process.exit(2);
        s.end('ready');
      }).listen(port,'127.0.0.1');
    }),250));
  `);
  const worker=await launch(app,['--project']);
  try{assert.equal(await (await fetch(worker.url)).text(),'ready')}
  finally{await worker.stop()}
});

test('private Vite snapshots deliver create, change and delete to glob importers', async t=>{
  const {app,file}=await fixture(t);
  await writeFile(file,`const items=import.meta.glob('./item*.ts',{eager:true,import:'default'});
    document.querySelector('h1').textContent='items:'+Object.values(items).join(',');`);
  const worker=await launch(app,['--vite']);
  t.after(worker.stop);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(worker.url);
  const frame=page.frameLocator('iframe[data-livepage]');
  const check=text=>frame.getByText('items:'+text,{exact:true}).waitFor({timeout:6000});
  await check('');
  const item=join(app,'src/item.ts');
  await writeFile(item,"export default 'before'");
  await check('before');
  await writeFile(item,"export default 'after'");
  await check('after');
  await rm(item);
  await check('');
});

test('framework commands reject placeholder scripts that only echo instructions',async t=>{
  const {app}=await fixture(t);
  await writeFile(join(app,'package.json'),JSON.stringify({scripts:{build:'echo "use lint instead"'}}));
  assert.throws(()=>run(['build',app,'--project']),e=>e.stdout.includes('placeholder'));
});

test('a history router without a base starts at / in both prepared and live Vite',async t=>{
  const {app,file}=await fixture(t);
  await writeFile(file,`import {createWebHistory} from './history';
    document.querySelector('h1').textContent=createWebHistory();`);
  await writeFile(join(app,'src/history.ts'),'export function createWebHistory(){return location.pathname}');
  run(['cache',app,'--vite']);
  const worker=await launch(app,['--vite']);
  t.after(worker.stop);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(worker.url);
  const title=page.frameLocator('iframe[data-livepage]').locator('h1');
  assert.equal(await title.innerText({timeout:6000}),'/');
  await page.locator('iframe[data-livepage]').evaluate(el=>{el.src='/orders/42?tab=items'});
  await title.getByText('/orders/42',{exact:true}).waitFor({timeout:6000});
  for(const path of ['/orders/42','/v2/missing','/orders/missing.js']){
    assert.equal((await fetch(new URL(path,worker.url))).status,path.startsWith('/v2/')?401:404);
  }
  await writeFile(join(app,'src/history.ts'),'export function createWebHistory(){return "live:"+location.pathname}');
  await title.getByText('live:/orders/42',{exact:true}).waitFor({timeout:8000});
});

test('stopping a dev process group removes the private Vite tree',{skip:process.platform==='win32'},async t=>{
  const {app}=await fixture(t);
  const tmp=join(app,'..','tmp');
  await mkdir(tmp);
  const trees=async()=>[...(await readdir(tmp)).filter(p=>p.startsWith('livepage-build-')),
    ...(await readdir(join(app,'.livepage'))).filter(p=>p==='dev-source')];
  const worker=await launch(app,['--vite'],{TMPDIR:tmp,LIVEPAGE_CACHE_DIR:''});
  try{assert.deepEqual(await trees(),['dev-source'])}
  finally{await worker.stop()}
  for(let i=0;i<100&&(await trees()).length;i++)await new Promise(resolve=>setTimeout(resolve,20));
  assert.deepEqual(await trees(),[]);
});

test('prepared releases survive process restart and invalidate on an equal length edit',async t=>{
  const {app,file}=await fixture(t);
  run(['cache',app,'--vite']);
  assert((await stat(join(app,'.livepage/cache/.sources'))).size>0);
  const build=()=>run(['build',app,'--vite','--outDir','second'],{env:{...env,PATH:''}});
  run(['build',app,'--vite']);
  build();
  const doc=async name=>readFile(join(app,name,'index.html'),'utf8');
  assert.equal(await doc('dist'),await doc('second'));
  assert(!(await doc('second')).includes('/site/'));
  await rm(join(app,'second'),{recursive:true});
  await writeFile(file,'document.querySelector("h1").textContent="Change"');
  assert.throws(build);
  await writeFile(join(app,'.livepage/cache/.sources'),'damaged');
  run(['build',app,'--vite','--outDir','second']);
  assert.notEqual(await doc('dist'),await doc('second'));
});

test('a static React child update executes in a prepared Vite chunk without Node',async t=>{
  const {app}=await fixture(t);
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.jsx"></script>');
  const source=`import {createRoot} from 'react-dom/client';
    createRoot(document.getElementById('root')).render(<h2>Prepared title</h2>)`;
  const file=join(app,'src/main.jsx');
  await writeFile(file,source);
  await writeFile(join(app,'vite.config.mjs'),"export default {esbuild:{jsx:'automatic'}}");
  run(['cache',app,'--vite']);
  const s=await launch(app,['--vite'],{PATH:''});
  t.after(s.stop);
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  await page.goto(s.url);
  const frame=page.frameLocator('iframe[data-livepage]');
  await frame.getByText('Prepared title',{exact:true}).waitFor({timeout:6000});
  await writeFile(file,source.replace('Prepared title','New heading'));
  await frame.getByText('New heading',{exact:true}).waitFor({timeout:6000});
  await page.reload();
  await frame.getByText('New heading',{exact:true}).waitFor({timeout:6000});
});

test('a cached React pool keeps labels, logic and imports on the prepared page',async t=>{
  const {app}=await fixture(t);
  const {rpc,request}=await import('./http.mjs');
  const modules=join(app,'node_modules');
  await rm(modules); // Replace only the fixture's symlink.
  await mkdir(modules);
  for(const dep of ['vite','react','react-dom'])
    await symlink(resolve('node_modules',dep),join(modules,dep),'junction');
  for(const [id,code] of Object.entries({
    '@vitejs/plugin-react':"export default ()=>({name:'react',config:()=>({oxc:{jsx:{runtime:'automatic'}}})})",
    'vite-plugin-svgr':"export default ()=>({name:'svg'})",
    'miaoda-sc-plugin':"export const makeTagger=()=>({name:'tag',apply:'serve'})"
  })){
    const dir=join(modules,id);
    await mkdir(dir,{recursive:true});
    await writeFile(join(dir,'package.json'),JSON.stringify({name:id,type:'module',main:'index.js'}));
    await writeFile(join(dir,'index.js'),code);
  }
  const config=`import {defineConfig} from 'vite';import path from 'node:path';
    import react from '@vitejs/plugin-react';import svg from 'vite-plugin-svgr';
    import {makeTagger as tag} from 'miaoda-sc-plugin';
    export default defineConfig({plugins:[tag(),react(),svg({svgrOptions:{icon:true,exportType:'named',namedExport:'ReactComponent'}})],
      resolve:{alias:{'@':path.resolve(import.meta.dirname,'./src')}},optimizeDeps:{include:['react']}})`;
  await writeFile(join(app,'vite.config.mjs'),config);
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  await writeFile(join(app,'src/main.tsx'),"import React from 'react';import {createRoot} from 'react-dom/client';import App from './App';globalThis.__lpWarm=()=>new Promise(()=>{});createRoot(document.getElementById('root')).render(<App/>)");
  const name='src/App.tsx';
  const code=text=>"export default function App(){return <div><input/><h2>"+text+"</h2></div>}";
  await writeFile(join(app,name),code('Before'));
  await writeFile(join(app,'src/existing.ts'),'export function plus(n:number){return n+1}');
  const pack=run(['cache',app,'--vite']).path;
  const child=spawn(bin,['serve',app,'--pool','--cache',pack],{
    env:{...env,PATH:'',LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const pool=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(8000)}))[0]);
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  for(const files of [false,true]){
    const w=await rpc(pool,'workspaces',files?{files:[name]}:{});
    await page.goto(w.url+'?sandbox=1');
    const probe=await page.evaluate(()=>Promise.race([
      globalThis.livepageCheck({selector:'h2',expect:'Before',waitMs:1500}),
      new Promise(resolve=>setTimeout(()=>resolve({error:'optional import blocked preview'}),4000))
    ]));
    assert.equal(probe.error,undefined);
    assert.match(probe.text,/Before/);
    await page.goto(w.url);
    const frame=page.frameLocator('iframe[data-livepage]');
    await frame.getByText('Before',{exact:true}).waitFor({timeout:5000});
    await frame.locator('input').fill('retained');
    let base=0;
    const last=files?'Before':'Saved';
    for(const text of ['Edited','新标题',last]){
      if(files)await writeFile(join(w.directory,name),code(text));
      else await rpc(w,'editor/draft',{base,changes:{[name]:code(text)}});
      await frame.getByText(text,{exact:true}).waitFor({timeout:4000});
      const state=await rpc(w,'preview',{});
      assert.equal(state.engine,'vite');
      assert.equal(state.savedRevision,++base);
      assert.equal(await frame.locator('input').inputValue(),'retained');
    }
    await page.reload();
    await frame.getByText(last,{exact:true}).waitFor({timeout:4000});
    assert.ok((await request(pool,'DELETE workspaces/'+w.id)).ok);
    const reopened=await rpc(pool,'workspaces',{id:w.id});
    await page.goto(reopened.url);
    await frame.getByText(last,{exact:true}).waitFor({timeout:4000});
    const change=async (changes,text)=>{
      const state=await rpc(reopened,'editor/draft',{base,changes});
      assert.equal(state.savedRevision,++base,state.error);
      await frame.getByText(text,{exact:true}).waitFor({timeout:4000});
    };
    const body=code('Total {cost}').replace('return','const cost=4*2;return');
    await change({[name]:body},'Total 8');
    await change({[name]:"import {plus} from './existing';"+body.replace('4*2','plus(8)')},'Total 9');
    const importer="import {tax} from './math';"+body.replace('4*2','tax(4)');
    await change({[name]:importer,'src/math.ts':'export const tax=(n:number)=>n*3'},'Total 12');
    await change({'src/math.ts':'export const tax=(n:number)=>n*4'},'Total 16');
    // A redo reuses the same module version. Undo must invalidate it.
    for(const [revision,text] of [[3,last],[7,'Total 16'],[3,last]]){
      const restored=await rpc(reopened,'DELETE editor/draft',{base,revision});
      assert.equal(restored.savedRevision,++base,restored.error);
      await frame.getByText(text,{exact:true}).waitFor({timeout:4000});
    }
    await page.reload();
    await frame.getByText(last,{exact:true}).waitFor({timeout:4000});
    // No prepared binding for this new import. Vite is unavailable.
    const bad=await rpc(reopened,'editor/draft',{base,changes:{[name]:importer}});
    assert.ok(bad.error);
    assert.equal(bad.savedRevision,base);
    assert.ok((await request(pool,'DELETE workspaces/'+w.id)).ok);
  }
});

test('a Vite integration can regenerate a watched module outside the source batch',async t=>{
  const {app,file}=await fixture(t);
  await writeFile(file,"import message from './generated';document.body.textContent=message");
  await writeFile(join(app,'src/source.ts'),'export default "before"');
  await writeFile(join(app,'src/generated.ts'),'export default "before"');
  await writeFile(join(app,'vite.config.mjs'),`import {copyFileSync} from 'node:fs';
    export default {plugins:[{name:'generator',configureServer(server){
      server.watcher.on('change',path=>{
        if(path.endsWith('/source.ts'))copyFileSync(path,path.replace(/source.ts$/, 'generated.ts'));
      });
    }}]}`);
  const s=await launch(app,['--vite']);
  t.after(s.stop);
  const url=new URL('/site/src/generated.ts',s.url);
  assert.match(await (await fetch(url)).text(),/before/);
  await writeFile(join(app,'src/source.ts'),'export default "after"');
  for(let i=0;i<75;i++){
    if((await (await fetch(url)).text()).includes('after'))return;
    await new Promise(resolve=>setTimeout(resolve,80));
  }
  assert.fail('generated module was stale');
});

test('editing workspaces start with live Vite, preserve the iframe and reset private files',async t=>{
  const {app,file}=await fixture(t);
  const {rpc,request}=await import('./http.mjs');
  const source=text=>'document.querySelector("h1").textContent="'+text+'"; if(import.meta.hot)import.meta.hot.accept()';
  await writeFile(file,source('Before'));
  run(['cache',app,'--vite']);
  const child=spawn(bin,['serve',app,'--pool','--vite'],{
    env:{...env,LIVEPAGE_MAX_FRAMEWORKS:'1',LIVEPAGE_STORE:join(app,'.livepage-store')},
    stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const a=await rpc(admin,'workspaces',{editing:true});
  assert.match(await (await fetch(a.url+'site/')).text(),/@vite\/client/);
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  await page.goto(a.previewUrl);
  const frame=page.frameLocator('iframe[data-livepage]');
  await frame.getByText('Before',{exact:true}).waitFor({timeout:12000});
  let navigations=0;
  page.on('framenavigated',()=>navigations++);
  const changed=await rpc(a,'editor/draft',{base:0,changes:{'src/main.ts':source('Changed'),'src/added.ts':'export default "only A"'}});
  assert.equal(changed.savedRevision,1);
  await frame.getByText('Changed',{exact:true}).waitFor({timeout:12000});
  assert.equal(navigations,0);
  await page.close();
  assert.equal((await request(admin,'DELETE workspaces/'+a.id)).status,204);
  let b;
  for(let i=0;i<40&&!b;i++){
    const res=await request(admin,'workspaces',{editing:true});
    if(res.ok)b=await res.json();
    else await new Promise(done=>setTimeout(done,100));
  }
  assert(b);
  assert.match(await (await fetch(b.url+'site/src/main.ts')).text(),/Before/);
  assert.doesNotMatch(await (await fetch(b.url+'site/src/added.ts')).text(),/only A/);
  assert.equal(await readFile(file,'utf8'),source('Before'));
});

test('a clean lease reuses the graph, restores modules and detaches the old browser',async t=>{
  const {app,file}=await fixture(t);
  const {rpc,request}=await import('./http.mjs');
  const original=await readFile(file,'utf8');
  const prep=run(['cache',app]);
  assert.equal(prep.vendor,'vite');
  const child=spawn(bin,['serve',app,'--pool'],{
    env:{...env,LIVEPAGE_PROFILE:'1',LIVEPAGE_MAX_FRAMEWORKS:'1',LIVEPAGE_STORE:join(app,'.livepage-store')},
    stdio:['ignore','pipe','pipe']});
  t.after(()=>child.kill());
  let log='';
  child.stderr.on('data',data=>log+=data);
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const open=()=>rpc(admin,'workspaces',{editing:true});
  const module=w=>fetch(w.url+'site/src/main.ts').then(r=>r.text());
  const a=await open();
  assert.match(await module(a),/Before/);
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  const hmr=page.waitForEvent('websocket',{predicate:socket=>socket.url().includes('/site/'),timeout:8000});
  await page.goto(a.previewUrl);
  const socket=await hmr;
  await rpc(a,'editor/draft',{base:0,changes:{'src/main.ts':original.replace('Before','Private A')}});
  assert.match(await module(a),/Private A/);
  assert.ok((await request(admin,'DELETE workspaces/'+a.id)).ok);
  const b=await open();
  assert.ok(socket.isClosed());
  assert.match(await module(b),/Before/);
  const direct=new URL(socket.url());
  assert.equal((await fetch('http://'+direct.host+'/site/src/main.ts')).status,403);
  await rpc(b,'editor/draft',{base:0,changes:{'src/main.ts':original.replace('Before','Private B')}});
  assert.match(await module(b),/Private B/);
  assert.equal(log.match(/vite-create-server /g)?.length,1,log);
});

test('cache builds once outside the checkout and retains independent revisions',async t=>{
  const {app,file,layer}=await fixture(t);
  const args=['cache',app,'--outDir',layer];
  const first=run(args);
  assert.equal(first.hit,false);
  assert.match(first.digest,/^[a-f0-9]{64}$/);
  assert.equal(first.path,join(layer,first.digest+'.lp'));
  const before=await stat(first.path);
  assert.equal(first.bytes,before.size);
  const offline={env:{...env,PATH:''}};
  assert.deepEqual(run(args,offline),{...first,hit:true});
  assert.equal((await stat(first.path)).ino,before.ino);
  await assert.rejects(stat(join(app,'.livepage/cache')),{code:'ENOENT'});
  const text=execFileSync(bin,args,{...offline,encoding:'utf8'});
  assert.equal(text.split('\n')[0],first.path);
  assert.ok(text.includes('livepage serve '+app+' --cache '+first.path));
  const source=await readFile(file,'utf8');
  await writeFile(file,source.replace('Before','Edited'));
  const next=run(args);
  assert.equal(next.hit,false);
  assert.notEqual(next.digest,first.digest);
  await writeFile(file,source);
  assert.deepEqual(run(args,offline),{...first,hit:true});
  await writeFile(first.path,'corrupt');
  assert.deepEqual(run(args),first);
  assert.deepEqual(run(args,offline),{...first,hit:true});
});

test('cache reuses the prepared page, respects input changes and reports write errors',async t=>{
  const {app,layer,file}=await fixture(t);
  run(['cache',app,'--vite']);
  const opts={env:{...env,LIVEPAGE_CACHE_DIR:'',PATH:''},stdio:'pipe'};
  const args=['cache',app];
  const {path,digest}=run(args,opts);
  assert.equal(path,join(app,'.livepage/cache',digest+'.lp'));
  assert.equal(run(args,opts).hit,true);
  await symlink(join(app,'.livepage/cache'),layer,'dir');
  assert.throws(()=>run([...args,'--outDir',layer],opts),e=>/symlinked cache directory/.test(JSON.parse(e.stdout).error));
  assert.throws(()=>run([...args,'--outDir',file],opts),e=>e.status===1);
  // With no Node available, a stale build cannot be replaced.
  assert.throws(()=>run(args,{...opts,env:{...opts.env,VITE_TEST_NEW:'1'}}),e=>e.status===1);
  await writeFile(join(app,'package-lock.json'),'changed');
  assert.throws(()=>run(args,opts),e=>e.status===1);
});

test('cache prefetch verifies the pin and lockfile, repairs damage and runs offline',async t=>{
  const {app,layer,mount}=await fixture(t);
  const {path:pack,digest}=run(['cache',app,'--outDir',layer]);
  const bytes=await readFile(pack);
  const args=['cache',app,'--from',pack];
  const settings={...env,PATH:'',LIVEPAGE_CACHE_DIR:mount,LIVEPAGE_CACHE_DIGEST:digest};
  const opts={env:settings,stdio:'pipe',timeout:5000};
  const rejects=re=>e=>e.status===1&&re.test(JSON.parse(e.stdout).error);
  const local=join(mount,digest+'.lp');
  assert.throws(()=>run(args,{...opts,env:{...settings,LIVEPAGE_CACHE_DIGEST:'0'.repeat(64)}}),rejects(/unexpected cache digest/));
  const lock=join(app,'package-lock.json');
  await writeFile(lock,'changed');
  assert.throws(()=>run(args,opts),rejects(/lockfile mismatch/));
  await assert.rejects(stat(local),{code:'ENOENT'});
  await writeFile(lock,'{}');
  await rm(join(app,'src'),{recursive:true});
  const stream=['cache',app,'--from','-'];
  assert.throws(()=>run(stream,{...opts,input:bytes.subarray(0,-1)}),rejects(/damaged/));
  const result=run(stream,{...opts,input:bytes});
  assert.deepEqual(result,{hit:false,path:local,digest,bytes:bytes.length});
  await writeFile(local,'corrupt');
  assert.deepEqual(run(args,opts),result);
  assert.deepEqual(await readFile(local),bytes);
  await rm(pack);
  assert.deepEqual(run(args,opts),{...result,hit:true});
  const child=spawn(bin,['serve',app,'--pool','--cache',local,'--json'],{
    env:{...env,PATH:'',LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(5000)}))[0]);
  const {rpc}=await import('./http.mjs');
  const workspace=await rpc(admin,'workspaces',{});
  assert.match(await (await fetch(workspace.url+'site/')).text(),/assets/);
});

test('one immutable cache file starts a pool without the checkout, rejects damage and isolates edits',async t=>{
  const {app}=await fixture(t);
  const {rpc,request}=await import('./http.mjs');
  const args=['cache',app];
  const result=run(args),pack=result.path;
  assert.match(result.digest,/^[a-f0-9]{64}$/);
  const rejects=expected=>error=>error.status===1&&expected.test(JSON.parse(error.stdout).error);
  assert.equal(run(args).hit,true);
  const bytes=await readFile(pack);
  await rm(join(app,'src'),{recursive:true});
  await rm(join(app,'index.html'));
  await rm(join(app,'vite.config.mjs'));
  const serve=['serve',app,'--pool','--cache','-'];
  const opts={env:{...env,LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:'pipe',timeout:8000};
  assert.throws(()=>run(serve,{...opts,input:bytes.subarray(0,-1)}),rejects(/damaged or oversized cache/));
  assert.throws(()=>run(serve,{...opts,input:bytes,env:{...opts.env,VITE_TEST_NEW:'1'}}),rejects(/cache environment/));
  assert.throws(()=>run(serve,{...opts,input:bytes,env:{...opts.env,LIVEPAGE_CACHE_DIGEST:'0'.repeat(64)}}),rejects(/unexpected cache digest/));
  const child=spawn(bin,serve,{env:{...opts.env,LIVEPAGE_CACHE_DIGEST:result.digest},stdio:['pipe','pipe','inherit']});
  t.after(()=>child.kill());
  child.stdin.end(bytes);
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(12000)}))[0]);
  const view=await rpc(admin,'workspaces',{});
  assert.match(await (await fetch(view.url+'site/')).text(),/assets/);
  const edit=await rpc(admin,'workspaces',{editing:true});
  const source=()=>fetch(edit.url+'site/src/main.ts').then(r=>r.text());
  assert.match(await source(),/Before/);
  await rpc(edit,'editor/draft',{base:0,changes:{'src/main.ts':'document.title=String(6 * 7)'}});
  assert.match(await source(),/6 \* 7/);
  assert.ok((await request(admin,'DELETE workspaces/'+edit.id)).ok);
  assert.deepEqual(await readFile(pack),bytes);
});

test('pinned cache file survives a missing mount and repairs a corrupt local copy',async t=>{
  const {app}=await fixture(t);
  const cache=join(app,'..','local');
  const {path:pack,digest}=run(['cache',app]);
  const settings={...env,LIVEPAGE_CACHE_DIGEST:digest,LIVEPAGE_CACHE_DIR:cache};
  const args=['serve',app,'--pool','--cache',pack,'--json'];
  async function open(){
    const child=spawn(bin,args,{env:settings,stdio:['ignore','pipe','pipe']});
    const done=once(child,'exit');
    try{
      const [line]=await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)});
      assert(JSON.parse(line).url);
    }finally{child.kill();await done}
  }
  await open();
  const local=join(cache,digest+'.lp');
  assert.deepEqual(await readFile(local),await readFile(pack));
  await writeFile(local,'corrupt');
  await open();
  assert.deepEqual(await readFile(local),await readFile(pack));
  await rm(pack);
  await open();
  const miss={...settings,LIVEPAGE_CACHE_DIGEST:'0'.repeat(64)};
  assert.throws(()=>run(args.slice(0,-1),{env:miss,timeout:3000}),e=>e.status===1);
});

test('overlapping Vite leases see only their own edits',async t=>{
  const {app,file}=await fixture(t);
  const {rpc}=await import('./http.mjs');
  await writeFile(join(app,'package.json'),JSON.stringify({type:'module',scripts:{dev:'echo disabled'}}));
  assert.equal(run(['cache',app]).vendor,'vite');
  const child=spawn(bin,['serve',app,'--pool'],{
    env:{...env,LIVEPAGE_MAX_FRAMEWORKS:'2',LIVEPAGE_STORE:join(app,'.livepage-store')},
    stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const open=()=>rpc(admin,'workspaces',{editing:true});
  const [a,b]=await Promise.all([open(),open()]);
  const read=w=>fetch(w.url+'site/src/main.ts').then(r=>r.text());
  const update=(w,value)=>rpc(w,'editor/draft',{base:0,changes:{'src/main.ts':'document.title="'+value+'"'}});
  await Promise.all([update(a,'left'),update(b,'right')]);
  assert.match(await read(a),/left/);
  assert.match(await read(b),/right/);
  assert.match(await readFile(file,'utf8'),/Before/);
});

for(const vue of [false,true])test('prepared '+(vue?'Vue':'React')+' evaluates expressions, retains state and survives reload without Node',async t=>{
  const {app}=await fixture(t);
  const file=join(app,vue?'src/App.vue':'src/main.jsx');
  const original=vue?'<script setup>const count=1</script><template><h2>Order count</h2><input /></template>':
    "import {createRoot} from 'react-dom/client';createRoot(document.getElementById('root')).render(<><h2>Order count</h2><input /></>)";
  if(vue)await writeFile(join(app,'src/main.ts'),"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#root')");
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.'+(vue?'ts':'jsx')+'"></script>');
  await writeFile(file,original);
  await writeFile(join(app,'vite.config.mjs'),vue?"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}":"export default {esbuild:{jsx:'automatic'}}");
  run(['cache',app,'--vite']);
  const s=await launch(app,['--vite'],{PATH:''});
  t.after(s.stop);
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  await page.goto(s.url);
  const frame=page.frameLocator('iframe[data-livepage]');
  await frame.locator('input').fill('keep');
  for(const n of [3,7]){
    const code='"Total " + (Math.max(2,'+n+') * 4)';
    await writeFile(file,original.replace('Order count',vue?'{{ '+code+' }}':'{'+code+'}'));
    await frame.getByText('Total '+(n*4),{exact:true}).waitFor({timeout:3500});
    assert.equal(await frame.locator('input').inputValue(),'keep');
  }
  await page.reload();
  await frame.getByText('Total 28',{exact:true}).waitFor({timeout:3500});
});

test('a packed pool reads large public objects on demand and verifies bytes before caching',async t=>{
  const {app}=await fixture(t);
  const {rpc}=await import('./http.mjs');
  const objects=join(app,'..','objects');
  const payload=Buffer.alloc(350000,203);
  await mkdir(join(app,'public'));
  await writeFile(join(app,'public/clip.mp4'),payload);
  const settings={...env,LIVEPAGE_OBJECTS:objects,LIVEPAGE_STORE:join(app,'.livepage-store')};
  const result=run(['cache',app],{env:settings}),pack=result.path;
  assert.equal(result.objects,1);
  assert(result.bytes<payload.length);
  const {readdir}=await import('node:fs/promises');
  const [id]=await readdir(objects);
  assert.match(id,/^[0-9a-f]{64}$/);
  const object=join(objects,id);
  await writeFile(object,Buffer.alloc(payload.length));
  const child=spawn(bin,['serve',app,'--pool','--cache',pack],{env:settings,stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(12000)}))[0]);
  const a=await rpc(admin,'workspaces',{});
  assert.equal((await fetch(a.url+'site/')).status,200);
  assert.equal((await fetch(a.url+'site/clip.mp4')).status,503);
  await writeFile(object,payload);
  assert.deepEqual(Buffer.from(await (await fetch(a.url+'site/clip.mp4')).arrayBuffer()),payload);
  await rm(object);
  const b=await rpc(admin,'workspaces',{});
  assert.deepEqual(Buffer.from(await (await fetch(b.url+'clip.mp4')).arrayBuffer()),payload);
});

test('a production builder reuses its root across source edits and replaces it for config changes',async t=>{
  const {app}=await fixture(t);
  const {buildSite,closeBuilder}=await import('../scripts/site.mjs');
  const cwd=process.cwd();
  const files={'package.json':'{"type":"module"}','index.html':'<script type="module" src="./src/app.ts"></script>',
    'src/app.ts':'console.log("first")',
    'vite.config.mjs':"export default {define:{ROOT:JSON.stringify(process.cwd())}}"};
  const build=async text=>{
    const js={...files,'src/app.ts':'console.log(ROOT,"'+text+'")'};
    const output=await buildSite(js,'/site/',false,[],false,'one');
    const chunk=Object.values(output).find(part=>part.includes(text));
    assert(chunk);
    assert(!chunk.includes('__lpValues'));
    return chunk.match(/livepage-build-[\w-]+/)[0];
  };
  process.chdir(app);
  try{
    const before=await build('first');
    assert.equal(await build('second'),before);
    files['vite.config.mjs']+='\n// new config';
    assert.notEqual(await build('third'),before);
  }finally{process.chdir(cwd);closeBuilder?.()}
});

test('a monorepo start script uses installed Vite without running its install prefix',async t=>{
  const {app}=await fixture(t);
  await writeFile(join(app,'package.json'),JSON.stringify({type:'module',scripts:{start:'pnpm install && vite'}}));
  const s=await launch(app,['--project']);
  t.after(s.stop);
  assert.match(await (await fetch(s.url)).text(),/@vite\/client/);
});

test('bundled Vite loads dynamic imports through the workspace origin',async t=>{
  const {app,file}=await fixture(t);
  await writeFile(file,"import('./chunk').then(m=>document.querySelector('h1').textContent=m.default)");
  await writeFile(join(app,'src/chunk.ts'),"export default 'Lazy content'");
  // Some Vite versions omit the configured base in the browser's lazy URL.
  await writeFile(join(app,'vite.config.mjs'),`export default {plugins:[{
    name:'origin-probe',configureServer(server){
      server.middlewares.use((req,res,next)=>req.url==='/site/@vite/lazy?id=sample'
        ?res.end('forwarded'):next());
    }
  }]}`);
  const worker=await launch(app,['--vite'],{LIVEPAGE_VITE_BUNDLED:'1'});
  t.after(worker.stop);
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  await page.goto(worker.url);
  await page.frameLocator('iframe[data-livepage]').getByText('Lazy content').waitFor({timeout:12000});
  const probe=await fetch(new URL('/@vite/lazy?id=sample',worker.url));
  assert.equal(await probe.text(),'forwarded');
});

test('a discarded Vite graph releases its workspace even when shutdown hangs',async t=>{
  const {app}=await fixture(t);
  const child=spawn(process.execPath,[resolve('scripts/vite-dev.mjs'),'--worker'],{cwd:app,env});
  t.after(()=>child.kill());
  const exit=once(child,'exit');
  const files={'index.html':'<h1>App</h1>','vite.config.mjs':`export default {
    plugins:[{name:'blocked-close',configureServer(server){server.close=()=>new Promise(()=>{})}}]
  }`};
  async function send(message,timeout){
    child.stdin.write(JSON.stringify(message)+'\n');
    const [data]=await once(child.stdout,'data',{signal:AbortSignal.timeout(timeout)});
    return JSON.parse(data);
  }
  assert.ok((await send({files,private:true},15000)).output);
  const result=await send({reset:true,changes:{'src/new.ts':null}},3000);
  assert.match(result.error,/fresh workspace/);
  const timer=setTimeout(()=>child.kill(),3000);
  try{assert.deepEqual(await exit,[1,null])}finally{clearTimeout(timer)}
});

test('a failed Vite startup releases the worker even when project timers survive',async t=>{
  const {app}=await fixture(t);
  const child=spawn(process.execPath,[resolve('scripts/vite-dev.mjs'),'--worker'],{cwd:app,env});
  t.after(()=>child.kill());
  const exit=once(child,'exit');
  const files={'index.html':'<h1>App</h1>','vite.config.mjs':"setInterval(()=>{},1000);throw Error('startup failed')"};
  child.stdin.write(JSON.stringify({files,private:true})+'\n');
  const [data]=await once(child.stdout,'data',{signal:AbortSignal.timeout(30000)});
  assert.match(JSON.parse(data).error,/startup failed/);
  const timeout=setTimeout(()=>child.kill(),4000);
  try{assert.deepEqual(await exit,[1,null])}finally{clearTimeout(timeout)}
});

test('preview --project serves built Nitro output without running the dev script',async t=>{
  const {app}=await fixture(t);
  await mkdir(join(app,'.output/server'),{recursive:true});
  await writeFile(join(app,'.output/server/index.mjs'),"import http from 'node:http';http.createServer((q,s)=>s.end(process.env.NODE_ENV)).listen(+process.env.PORT,process.env.HOST)");
  const child=spawn(bin,['preview','--project',app,'--json'],{env});
  t.after(()=>child.kill());
  const [line]=await once(child.stdout,'data',{signal:AbortSignal.timeout(5000)});
  const [result]=JSON.parse(line);
  assert.equal(await (await fetch(result.url)).text(),'production');
});

for(const vue of [false,true])test('prepared '+(vue?'Vue':'React')+' applies a local import and component logic in one save',async t=>{
  const {app}=await fixture(t);
  const {rpc}=await import('./http.mjs');
  const file=vue?'src/App.vue':'src/App.jsx';
  const original=vue?'<script setup>const count=1</script><template><h2>Price</h2></template>':
    'export default function App(){return <h2>Price</h2>}';
  await writeFile(join(app,file),original);
  await writeFile(join(app,'src/main.jsx'),vue?"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#root')":
    "import {createRoot} from 'react-dom/client';import App from './App.jsx';createRoot(document.getElementById('root')).render(<App />)");
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.jsx"></script>');
  await writeFile(join(app,'vite.config.mjs'),vue?"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}":"export default {esbuild:{jsx:'automatic'}}");
  run(['cache',app,'--vite']);
  const child=spawn(bin,['serve',app,'--pool','--vite'],{env:{...env,PATH:'',LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const a=await rpc(admin,'workspaces',{});
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  await page.goto(a.previewUrl);
  const frame=page.frameLocator('iframe[data-livepage]');
  const check=text=>frame.getByText(text,{exact:true}).waitFor({timeout:5000});
  await check('Price');
  const patchRequests=[];
  page.on('request',req=>{
    if(new URL(req.url()).pathname==='/site/__lp_value.js')patchRequests.push(req.url());
  });
  const imp="import {tax} from './math.js';";
  const change=vue?original.replace('<script setup>','<script setup>'+imp).replace('Price','{{ "Total " + (tax(8) + 2) }}'):
    imp+original.replace('return','const cost=tax(8);return').replace('Price','Total {cost + 2}');
  const saved=await rpc(a,'editor/draft',{base:0,changes:{[file]:change,'src/math.js':'export function tax(n){return n*3}'}});
  assert.equal(saved.savedRevision,1);
  await check('Total 26');
  const second=await rpc(a,'editor/draft',{base:1,changes:{[file]:change.replace('tax(8)','tax(9)')}});
  assert.equal(second.savedRevision,2);
  await check('Total 29');
  const third=await rpc(a,'editor/draft',{base:2,changes:{'src/math.js':'export function tax(n){return n*4}'}});
  assert.equal(third.savedRevision,3);
  await check('Total 38');
  assert.deepEqual(patchRequests,[]);
  await page.reload();
  await check('Total 38');
  assert.equal(patchRequests.length,1);

  // A project can require external scripts even for same-origin updates.
  await frame.locator('body').evaluate(body=>{
    const meta=body.ownerDocument.createElement('meta');
    meta.httpEquiv='Content-Security-Policy';
    meta.content="script-src 'self'";
    body.ownerDocument.head.append(meta);
  });
  const fourth=await rpc(a,'editor/draft',{base:3,changes:{[file]:change.replace('tax(8)','tax(10)')}});
  assert.equal(fourth.savedRevision,4);
  await check('Total 42');
  assert.equal(patchRequests.length,2);

  const multi=change.replace(imp,imp+"import {fee} from './fees.ts';").replace('tax(8)','fee(tax(8))');
  const next=await rpc(a,'editor/draft',{base:4,changes:{[file]:multi,'src/fees.ts':'export const fee=(n:number)=>n+1'}});
  assert.equal(next.savedRevision,5);
  await check('Total 35');
  const update=await rpc(a,'editor/draft',{base:5,changes:{
    'src/fees.ts':'export const fee=(n:number)=>n+3',
    'src/math.js':'export function tax(n){return n*2}'
  }});
  assert.equal(update.savedRevision,6);
  await check('Total 21');
  await page.reload();
  await check('Total 21');
});

test('prepared React edits new TSX and JSX children without starting Vite',async t=>{
  const {app}=await fixture(t);
  const {rpc}=await import('./http.mjs');
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.jsx"></script>');
  await writeFile(join(app,'vite.config.mjs'),"export default {esbuild:{jsx:'automatic'}}");
  await writeFile(join(app,'src/main.jsx'),"import {createRoot} from 'react-dom/client';import App from './App';createRoot(document.getElementById('root')).render(<App/>)");
  await writeFile(join(app,'src/App.jsx'),'export default function App(){return <p>Ready</p>}');
  run(['cache',app,'--vite']);
  const worker=spawn(bin,['serve',app,'--pool','--vite'],{env:{...env,PATH:'',LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
  t.after(()=>worker.kill());
  const admin=JSON.parse((await once(worker.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const w=await rpc(admin,'workspaces',{});
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  await page.goto(w.previewUrl);
  const frame=page.frameLocator('iframe[data-livepage]');
  const check=text=>frame.getByText(text,{exact:true}).waitFor({timeout:5000});
  await check('Ready');
  await frame.locator('body').evaluate(body=>body.dataset.mounted='yes');
  const save=async(base,changes)=>{
    const result=await rpc(w,'editor/draft',{base,changes});
    assert.equal(result.savedRevision,base+1);
    assert.equal((await rpc(w,'preview',{waitMs:5000})).displayed,base+1);
  };
  // A watcher can deliver a newly created file before the parent imports it.
  const counter="import {useState} from 'react';export default function Counter({start}:{start:number}){const [n,set]=useState(start);return <button onClick={()=>set(n+1)}>Count {n}</button>}";
  await save(0,{'src/Counter.tsx':counter});
  await check('Ready');
  await save(1,{
    'src/App.jsx':"import Counter from './Counter';import {Title} from './Title.jsx';export default function App(){return <><Title/><Counter start={3}/></>}",
    'src/Title.jsx':'export function Title(){return <h1>Items</h1>}'
  });
  await check('Items');
  await check('Count 3');
  await frame.getByRole('button').click();
  await check('Count 4');
  await save(2,{'src/Counter.tsx':counter.replace('Count {n}','Total {n*2}')});
  await check('Total 6');
  assert.equal(await frame.locator('body').getAttribute('data-mounted'),'yes');
  await page.reload();
  await check('Items');
  await check('Total 6');
});

test('prepared browser defaults preserve explicit project targets and preload options',async()=>{
  const {bindings}=await import('../scripts/bindings.mjs');
  const {config}=bindings('/app',{},()=>({version:'19.0.0'}));
  assert.deepEqual(config({}).build,{target:'es2022',modulePreload:{polyfill:false}});
  assert.deepEqual(config({build:{target:'esnext',modulePreload:false}}).build,{});
  assert.deepEqual(config({build:{modulePreload:{polyfill:true}}}).build,{target:'es2022'});
  const css=bindings('/app',{'src/app.css':'body { color: red }'},()=>({version:'19.0.0'}));
  assert.equal(css.config({}).build.cssMinify,false);
  assert.equal(css.config({build:{cssMinify:'lightningcss'}}).build.cssMinify,undefined);
});

test('prepared React leaves erased imports unused before project transforms',async()=>{
  const {bindings}=await import('../scripts/bindings.mjs');
  const file='src/Widget.tsx';
  const source=`import {NeverRead} from './absent';
    import {Props} from './types';
    import {Title} from './Title';
    export default function Widget(props:Props){return <Title value={props.title}/>}`;
  const hooks=bindings('/app',{[file]:source},()=>({version:'19.0.0'}));
  const {code}=hooks.load('/app/'+file);
  const wrapper=code.slice(code.lastIndexOf('export default'));
  assert.match(wrapper,/lp-module-/);
  assert.match(wrapper,/Title/);
  assert.doesNotMatch(wrapper,/NeverRead|Props/);
  assert.equal(hooks.load('/app/src/Widget.tsx?raw'),undefined);
});

test('warm pool rotates sites and keeps each workspace on its assigned host',async t=>{
  const {app}=await fixture(t);
  const {rpc,request}=await import('./http.mjs');
  run(['cache',app]);
  const child=spawn(bin,['serve',app,'--pool'],{env:{...env,LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const hosts=new Set();
  for(let i=0;i<13;i++){
    const ws=await rpc(admin,'workspaces',{});
    const url=new URL(ws.previewUrl);
    assert.equal(url.origin,new URL(ws.url).origin);
    if(!hosts.has(url.hostname)){
      const result=run(['preview'],{env:{...env,LIVEPAGE_URL:ws.url,LIVEPAGE_TOKEN:ws.token}});
      assert.equal(result.url,ws.previewUrl);
    }
    hosts.add(url.hostname);
    assert.equal((await fetch(url)).status,200);
    assert((await request(admin,'DELETE workspaces/'+ws.id)).ok);
  }
  assert.deepEqual(hosts,new Set(['127.0.0.1','localhost']));
});

test('dev --project can run a local frontend without a compound dev script',async t=>{
  const {app,file}=await fixture(t);
  await writeFile(join(app,'package.json'),JSON.stringify({type:'module',scripts:{dev:'exit 1'}}));
  const worker=await launch(app,['--project','--','vite','dev']);
  try{
    await writeFile(file,'document.title="Without backend"');
    const reply=await fetch(new URL('/src/main.ts',worker.url));
    assert.match(await reply.text(),/Without backend/);
  }finally{await worker.stop()}
  assert.throws(()=>run(['dev',app,'--project','--','../other']),/Command failed/);
});

test('project readiness asks the framework for the HTML route',async t=>{
  const {app}=await fixture(t);
  await writeFile(join(app,'package.json'),JSON.stringify({scripts:{dev:'node serve.mjs'}}));
  await writeFile(join(app,'serve.mjs'),`
    import {createServer} from 'node:http';
    let checked=false;
    createServer((req,res)=>{
      if(req.method==='HEAD')checked=req.headers.accept==='text/html';
      res.end(checked?'html':'other');
    }).listen(+process.env.PORT,'127.0.0.1');
  `);
  const worker=await launch(app,['--project']);
  try{assert.equal(await (await fetch(worker.url)).text(),'html')}
  finally{await worker.stop()}
});

test('project tool arguments after the separator are passed unchanged',async t=>{
  const {app}=await fixture(t);
  const local=join(app,'tool','node_modules','.bin');
  await mkdir(local,{recursive:true});
  await writeFile(join(local,'frontend'),`#!/usr/bin/env node
    const env=process.env;
    require('node:http').createServer((req,res)=>res.end(JSON.stringify({
      args:process.argv.slice(2),rayon:env.RAYON_NUM_THREADS,go:env.GOMAXPROCS
    })))
      .listen(+process.env.PORT,'127.0.0.1');
  `,{mode:0o755});
  const args=['--json','-C','tool-argument','--port-label','a b'];
  const worker=await launch(join(app,'tool'),['--project','--','frontend',...args],{
    LIVEPAGE_WORKERS:'1',RAYON_NUM_THREADS:'8',GOMAXPROCS:'8'
  });
  try{assert.deepEqual(await (await fetch(worker.url)).json(),{args,rayon:'1',go:'1'})}
  finally{await worker.stop()}
});

test('local Vite defers optimizer maps and still serves them to the debugger',async t=>{
  const {app,file}=await fixture(t);
  await writeFile(file,'import {createRoot} from "react-dom/client"; console.log(createRoot)');
  const worker=await launch(app,['--vite']);
  t.after(worker.stop);
  const get=async path=>{
    const response=await fetch(new URL(path,worker.url));
    assert.equal(response.status,200);
    return response.text();
  };
  const source=await get('/site/src/main.ts');
  const path=source.match(/["']([^"']*\/deps\/react-dom_client\.js\?v=[a-f0-9]+)["']/)?.[1];
  assert(path,'expected a versioned React dependency');
  const optimized=await fetch(new URL(path,worker.url));
  assert.match(optimized.headers.get('cache-control'),/^private, max-age=\d+, immutable$/);
  const regular=await fetch(new URL('/site/src/main.ts?v=abcdef',worker.url));
  assert.doesNotMatch(regular.headers.get('cache-control'),/immutable/);
  const code=await optimized.text();
  const map=code.match(/\/\/# sourceMappingURL=([^\n]+)$/)?.[1];
  assert(map?.startsWith('react-dom_client.js.map?v='),'expected an external map');
  const debug=JSON.parse(await get(new URL(map,new URL(path,worker.url))));
  assert(debug.sources.length>0);
  assert(debug.mappings.length>0);
});

test('a local Vite session reuses its production builder across source edits',async t=>{
  const {app,file}=await fixture(t);
  const {rpc,asset}=await import('./http.mjs');
  await writeFile(join(app,'vite.config.mjs'),'export default {define:{ROOT:JSON.stringify(process.cwd())}}');
  await writeFile(file,'console.log(ROOT,"first-version")');
  const worker=await launch(app,['--vite'],{LIVEPAGE_BUILD_REUSE:'1'});
  t.after(worker.stop);
  const session=JSON.parse(await readFile(join(app,'.livepage/session.json'),'utf8'));
  const release=async base=>{
    const build=await rpc(session,'build',{base,mode:'vite'});
    return asset(build,build.changed.find(name=>name.endsWith('.js')));
  };
  const first=await release(0);
  // The agent may lint or inspect between exports.
  await new Promise(done=>setTimeout(done,1800));
  const saved=await rpc(session,'PATCH source',{path:'src/main.ts',old:'first-version',new:'second-version'});
  const second=await release(saved.revision);
  assert.match(first,/first-version/);
  assert.match(second,/second-version/);
  assert.doesNotMatch(second,/first-version/);
  const root=chunk=>chunk.match(/livepage-build-[\w-]+/)[0];
  assert.equal(root(second),root(first));
  // The temporary checkout disappears when the idle graph is released.
  const checkout=join(tmpdir(),root(second));
  await stat(checkout);
  const deadline=Date.now()+9000;
  while(Date.now()<deadline){
    try{await stat(checkout)}
    catch(error){if(error.code==='ENOENT')break;throw error}
    await new Promise(done=>setTimeout(done,200));
  }
  await assert.rejects(stat(checkout),{code:'ENOENT'});
  const later=await rpc(session,'PATCH source',{path:'src/main.ts',old:'second-version',new:'third-version'});
  const third=await release(later.revision);
  assert.match(third,/third-version/);
  assert.notEqual(root(third),root(first));
});

test('Vite cache references distinguish explicit source entries',async t=>{
  const {app}=await fixture(t);
  await writeFile(join(app,'src/second.ts'),'console.log("second")');
  const cache=entry=>run(['cache',app,'--vite','--entry',entry]);
  const first=cache('src/main.ts');
  const second=cache('src/second.ts');
  assert.equal(second.hit,false);
  assert.notEqual(first.path,second.path);
  assert.equal(cache('src/main.ts').path,first.path);
  assert.equal(cache('src/second.ts').hit,true);
});

test('production builds refresh Vite config imports under src',async t=>{
  const {app,file}=await fixture(t);
  const {rpc,asset}=await import('./http.mjs');
  await writeFile(join(app,'src/version.ts'),"export default 'config-one'");
  await writeFile(join(app,'vite.config.mjs'),"import version from './src/version.ts'; export default {define:{VERSION:JSON.stringify(version)}}");
  await writeFile(file,'console.log(VERSION)');
  const alias=join(app,'..','alias');
  await symlink(tmpdir(),alias,'junction');
  const worker=await launch(app,['--vite'],{LIVEPAGE_BUILD_REUSE:'1',TMPDIR:alias});
  t.after(worker.stop);
  const session=JSON.parse(await readFile(join(app,'.livepage/session.json'),'utf8'));
  const release=async()=>{
    const build=await rpc(session,'build',{mode:'vite'});
    return asset(build,build.changed.find(name=>name.endsWith('.js')));
  };
  assert.match(await release(),/config-one/);
  await rpc(session,'PATCH source',{path:'src/version.ts',old:'config-one',new:'config-two'});
  assert.match(await release(),/config-two/);
});

test('alternate Vite exports keep the cached relative bundle',async t=>{
  const {app,file}=await fixture(t);
  const {request}=await import('./http.mjs');
  await writeFile(join(app,'vite.config.mjs'),'export default {define:{BUILD_ID:JSON.stringify(crypto.randomUUID())}}');
  await writeFile(file,'console.log(BUILD_ID)');
  const worker=await launch(app,['--vite']);
  t.after(worker.stop);
  const session=JSON.parse(await readFile(join(app,'.livepage/session.json'),'utf8'));
  const bundle=async baseUrl=>{
    const response=await request(session,'build',{vite:true,baseUrl},{accept:'application/zip'});
    assert.equal(response.status,200);
    return Buffer.from(await response.arrayBuffer());
  };
  const first=await bundle('./');
  assert.ok(!first.equals(await bundle('/one/')));
  assert.ok(!first.equals(await bundle('/two/')));
  assert.ok(first.equals(await bundle('./')));
});

test('fresh Vite builds do not retain module state from a discarded checkout',async t=>{
  const {app,file}=await fixture(t);
  const {rpc,asset}=await import('./http.mjs');
  // Some routing packages remember their first checkout when Node loads them.
  await writeFile(join(app,'vite.config.mjs'),`
    globalThis.routesRoot??=process.cwd();
    export default {define:{SAME_ROOT:String(globalThis.routesRoot===process.cwd())}};
  `);
  await writeFile(file,'console.log(SAME_ROOT ? "original-route" : "missing-route")');
  const worker=await launch(app,['--vite'],{LIVEPAGE_BUILD_REUSE:'0'});
  t.after(worker.stop);
  const session=JSON.parse(await readFile(join(app,'.livepage/session.json'),'utf8'));
  const release=async()=>{
    const build=await rpc(session,'build',{mode:'vite'});
    return asset(build,build.changed.find(name=>name.endsWith('.js')));
  };
  assert.match(await release(),/original-route/);
  await rpc(session,'PATCH source',{path:'src/main.ts',old:'original-route',new:'edited-route'});
  assert.match(await release(),/edited-route/);
});

test('cached previews keep large optional images out of the startup script',async t=>{
  const {app,file}=await fixture(t);
  const bytes=Buffer.alloc(256*1024,123);
  await writeFile(join(app,'src/optional.png'),bytes);
  await writeFile(file,"import url from './optional.png'; window.optional = url");
  run(['cache',app]);
  const worker=await launch(app,['--vite'],{PATH:''});
  try{
    const site=new URL('/site/',worker.url);
    const html=await (await fetch(site)).text();
    const js=await (await fetch(new URL(html.match(/src="([^"]+\.js)"/)[1],site))).text();
    assert(!js.includes('data:image/png'));
    const asset=js.match(/\/site\/assets\/optional-[\w-]+\.png/)[0];
    assert.deepEqual(Buffer.from(await (await fetch(new URL(asset,site))).arrayBuffer()),bytes);
  }finally{await worker.stop()}
});

test('a standalone helper saves without Node and leaves the mounted page alone',async t=>{
  const {app}=await fixture(t);
  await rm(join(app,'vite.config.mjs'));
  const {path}=run(['cache',app]);
  const child=spawn(bin,['serve',app,'--cache',path],{
    env:{...env,PATH:'',LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const {workspace:w}=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(5000)}))[0]);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.goto(w.previewUrl);
  const inner=page.frameLocator('iframe[data-livepage]');
  await inner.getByText('Before').waitFor({timeout:6000});
  await inner.locator('body').evaluate(el=>el.dataset.check='mounted');
  const {rpc}=await import('./http.mjs');
  const result=await rpc(w,'editor/draft',{base:0,changes:{'src/helper.ts':'export const value = 6 * 7;'}});
  assert.equal(result.savedRevision,1);
  const view=await rpc(w,'preview',{waitMs:5000});
  assert.equal(view.displayed,1);
  assert.equal(await inner.locator('body').getAttribute('data-check'),'mounted');
  const broken=await rpc(w,'editor/draft',{base:1,changes:{'src/other.ts':'export const bad = ;'}});
  assert.equal(broken.savedRevision,1);
});

test('a cached workspace builds from a mount or object without copying source or downloading again',async t=>{
  const {app,layer,mount}=await fixture(t);
  const {path,digest}=run(['cache',app,'--outDir',layer]);
  await mkdir(mount);
  await symlink(resolve('node_modules'),join(mount,'node_modules'),'junction');
  for(const [label,url,address] of [
    ['disk',path],
    ['aws','s3://bucket/workspace.lp','s3://bucket/workspace.lp'],
    ['bcecmd','bos://bucket/workspace.lp','bos:/bucket/workspace.lp']
  ]){
    const cache=join(layer,label),client=join(mount,label);
    if(address)await writeFile(client,'#!/bin/sh\n[ "$2" = cp ] && [ "$3" = "$EXPECTED" ] && /bin/cp "$FILE" "$4"\n',{mode:0o755});
    const settings={...env,PATH:mount+':'+env.PATH,EXPECTED:address,FILE:path,
      LIVEPAGE_CACHE_DIR:cache,LIVEPAGE_CACHE_DIGEST:digest};
    const build=['build',mount,'--cache',url];
    const result=run([...build,'--outDir',label+'-dist'],{env:settings});
    assert.equal(result.source,'cache');
    const folder=join(mount,label+'-dist');
    const html=await readFile(join(folder,'index.html'),'utf8');
    const js=await readFile(join(folder,html.match(/src="([^"]+\.js)"/)[1]),'utf8');
    assert.match(js,/Before/);
    assert.doesNotMatch(js,/livepageCheck|__livepage/);
    if(address)await rm(client);
    const offline={...settings,PATH:''};
    run([...build,'--zip',label+'.zip'],{env:offline});
    assert.ok((await stat(join(mount,label+'.zip'))).size>100);
    await assert.rejects(stat(join(mount,'src')),{code:'ENOENT'});
    assert.throws(()=>run(build,{env:{...offline,LIVEPAGE_CACHE_DIGEST:'0'.repeat(64)}}));
  }
});

test('S3 and BOS imports use the configured client once and validate the local checkout',async t=>{
  const {app,layer,mount,file}=await fixture(t);
  const {path,digest}=run(['cache',app,'--outDir',layer]);
  await mkdir(mount);
  for(const [client,url,source] of [
    ['aws','s3://my-bucket/a b.lp','s3://my-bucket/a b.lp'],
    ['bcecmd','bos://my-bucket/a b.lp','bos:/my-bucket/a b.lp']
  ]){
    const dir=join(mount,client+'-cache');
    await writeFile(join(mount,client),'#!/bin/sh\n[ "$2" = cp ] && [ "$3" = "$EXPECTED" ] && /bin/cp "$FILE" "$4"\n',{mode:0o755});
    const opt={env:{...env,PATH:mount,EXPECTED:source,FILE:path,LIVEPAGE_CACHE_DIGEST:digest,LIVEPAGE_CACHE_DIR:dir},stdio:'pipe'};
    const cmd=['cache',app,'--from',url];
    assert.equal(run(cmd,opt).hit,false);
    await rm(join(mount,client));
    assert.equal(run(cmd,opt).hit,true);
    assert.equal(run(['cache',app],opt).hit,true);
    const server=await launch(app,['--cache',url],opt.env);
    try{
      const site=new URL('/site/',server.url);
      const html=await (await fetch(site)).text();
      const script=html.match(/src="([^"]+\.js)"/)[1];
      assert.match(await (await fetch(new URL(script,site))).text(),/Before/);
    }
    finally{await server.stop()}
    await writeFile(file,'document.body.textContent="edited locally"');
    assert.throws(()=>run(['cache',app],opt));
    await writeFile(file,'document.querySelector("h1").textContent="Before"');
  }
});

test('concurrent pinned object imports share one verified download and retry corruption',async t=>{
  const {app,layer,mount}=await fixture(t);
  const {digest,path}=run(['cache',app,'--outDir',layer]);
  const {promisify}=await import('node:util');
  const execute=promisify((await import('node:child_process')).execFile);
  const {readdir}=await import('node:fs/promises');
  const calls=join(mount,'calls'),cache=join(mount,'cache'),bad=join(mount,'bad.lp');
  const local=join(cache,digest+'.lp');
  await mkdir(mount);
  await writeFile(join(mount,'aws'),'#!/bin/sh\necho copy >> "$CALLS"\n/bin/sleep 0.15\n/bin/cp "$FILE" "$4"\n',{mode:0o755});
  const bytes=await readFile(path);
  await writeFile(bad,bytes.subarray(0,bytes.length-1));
  const settings={...env,PATH:mount,CALLS:calls,FILE:path,LIVEPAGE_CACHE_DIGEST:digest,LIVEPAGE_CACHE_DIR:cache};
  const args=['cache',app,'--from','s3://my-bucket/a b.lp'];
  const rejects=re=>e=>e.status===1&&re.test(JSON.parse(e.stdout).error);
  assert.throws(()=>run(args,{env:{...settings,FILE:bad},stdio:'pipe'}),rejects(/damaged or oversized cache/));
  await assert.rejects(stat(local),{code:'ENOENT'});
  const results=await Promise.all(Array.from({length:4},async()=>{
    const {stdout}=await execute(bin,[...args,'--json'],{env:settings,timeout:10000});
    return JSON.parse(stdout);
  }));
  assert.equal(results.filter(r=>!r.hit).length,1);
  assert.deepEqual(await readFile(local),bytes);
  assert.equal((await readFile(calls,'utf8')).trim().split('\n').length,2);
  assert.ok(!(await readdir(cache)).some(name=>name.startsWith('.lp-download-')));
  assert.throws(()=>run(['cache',app,'--from','s3://my-bucket/../bad.lp'],{env:settings,stdio:'pipe'}),rejects(/expected one bucket/));
});

test('large cached files revalidate across workspaces and change with the cache',async t=>{
  const {app}=await fixture(t);
  const {rpc}=await import('./http.mjs');
  const open=async letter=>{
    await writeFile(join(app,'vite.config.mjs'),`export default {plugins:[{
      name:'bundle',generateBundle(){
        this.emitFile({type:'asset',fileName:'large.txt',source:'${letter}'.repeat(70000)});
      }
    }]}`);
    const {path}=run(['cache',app]);
    const child=spawn(bin,['serve',app,'--cache',path],{
      env:{...env,PATH:'',LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
    t.after(()=>child.kill());
    return JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)}))[0]);
  };
  const a=await open('a');
  const get=(w,tag)=>fetch(w.url+'site/large.txt',{headers:tag?{'If-None-Match':tag}:{}});
  const response=await get(a.workspace);
  const tag=response.headers.get('etag');
  assert(tag);
  assert.equal(await response.text(),'a'.repeat(70000));
  assert.equal((await get(await rpc(a,'workspaces',{}),tag)).status,304);
  const b=await open('b');
  const next=await get(b.workspace,tag);
  assert.equal(next.status,200);
  assert.notEqual(next.headers.get('etag'),tag);
  assert.equal(await next.text(),'b'.repeat(70000));
});

test('a prepared preview can open and receive edits while an image is still loading',async t=>{
  const {editor}=await import('../bench/slot.mjs');
  const {app,file}=await fixture(t);
  await writeFile(join(app,'index.html'),'<h1></h1><img src="/slow.jpg"><script type="module" src="/src/main.ts"></script>');
  run(['cache',app,'--vite']);
  const s=await launch(app,['--vite']);
  const chrome=await chromium.launch({channel:'chrome'});
  try {
    const page=await chrome.newPage();
    const host=await editor(page);
    let pending;
    await page.route('**/slow.jpg',route=>{pending=route});
    const warm=host.warm(s.url);
    const appFrame=page.frameLocator('iframe').frameLocator('iframe[data-livepage]');
    await appFrame.getByText('Before').waitFor({timeout:8000});
    assert.ok(pending);
    const ready=await Promise.race([warm,new Promise(resolve=>setTimeout(resolve,1500,false).unref())]);
    assert.ok(ready,'a pending image blocked the editor');
    await host.open(s.url);
    await writeFile(file,'document.querySelector("h1").textContent="After"');
    await appFrame.getByText('After').waitFor({timeout:8000});
    await pending.abort();
  } finally {await chrome.close();await s.stop()}
});

test('prepared React entry reloads acknowledge each new document while images load',async t=>{
  const {app}=await fixture(t);
  const {rpc}=await import('./http.mjs');
  const entry='src/main.tsx';
  const source=n=>`import {createRoot} from 'react-dom/client';
    document.querySelector('h1').textContent='Revision '+${n};
    createRoot(document.getElementById('root')).render(<p>{${n}*2}</p>)`;
  await rm(join(app,'vite.config.mjs'));
  await writeFile(join(app,'index.html'),'<h1></h1><div id="root"></div><img src="/slow.jpg"><script type="module" src="/src/main.tsx"></script>');
  await writeFile(join(app,entry),source(0));
  const {path}=run(['cache',app,'--vite']);
  const child=spawn(bin,['serve',app,'--cache',path],{
    env:{...env,PATH:'',LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const {workspace:w}=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)}))[0]);
  const browser=await chromium.launch();
  t.after(()=>browser.close());
  const page=await browser.newPage();
  let pending=0;
  await page.route('**/slow.jpg',()=>{pending++});
  await page.goto(w.previewUrl,{waitUntil:'commit'});
  const frame=page.frameLocator('iframe[data-livepage]');
  for(let n=0;n<=2;n++){
    if(n){
      const edit=await rpc(w,'editor/draft',{base:n-1,changes:{[entry]:source(n)}});
      assert.equal(edit.savedRevision,n,edit.error);
    }
    await frame.getByText('Revision '+n,{exact:true}).waitFor({timeout:4000});
    const view=await rpc(w,'preview',{waitMs:1500});
    assert.equal(view.displayed,n,'an image blocked the next edit');
    assert.equal(view.heading,'Revision '+n,'receipt came from a previous document');
    assert.equal(pending,n+1);
  }
});

test('dev --template uses the starter page only while source matches',async t=>{
  const {app,layer,mount}=await fixture(t);
  await writeFile(join(app,'.env'),'PRIVATE=secret-marker\nVITE_LP_START=starter # comment\n');
  await writeFile(join(app,'src','.env'),'VITE_NESTED=unused\n');
  run(['cache',app,'--vite']);
  const start=target=>{
    const [info]=run(['dev','--template',app,target,'--vite','-d'],{env:{...env,LIVEPAGE_VITE_WARM:'0'}});
    run(['stop',target]);
    return info;
  };
  const first=start(layer);
  assert.equal(await readFile(join(layer,'.env'),'utf8'),'VITE_LP_START=starter\n');
  await assert.rejects(stat(join(layer,'src','.env')),{code:'ENOENT'});
  assert.equal(first.prepared,true);
  assert.equal((await stat(join(layer,'node_modules/vite'))).ino,(await stat(join(app,'node_modules/vite'))).ino);
  await writeFile(join(app,'src/main.ts'),'document.querySelector("h1").textContent="Updated"');
  assert.equal(start(mount).prepared,false);
});

test('only versioned assets of the prepared page are immutable across visits',async t=>{
  const {app,file}=await fixture(t);
  const {rpc}=await import('./http.mjs');
  await writeFile(join(app,'src/main.css'),'h1{color:red}');
  const ui=join(app,'src/components/ui');
  await mkdir(ui,{recursive:true});
  for(let n=0;n<16;n++)
    await writeFile(join(ui,'item'+n+'.tsx'),'window.lazy=true;export const id='+n);
  await writeFile(file,`import './main.css';
    function createWebHistory(){return window.history}
    window.router=createWebHistory();
    window.loadItem=()=>import('./components/ui/item5');
    document.querySelector('h1').textContent='Ready'`);
  const pack=run(['cache',app,'--vite']);
  const child=spawn(bin,['serve',app,'--pool','--cache',pack.path],{
    env:{...env,LIVEPAGE_STORE:join(app,'..','db')},stdio:['ignore','pipe','inherit']
  });
  const done=once(child,'exit');
  t.after(async()=>{child.kill();await done});
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)}))[0]);
  const w=await rpc(admin,'workspaces',{});
  const shell=await (await fetch(w.previewUrl)).text();
  const index=async()=>await (await fetch(w.url+'site/')).text();
  const html=await index();
  const assets=[...html.matchAll(/(?:href|src)="(\/site\/assets\/[^"]+\?lp=[a-f0-9]{64})"/g)].map(m=>m[1]);
  assert.ok(assets.some(x=>x.includes('.js?lp=')),html.slice(0,350));
  const css=assets.find(x=>x.includes('.css?lp='));
  assert.ok(css&&shell.includes(css));
  const policy=async path=>(await fetch(new URL(path,w.url))).headers.get('cache-control');
  for(const path of assets){
    assert.match(await policy(path),/private, max-age=\d+, immutable/);
    assert.equal(await policy(path.split('?')[0]),'private, no-cache');
    assert.equal(await policy(path+'bad'),'private, no-cache');
  }
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  // Same-origin editors must still open the viewer. Only its inner
  // navigation to / should be handled by the application's history router.
  await page.goto(w.url+'app.js');
  await page.evaluate(url=>{
    const frame=document.createElement('iframe');
    frame.src=url;
    document.body.replaceChildren(frame);
  },w.previewUrl);
  const h1=page.frameLocator('iframe').frameLocator('iframe[data-livepage]').locator('h1');
  assert.equal(await h1.innerText({timeout:5000}),'Ready');
  assert.equal(await h1.evaluate(el=>Boolean(el.ownerDocument.defaultView.lazy)),false);
  assert.equal(await h1.evaluate(async el=>(await el.ownerDocument.defaultView.loadItem()).id),5);
  assert.equal(await h1.evaluate(el=>el.ownerDocument.defaultView.lazy),true);
  const res=await rpc(w,'editor/draft',{base:0,changes:{'src/main.css':'h1{color:blue}'}});
  assert.equal(res.savedRevision,1,res.error);
  await page.waitForFunction(()=>{
    const app=document.querySelector('iframe').contentDocument.querySelector('iframe').contentDocument;
    return app.querySelector('h1')&&app.defaultView.getComputedStyle(app.querySelector('h1')).color==='rgb(0, 0, 255)';
  },null,{timeout:5000});
  await page.goto(w.previewUrl);
  const next=page.frameLocator('iframe[data-livepage]').locator('h1');
  assert.equal(await next.innerText({timeout:5000}),'Ready');
  assert.equal(await next.evaluate(el=>getComputedStyle(el).color),'rgb(0, 0, 255)');
  assert.ok(!(await index()).includes(css));
});

test('dev --template keeps the verified production build when the starter is unchanged',async t=>{
  const {app,layer}=await fixture(t);
  const cache=run(['cache',app,'--build']);
  const out=join(app,'..','pinned.zip');
  const noNode={...env,PATH:'',LIVEPAGE_VITE_WARM:'0'};
  run(['build',app,'--cache',cache.path,'--zip',out],{env:noNode});
  const [info]=run(['dev','--template',app,layer,'--vite','-d'],{env:noNode});
  try{
    assert.equal(info.prepared,true);
    const zip=join(app,'..','workspace.zip');
    const result=run(['build',layer,'--zip',zip],{env:noNode});
    assert.equal(result.source,'memory');
    assert.deepEqual(await readFile(zip),await readFile(out));
    assert.throws(()=>run(['build',layer,'--base','/changed/','--zip',zip],{env:noNode,stdio:'pipe'}));
  }finally{run(['stop',layer])}
});

test('serve --build prepares one default export per displayed, saved Vite revision',async t=>{
  const {app}=await fixture(t);
  const {request,rpc}=await import('./http.mjs');
  const record=join(app,'..','production');
  await writeFile(join(app,'vite.config.mjs'),`
    import {appendFileSync} from 'node:fs';
    let base;
    export default {plugins:[{name:'count-exports',
      configResolved(config){base=config.base},
      async generateBundle(){
        if(base!=='./')return;
        appendFileSync(${JSON.stringify(record+'.workers')},process.pid+'\\n');
        appendFileSync(${JSON.stringify(record)},'x');
        await new Promise(resolve=>setTimeout(resolve,150));
        setInterval(()=>{},5000);
      }
    }]}`);
  const pack=run(['cache',app,'--vite']);
  const child=spawn(bin,['serve',app,'--cache',pack.path,'--pool','--build'],{
    env:{...env,LIVEPAGE_MAX_FRAMEWORKS:'3',LIVEPAGE_STORE:join(app,'..','store')},stdio:['ignore','pipe','pipe']
  });
  const exited=once(child,'exit');
  t.after(async()=>{child.kill();await exited});
  const [line]=await Promise.race([
    once(child.stdout,'data'),exited.then(()=>[null])
  ]);
  assert.ok(line,'failed to start the build-enabled pool');
  const admin=JSON.parse(line);
  const w=await rpc(admin,'workspaces',{});
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  const count=async()=>readFile(record,'utf8').catch(e=>{if(e.code==='ENOENT')return '';throw e});
  async function compiled(expected){
    const deadline=Date.now()+12000;
    while(await count()!==expected&&Date.now()<deadline)await new Promise(r=>setTimeout(r,50));
    assert.equal(await count(),expected);
  }
  const heading=page.frameLocator('iframe[data-livepage]').locator('h1');
  // An agent can start typing as soon as the first page is visible. Wait
  // for its receipt so the test really exercises the pending first build.
  const second=await rpc(admin,'workspaces',{files:['src/main.ts']});
  await page.goto(second.previewUrl);
  await heading.filter({hasText:'Before'}).waitFor({timeout:8000});
  const deadline=Date.now()+5000;
  while(!(await rpc(second,'preview',{})).ready){
    assert.ok(Date.now()<deadline,'first page receipt');
    await new Promise(r=>setTimeout(r,5));
  }
  await rpc(second,'editor/draft',{base:0,draft:true,changes:{
    'src/main.ts':"document.querySelector('h1').textContent='Immediate'"
  }});
  await heading.filter({hasText:'Immediate'}).waitFor({timeout:8000});
  await new Promise(r=>setTimeout(r,800));
  assert.equal(await count(),'','skip the superseded initial release');
  assert.equal(await count(),'');
  await page.goto(w.previewUrl);
  assert.equal(await heading.innerText({timeout:8000}),'Before');
  await compiled('x');
  const zip=async base=>{
    const r=await request(w,'build',{base},{accept:'application/zip'});
    assert.equal(r.status,200);
    return Buffer.from(await r.arrayBuffer());
  };
  assert.ok((await zip(0)).includes('Before'));
  await page.reload();
  for(const [base,label] of ['First','Latest'].entries()){
    const edit=await rpc(w,'editor/draft',{base,changes:{'src/main.ts':"document.querySelector('h1').textContent='"+label+"'"}});
    assert.equal(edit.savedRevision,base+1,edit.error);
  }
  await heading.filter({hasText:'Latest'}).waitFor({timeout:10000});
  await compiled('xx');
  const result=await zip(2);
  assert.ok(result.includes('Latest')&&!result.includes('Before'));
  assert.equal(await count(),'xx');
  assert.equal((await rpc(w,'preview',{})).buildReady,true);
  const changes={'src/main.ts':"document.querySelector('h1').textContent='Draft'"};
  const pending=await rpc(w,'editor/draft',{base:2,draft:true,changes});
  assert.equal(pending.savedRevision,2);
  await heading.filter({hasText:'Draft'}).waitFor({timeout:10000});
  await new Promise(r=>setTimeout(r,1000));
  assert.equal(await count(),'xx');
  assert.equal((await rpc(w,'preview',{})).buildReady,undefined);
  assert.equal((await rpc(w,'PUT editor/draft',{base:3})).savedRevision,3);
  await compiled('xxx');
  assert.ok((await zip(3)).includes('Draft'));
  // Export immediately, before the new frame's debounce has elapsed. The
  // foreground request should use the idle builder and own this revision.
  const latest=await rpc(w,'editor/draft',{base:3,changes:{
    'src/main.ts':"import {name} from './nested/label';document.querySelector('h1').textContent=name",
    'src/nested/label.ts':"export const name:string='SharedWorker'"
  }});
  assert.equal(latest.savedRevision,4);
  const [one,two]=await Promise.all([zip(4),zip(4)]);
  assert.ok(one.includes('SharedWorker')&&!one.includes('Draft'));
  assert.deepEqual(one,two);
  assert.equal((await request(w,'build',{base:3},{accept:'application/zip'})).status,409);
  await heading.filter({hasText:'SharedWorker'}).waitFor({timeout:10000});
  await new Promise(resolve=>setTimeout(resolve,200));
  assert.equal(await count(),'xxxx');
  const workers=(await readFile(record+'.workers','utf8')).trim().split('\n');
  assert.equal(workers.length,4);
  assert.equal(new Set(workers).size,1,'the same production worker should survive successive saves');
});

test('dev --build waits for a real inspection and respects the compiler budget',async t=>{
  const {app}=await fixture(t);
  run(['cache',app,'--vite']);
  const active=()=>run(['-C',app,'preview']);
  for(const [flags,slots,expected] of [[[],3,false],[['--build'],1,false],[['--build'],3,true]]){
    const {stop}=await launch(app,['--vite',...flags],{LIVEPAGE_MAX_FRAMEWORKS:String(slots)});
    try{
      assert.equal(active().buildReady,undefined);
      await new Promise(r=>setTimeout(r,900));
      assert.equal(active().buildReady,undefined);
      const seen=run(['-C',app,'preview','--sandbox','h1','--expect','Before','--wait','5000']);
      assert.equal(seen.ok,true);
      const deadline=Date.now()+(expected?12000:1600);
      while(Date.now()<deadline&&!active().buildReady)await new Promise(r=>setTimeout(r,100));
      assert.equal(Boolean(active().buildReady),expected);
    }finally{await stop()}
  }
});

test('a prepared Vite pool never hands a used cookie jar to its next owner',async t=>{
  const {app,file}=await fixture(t);
  // Ports do not isolate cookies. A shared browser context would leak state.
  await writeFile(file,`
    document.querySelector('h1').textContent=document.cookie.includes('seen=1')?'leak':'clean';
    document.cookie='seen=1; path=/';
  `);
  run(['cache',app,'--vite']);
  const {rpc,request}=await import('./http.mjs');
  const child=spawn(bin,['serve',app,'--pool','--vite'],{
    env:{...env,LIVEPAGE_BROWSER_WARM:'1',LIVEPAGE_STORE:join(app,'.livepage-store')},
    stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const [first,resident]=await rpc(admin,'workspaces',{count:2});
  const check=w=>rpc(w,'preview',{sandbox:true,selector:'h1',expect:'clean',waitMs:3000});
  for(let i=0;i<7;i++){
    const w=i===0?first:await rpc(admin,'workspaces',{});
    assert.equal((await check(w)).text,'clean');
    assert.equal((await request(admin,'DELETE workspaces/'+w.id)).status,204);
  }
  assert.equal((await check(resident)).text,'clean');
});

test('a saved text binding reaches the inspected page before its next check',async t=>{
  const {app}=await fixture(t);
  const {createServer}=await import('node:http');
  const signal=createServer((req,res)=>{res.end()});
  signal.listen(0,'127.0.0.1');
  await once(signal,'listening');
  t.after(()=>signal.close());
  const source=`import {createRoot} from 'react-dom/client';
    const root=document.querySelector('#root');
    let scripts=0;
    new MutationObserver(list=>{
      for(const record of list)for(const node of record.addedNodes)if(node.localName==='script')scripts++;
    }).observe(document.head,{childList:true});
    new MutationObserver(()=>{
      if(root.querySelector('h2')?.textContent==='After')fetch('http://127.0.0.1:${signal.address().port}/seen/'+scripts,{mode:'no-cors'});
    }).observe(root,{subtree:true,childList:true,characterData:true});
    createRoot(root).render(<h2>Before</h2>);`;
  await writeFile(join(app,'index.html'),'<div id="root"></div><script type="module" src="/src/main.jsx"></script>');
  await writeFile(join(app,'src/main.jsx'),source);
  await writeFile(join(app,'vite.config.mjs'),"export default {esbuild:{jsx:'automatic'}}");
  run(['cache',app,'--vite']);
  const {rpc}=await import('./http.mjs');
  const child=spawn(bin,['serve',app,'--pool','--vite'],{
    env:{...env,PATH:'',LIVEPAGE_BROWSER_WARM:'1',LIVEPAGE_STORE:join(app,'.livepage-store')},
    stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  const w=await rpc(admin,'workspaces',{});
  assert.equal((await rpc(w,'preview',{sandbox:true,selector:'h2',expect:'Before'})).text,'Before');
  const observed=once(signal,'request',{signal:AbortSignal.timeout(4000)});
  const result=await rpc(w,'editor/draft',{base:0,changes:{'src/main.jsx':source.replace('Before','After')}});
  assert.equal(result.savedRevision,1);
  // The page must observe the update without an intervening sandbox call.
  const [req]=await observed;
  assert.equal(req.url,'/seen/0','plain text should not inject a script');
  const check=await rpc(w,'preview',{sandbox:true,selector:'h2',base:1});
  assert.equal(check.text,'After');
  // A later receipt must never combine the newest revision with older text.
  for(const [base,label] of [[1,'Second'],[2,'Third']]){
    const saved=await rpc(w,'editor/draft',{base,changes:{'src/main.jsx':source.replace('Before',label)}});
    assert.equal(saved.savedRevision,base+1);
  }
  const last=await rpc(w,'preview',{sandbox:true,selector:'h2',expect:'Third',base:3});
  assert.equal(last.savedRevision,3);
  assert.equal(last.text,'Third');
});

test('a slow swap stylesheet leaves both preview and the deployed Vite site usable',async t=>{
  const {app}=await fixture(t);
  const url='https://fonts.googleapis.com/css2?family=Noto+Sans&display=swap';
  await writeFile(join(app,'index.html'),`<html><head>
    <link href="${url}" rel="stylesheet" />
    </head><body><h1></h1><script type="module" src="/src/main.ts"></script></body></html>`);
  const {path}=run(['cache',app,'--vite']);
  const child=spawn(bin,['serve',app,'--pool','--cache',path],{
    env:{...env,LIVEPAGE_STORE:join(app,'.livepage-store')},stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)}))[0]);
  const {rpc}=await import('./http.mjs');
  const w=await rpc(admin,'workspaces',{});
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  const {promise,resolve:release}=Promise.withResolvers();
  await page.route('https://fonts.googleapis.com/**',async route=>{
    await promise;
    await route.fulfill({contentType:'text/css',body:'h1{color:rgb(1,2,3)}'});
  });
  await page.goto(w.url+'site/',{waitUntil:'commit'});
  try{
    await page.waitForFunction(()=>document.querySelector('h1')?.innerText==='Before',null,{timeout:5000});
    assert.equal(await page.locator('link[data-lp-font]').getAttribute('media'),'print');
  }finally{release()}
  await page.waitForFunction(()=>getComputedStyle(document.querySelector('h1')).color==='rgb(1, 2, 3)');
  const zip=join(app,'out.zip');
  run(['build',app,'--cache',path,'--zip',zip]);
  const output=await readFile(zip);
  assert(output.includes('fonts.googleapis.com'));
  const html=execFileSync('unzip',['-p',zip,'index.html'],{encoding:'utf8'});
  assert(html.includes('<noscript>'));
  assert(!html.includes('data-lp-font'));
  const deployed=await browser.newPage();
  const slow=Promise.withResolvers();
  await deployed.route('https://fonts.googleapis.com/**',async route=>{
    await slow.promise;
    await route.fulfill({contentType:'text/css',body:'h1{color:rgb(1,2,3)}'});
  });
  await deployed.route('https://release.test/**',async route=>{
    const path=new URL(route.request().url()).pathname.slice(1)||'index.html';
    if(path==='favicon.ico')return route.fulfill({status:204});
    const body=execFileSync('unzip',['-p',zip,path]);
    await route.fulfill({body,contentType:path.endsWith('.html')?'text/html':'text/javascript'});
  });
  await deployed.goto('https://release.test/',{waitUntil:'commit'});
  try{
    await deployed.getByText('Before').waitFor({timeout:3000});
  }finally{slow.resolve()}
  await deployed.waitForFunction(()=>getComputedStyle(document.querySelector('h1')).color==='rgb(1, 2, 3)');
});

test('Vite exports keep large assets cacheable and respect explicit inlining',async t=>{
  const {app,file}=await fixture(t);
  const image=Buffer.alloc(32768,0xe2);
  await writeFile(join(app,'src/cover.png'),image);
  await writeFile(file,`import cover from './cover.png';
    document.querySelector("h1").textContent=cover;`);
  const emitted=async dir=>{
    const assets=join(app,dir,'assets');
    const names=await readdir(assets);
    const script=await readFile(join(assets,names.find(name=>name.endsWith('.js'))),'utf8');
    return {assets,script,png:names.filter(name=>name.endsWith('.png'))};
  };
  run(['build',app,'--vite']);
  const normal=await emitted('dist');
  assert.equal(normal.png.length,1);
  assert.deepEqual(await readFile(join(normal.assets,normal.png[0])),image);
  assert(normal.script.includes(normal.png[0]));
  assert(!normal.script.includes('data:image/png'));
  await writeFile(join(app,'vite.config.mjs'),'export default {build:{assetsInlineLimit:65536}}');
  run(['build',app,'--vite','--outDir','inline']);
  const inline=await emitted('inline');
  assert.equal(inline.png.length,0);
  assert(inline.script.includes('data:image/png;base64,'+image.toString('base64')));
});

test('an unpacked Vite release can load a lazy module and its image on a clean origin',async t=>{
  const {app,file,mount}=await fixture(t);
  await writeFile(join(app,'src/cover.svg'),'<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><rect width="12" height="12" fill="blue"/>'+ ' '.repeat(8192)+'</svg>');
  await writeFile(join(app,'src/album.ts'),`import cover from './cover.svg';
    const image=new Image();
    image.onload=()=>document.querySelector('h1').textContent='Album ready';
    image.src=cover;
    document.body.append(image);`);
  await writeFile(file,`const button=document.createElement('button');
    button.textContent='Open';
    button.onclick=()=>import('./album');
    document.body.append(button);`);
  const zip=join(app,'release.zip');
  run(['build',app,'--vite','--zip',zip]);
  execFileSync('unzip',['-q',zip,'-d',mount]);
  const server=spawn(bin,['preview','--dist',mount,'--json']);
  t.after(()=>server.kill());
  const {url}=JSON.parse((await once(server.stdout,'data',{signal:AbortSignal.timeout(5000)}))[0]);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  const errors=[];
  page.on('pageerror',error=>errors.push(error.message));
  page.on('response',r=>{if(r.status()>=400)errors.push(r.url())});
  await page.goto(url);
  for(let i=0;i<2;i++){
    if(i)await page.reload();
    await page.getByRole('button',{name:'Open'}).click({timeout:5000});
    await page.getByText('Album ready').waitFor({timeout:5000});
    assert.equal(await page.locator('img').evaluate(el=>el.naturalWidth),12);
    assert.match(await page.locator('img').getAttribute('src'),/assets\/cover-.*\.svg/);
  }
  assert.deepEqual(errors,[]);
});
