import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdir,mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {chromium} from 'playwright-core';
import {rpc} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const component=n=>`import {useState} from 'react';
  export default function Counter(){
    const [count,set]=useState(0);
    return <><h1>Initial</h1><button onClick={()=>set(count+1)}>{${n}} x {count}</button></>
  }`;
const sheet=n=>`button{color:rgb(${n},0,0)}`;

test('mixed prepared React and stylesheet edits retain the live component and survive reload',{timeout:30000},async t=>{
  const app=await mkdtemp(join(tmpdir(),'lp-mixed-'));
  const env={...process.env,LIVEPAGE_STORE:join(app,'db'),LIVEPAGE_VITE_WARM:'0',LIVEPAGE_BROWSER_WARM:'0'};
  await mkdir(join(app,'src'));
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  const css='src/page.css',react='src/Counter.tsx';
  for(const [file,source] of Object.entries({
    'package.json':'{"type":"module","livepage":{"imports":{"vue":["ref"]}}}','package-lock.json':'{}',
    'index.html':'<div id="root"></div><script type="module" src="/src/main.tsx"></script>',
    'src/main.tsx':"import './page.css';import Counter from './Counter';import {createRoot} from 'react-dom/client';createRoot(document.getElementById('root')).render(<Counter/>);",
    [react]:component(1),[css]:sheet(10)
  }))await writeFile(join(app,file),source);
  const pack=JSON.parse(execFileSync(bin,['cache',app,'--vite','--json'],{env,encoding:'utf8'}));
  const child=spawn(bin,['serve',app,'--pool','--cache',pack.path],{env,stdio:['ignore','pipe','inherit']});
  const done=once(child,'exit');
  t.after(async()=>{child.kill();await done;await rm(app,{recursive:true,force:true,maxRetries:4})});
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)}))[0]);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const label=text=>component(1).replace('Initial',text);
  for(const first of ['component','style','label']){
    const cssFirst=first==='style';
    const w=await rpc(admin,'workspaces',{});
    const page=await browser.newPage();
    let base=0;
    const save=async changes=>{
      const res=await rpc(w,'editor/draft',{base,changes});
      assert.equal(res.savedRevision,++base,res.error);
      assert.equal((await rpc(w,'preview',{})).engine,'vite',Object.keys(changes).join());
    };
    const check=(text,r)=>page.waitForFunction(([text,r])=>{
      const button=document.querySelector('iframe[data-livepage]')?.contentDocument?.querySelector('button');
      return button?.textContent===text&&getComputedStyle(button).color==='rgb('+r+', 0, 0)';
    },[text,r],{timeout:4000});
    await page.goto(w.previewUrl);
    await check('1 x 0',10);
    if(cssFirst){
      await save({[css]:sheet(20)});
      await check('1 x 0',20);
    }
    if(first==='label'){
      const heading=text=>page.frameLocator('iframe[data-livepage]').getByText(text,{exact:true}).waitFor({timeout:3000});
      await save({[react]:label('Title')});
      await heading('Title');
      await save({[css]:sheet(15)});
      await check('1 x 0',15);
      await heading('Title');
      await page.reload();
      await check('1 x 0',15);
      await heading('Title');
      await save({[react]:label('Renamed')});
      await heading('Renamed');
    }
    await save({[react]:component(2)});
    await check('2 x 0',cssFirst?20:first==='label'?15:10);
    await page.frameLocator('iframe[data-livepage]').locator('button').click();
    await check('2 x 1',cssFirst?20:first==='label'?15:10);
    for(const n of [30,40]){
      await save({[css]:sheet(n)});
      await check('2 x 1',n);
    }
    await page.reload();
    await check('2 x 0',40);
    if(first==='component'){
      // Hold a stylesheet response so the viewer skips the intermediate
      // undo revision. The next component patch must carry the undo too.
      const received=Promise.withResolvers(),release=Promise.withResolvers();
      await page.route('**/*.css?lp=*',async route=>{
        const response=await route.fetch();
        received.resolve(await response.text());
        await release.promise;
        await route.fulfill({response});
      },{times:1});
      try{
        await save({[css]:sheet(50)});
        assert.match(await received.promise,/rgb\(50/);
        await save({[css]:sheet(40)});
        await save({[react]:component(3)});
      } finally {release.resolve()}
    }else await save({[react]:component(3)});
    await check('3 x 0',40);
    await page.reload();
    await check('3 x 0',40);
    await save({[react]:"import {ref} from 'vue';"+component('ref(4).value')});
    await check('4 x 0',40);
    await page.reload();
    await check('4 x 0',40);
    if(first==='component'){
      const helper='src/lib/number.ts';
      await save({[helper]:"export const number=5",[react]:"import {number} from './lib/number';"+component('number')});
      await check('5 x 0',40);
      await page.frameLocator('iframe[data-livepage]').locator('button').click();
      await save({[css]:sheet(60)});
      await check('5 x 1',60);
      await save({[helper]:"export const number=6"});
      // A helper-only change must retain the component state until reload.
      await check('6 x 1',60);
      await page.reload();
      await check('6 x 0',60);
    }
    await page.close();
  }
});
