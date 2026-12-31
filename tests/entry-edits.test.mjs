import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdir,mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve,join} from 'node:path';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {chromium} from 'playwright-core';
import {rpc} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

test('a cached React entry resolves new helpers without a dev server and mounts exactly once',async t=>{
  const app=await mkdtemp(join(tmpdir(),'lp-entry-'));
  t.after(()=>rm(app,{recursive:true,force:true,maxRetries:4}));
  await mkdir(join(app,'src'));
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  const put=(name,text)=>writeFile(join(app,name),text);
  await put('package.json','{"type":"module"}');
  await put('package-lock.json','{}');
  await put('index.html','<!doctype html><html><head data-app="app"><!-- boot --><script>globalThis.bootCount=(globalThis.bootCount||0)+1</script></head><body><div id="root"></div><script type="module" src="/src/start.tsx"></script></body></html>');
  await put('src/price.ts','export function init(o){globalThis.mode=o.mode}export const tax=3;export const unused="DROP_UNUSED_NAMESPACE_EXPORT"');
  // The entry must read the live binding after the call, even on a patched mount.
  await put('src/counter.ts','export let count=0;export function mount(){count++}');
  await put('src/start.css','h1 { color: rgb(10,20,30) }');
  const entry='src/start.tsx';
  const imports="import './start.css';import * as rates from './price';import {count as mounts,mount} from './counter';import {createRoot} from 'react-dom/client';";
  const page=value=>imports+'rates.init({mode:import.meta.env.MODE});mount();globalThis.mounts=mounts;createRoot(document.getElementById("root")).render(<h1>{'+value+'} {import.meta.env.MODE}</h1>);';
  await put(entry,page('rates.tax'));
  execFileSync(bin,['cache',app,'--vite','--json']);
  const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_VITE_WARM:'0',LIVEPAGE_STORE:join(app,'.state'),PATH:''};
  const child=spawn(bin,['serve',app,'--pool','--vite'],{env,stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const pool=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(12000)}))[0]);
  const w=await rpc(pool,'workspaces',{});
  const chrome=await chromium.launch();
  t.after(()=>chrome.close());
  const tab=await chrome.newPage();
  const scripts=[];
  tab.on('request',r=>{if(new URL(r.url()).pathname==='/site/__lp_entry.js')scripts.push(r.url())});
  await tab.goto(w.previewUrl);
  const h=tab.frameLocator('iframe[data-livepage]').locator('h1');
  const mode=(await h.innerText({timeout:4000})).split(' ')[1];
  async function check(value){
    const el=h.filter({hasText:value+' '+mode});
    await el.waitFor({timeout:3000});
    assert.equal(await el.evaluate(()=>globalThis.mounts),1);
    assert.equal(await el.evaluate(()=>globalThis.bootCount),1);
    assert.equal(await el.evaluate(()=>globalThis.mode),mode);
    assert.equal(await el.evaluate(()=>document.compatMode),'CSS1Compat');
  }
  const resources=()=>h.evaluate(()=>Array.from(document.querySelectorAll('script[src],link[rel=stylesheet],link[rel=modulepreload]'),el=>el.src||el.href).filter(url=>url.includes('/site/assets/')));
  await check(3);
  const assets=await resources();
  assert(assets.some(url=>url.includes('.js?lp=')));
  assert(assets.some(url=>url.includes('.css?lp=')));
  for(const url of assets.filter(url=>url.includes('.js?lp='))){
    const response=await fetch(url);
    assert.match(response.headers.get('cache-control'),/immutable/);
    assert.ok(!(await response.text()).includes('DROP_UNUSED_NAMESPACE_EXPORT'));
  }
  const total=page('lookup(rates.tax)').replace(imports,imports+"import {calc} from './cart/total';const lookup=calc;");
  const calc='src/cart/total.ts';
  const write=async(base,changes)=>{
    const v=await rpc(w,'editor/draft',{base,changes});
    assert.equal(v.savedRevision,base+1);
    assert.ok(!v.error,v.error);
  };
  await write(0,{[entry]:total,[calc]:'export function calc(t:number){return t+10}'});
  await check(13);
  assert.deepEqual(await resources(),assets);
  assert.equal(scripts.length,0);
  await write(1,{[calc]:'export function calc(t:number){return t*4}'});
  await check(12);
  await tab.reload();
  await check(12);
  // The shell must not download unversioned copies of the frame's cached assets.
  const hints=await tab.evaluate(()=>Array.from(document.querySelectorAll('link[rel=preload]'),el=>el.href));
  assert(hints.every(url=>assets.includes(url)));
  await write(2,{[entry]:page('rates.tax * 2'),[calc]:null});
  await check(6);
  assert.deepEqual(await resources(),assets);
  assert.equal(scripts.length,0);
  // Unsafe inline script data keeps the separate URL and the versioned graph.
  const guarded=page('rates.tax * 3')+'globalThis.raw="</sCrIpT><script>globalThis.leaked=1</script>";globalThis.node=document.currentScript;';
  await write(3,{[entry]:guarded});
  await check(9);
  assert.equal(scripts.length,1);
  assert.deepEqual(await resources(),assets);
  assert.equal(await h.evaluate(()=>globalThis.leaked),undefined);
  assert.equal(await h.evaluate(()=>globalThis.raw),'</sCrIpT><script>globalThis.leaked=1</script>');
});

