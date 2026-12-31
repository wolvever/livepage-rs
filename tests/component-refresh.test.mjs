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

test('a cached React component keeps input and state, links helpers into an independent release and resets changed hooks',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-refresh-'));
  t.after(()=>rm(root,{recursive:true,force:true,maxRetries:4}));
  const app=join(root,'checkout');
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  const put=(p,s)=>writeFile(join(app,p),s);
  await put('package.json','{"type":"module","scripts":{"dev":"vite"}}');
  await put('package-lock.json','{}');
  await put('index.html','<div id="app"></div><script type="module" src="/src/main.tsx"></script>');
  await put('src/main.tsx',"import {createRoot} from 'react-dom/client';import Panel from './Panel';createRoot(document.getElementById('app')).render(<Panel/>);");
  const panel='src/Panel.tsx';
  const source=(id='',init=2)=>
    "import {useState} from 'react';\n"+(id?"import {price} from './lib/"+id+"';\n":"")+
    "export function Heading(){return <h1>Basket</h1>}\n"+
    'function Panel(){const [n,setN]=useState('+init+');return <><Heading/><input/><button onClick={()=>setN(n+1)}>{'+(id?'price(n)':'n')+'}</button></>}\nexport default Panel;';
  await put(panel,source());
  const pack=JSON.parse(execFileSync(bin,['cache',app,'--vite','--build','--json']));
  const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_VITE_WARM:'0',LIVEPAGE_STORE:join(root,'state'),PATH:''};
  const pool=spawn(bin,['serve',app,'--cache',pack.path,'--pool'],{env,stdio:['ignore','pipe','inherit']});
  t.after(()=>pool.kill());
  const admin=JSON.parse((await once(pool.stdout,'data',{signal:AbortSignal.timeout(12000)}))[0]);
  const w=await rpc(admin,'workspaces',{});
  const chrome=await chromium.launch();t.after(()=>chrome.close());
  const tab=await chrome.newPage(),review=await chrome.newPage();
  tab.setDefaultTimeout(4000);review.setDefaultTimeout(4000);
  await tab.goto(w.previewUrl);
  const frame=tab.frameLocator('iframe[data-livepage]');
  await frame.locator('input').fill('draft');
  await frame.locator('button').click();
  await frame.locator('button').filter({hasText:'3'}).waitFor();
  await frame.locator('input').evaluate(input=>{globalThis.initialInput=input});
  for(const [base,id,mult] of [[0,'price',4],[1,'rate',5]]){
    const edit=await rpc(w,'editor/draft',{base,changes:{[panel]:source(id),['src/lib/'+id+'.ts']:'export function price(n:number){return n*'+mult+'}'}});
    assert.equal(edit.savedRevision,base+1,edit.error);
    await frame.locator('button').filter({hasText:String(3*mult)}).waitFor();
    assert.equal(await frame.locator('input').inputValue(),'draft');
    assert.ok(await frame.locator('input').evaluate(input=>input===globalThis.initialInput));
    const release=await rpc(w,'build',{base:base+1});
    await review.goto(release.reviewUrl);
    assert.equal(await review.locator('button').innerText(),String(2*mult));
    await review.locator('button').click();
    assert.equal(await review.locator('button').innerText(),String(3*mult));
  }
  await rpc(w,'editor/draft',{base:2,changes:{[panel]:source('rate',7)}});
  await frame.locator('button').filter({hasText:'35'}).waitFor();
  await frame.locator('button').click();
  await rpc(w,'editor/draft',{base:3,changes:{'src/lib/rate.ts':'export function price(n:number){return n*2}'}});
  await frame.locator('button').filter({hasText:'16'}).waitFor();
});