test('a production graph links the changed entry and new local modules without Node',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-release-graph-'));
  t.after(()=>rm(root,{recursive:true,force:true,maxRetries:5}));
  const app=join(root,'checkout');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  const put=(p,s)=>writeFile(join(app,p),s);
  await put('package.json','{"type":"module","scripts":{"dev":"vite"}}');
  await put('package-lock.json','{}');
  await put('index.html','<div id="app"></div><script type="module" src="/src/main.tsx"></script>');
  await put('src/styles.css','h1{color:rgb(1,2,3)}');
  await put('.env.production','VITE_SITE=published\nVITE_UNUSED=skip-value\n');
  // A lazy chunk imports a live binding from the original entry chunk.
  await put('src/count.tsx',`export function Wrap({children}){return children}export const unused='NEVER_LINK_UNUSED_SYMBOL';export let value=0; export function next(){value++}
    export function later(){return import('./lazy')}`);
  await put('src/lazy.ts',`import {value} from './count';export function read(){return value+2}`);
  const entry='src/main.tsx',helper='src/lib/new.ts';
  const code=(v,imports='')=>`import {createRoot} from 'react-dom/client';import * as count from './count';import './styles.css';${imports}
    const later=count.later;count.next();const n=count.value;createRoot(document.getElementById('app')).render(<count.Wrap><h1 onClick={()=>later().then(m=>document.title=String(m.read()))}>{${v}} {import.meta.env.MODE} {import.meta.env['VITE_SITE']}</h1></count.Wrap>)`;
  await put(entry,code('n'));
  const pack=JSON.parse(execFileSync(bin,['cache',app,'--vite','--build','--json']));
  const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_VITE_WARM:'0',LIVEPAGE_STORE:join(root,'state'),PATH:''};
  const pool=spawn(bin,['serve',app,'--cache',pack.path,'--pool'],{env,stdio:['ignore','pipe','inherit']});
  t.after(()=>pool.kill());
  const admin=JSON.parse((await once(pool.stdout,'data',{signal:AbortSignal.timeout(12000)}))[0]);
  const w=await rpc(admin,'workspaces',{});
  const chrome=await chromium.launch();t.after(()=>chrome.close());
  const page=await chrome.newPage();
  const graph=[];
  async function verify(base,changes,expected){
    const edited=await rpc(w,'editor/draft',{base,changes});
    assert.equal(edited.savedRevision,base+1,edited.error);
    const release=await rpc(w,'build',{base:base+1});
    await page.goto(release.reviewUrl);
    const h=page.locator('h1');
    assert.equal(await h.innerText({timeout:5000}),expected+' production published');
    assert.equal(await h.evaluate(el=>getComputedStyle(el).color),'rgb(1, 2, 3)');
    await h.evaluate(el=>el.click());
    await page.waitForFunction(()=>document.title==='3',null,{timeout:4000,polling:25});
    const modules=await page.evaluate(()=>performance.getEntriesByType('resource').map(e=>e.name).filter(n=>n.endsWith('.js')));
    for(const url of modules)assert.ok(!(await (await fetch(url)).text()).includes('NEVER_LINK_UNUSED_SYMBOL'));
    graph.push(modules.map(n=>n.split('/').pop()).sort());
    assert.ok(graph.at(-1).length>=3);
  }
  await verify(0,{[entry]:code('n*7')},7);
  await verify(1,{[entry]:code('total(n)',"import {amount as total} from './lib/new';"),
    [helper]:'export function amount(x:number){return x+4}'},5);
  await verify(2,{[helper]:'export function amount(x:number){return x+9}'},10);
  const unchanged=graph[0].filter(k=>graph.every(list=>list.includes(k)));
  assert.ok(unchanged.length);
  assert.notDeepEqual(graph[1],graph[2]);
  // Each revision starts from the original graph. A forwarded call is
  // not the exported function itself. Never hand it to application code.
  for(const source of [code('n').replace('count.next();','const call=count.next;call();'),
    code('n').replace('count.value','count.unused.length')]){
    const separate=await rpc(admin,'workspaces',{});
    const edit=await rpc(separate,'editor/draft',{base:0,changes:{[entry]:source}});
    assert.ok(edit.error,'the full Vite path needs Node, absent from PATH');
    assert.equal(edit.savedRevision,0);
    await assert.rejects(rpc(separate,'build',{base:1}),/409/);
  }
  // This binding was never captured. A real production build must take over.
  const change=code('n').replace('VITE_SITE','VITE_UNUSED');
  const next=await rpc(w,'editor/draft',{base:3,changes:{[entry]:change}});
  assert.equal(next.savedRevision,4);
  await assert.rejects(rpc(w,'build',{base:4}),/409/);
  // A module with top-level work cannot move behind the static imports.
  const last=await rpc(w,'editor/draft',{base:4,changes:{
    [entry]:code('total(n)',"import {amount as total} from './lib/new';"),
    [helper]:'globalThis.sideEffect=1; export function amount(x:number){return x+9}'
  }});
  assert.equal(last.savedRevision,5);
  await assert.rejects(rpc(w,'build',{base:5}),/409/);
});
