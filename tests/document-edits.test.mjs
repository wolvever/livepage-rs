import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdir,mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {chromium} from 'playwright-core';
import {rpc,request} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

test('a standalone cached document loads its first TS import and exports without Node',async t=>{
  const dir=await mkdtemp(join(tmpdir(),'lp-document-'));
  const app=join(dir,'original'),children=[];
  t.after(async()=>{
    for(const child of children)if(child.exitCode===null)child.kill();
    await rm(dir,{recursive:true,force:true,maxRetries:5});
  });
  await mkdir(join(app,'src'),{recursive:true});
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  const put=(path,text)=>writeFile(join(app,path),text);
  await put('package.json','{"type":"module","scripts":{"dev":"vite"}}');
  await put('package-lock.json','{}');
  await put('src/main.tsx','throw Error("unused starter")');
  const html='<!doctype html><html><head><title>%MODE%</title></head><body><button>Price</button><output></output><script>globalThis.units=4</script></body></html>';
  await put('index.html',html);
  const cache=JSON.parse(execFileSync(bin,['cache',app,'--vite','--build','--json']));
  const env={...process.env,TMPDIR:dir,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_VITE_WARM:'0',LIVEPAGE_STORE:join(dir,'state'),PATH:''};
  async function start(...args){
    const child=spawn(bin,args,{env,stdio:['ignore','pipe','inherit']});
    children.push(child);
    return JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(12000)}))[0]);
  }
  const admin=await start('serve',app,'--pool','--cache',cache.path);
  const w=await rpc(admin,'workspaces',{});
  const browser=await chromium.launch();t.after(()=>browser.close());
  const page=await browser.newPage();
  page.setDefaultTimeout(4000);
  const errors=[];
  page.on('pageerror',e=>errors.push(e.message));
  await page.goto(w.previewUrl);
  const frame=page.frameLocator('iframe[data-livepage]');
  const entry=html.replace('</body>',`<script type="module">
    import {total as price} from './src/items/price';
    document.querySelector("button").onclick=()=>document.querySelector("output").textContent=price(globalThis.units)
  </script></body>`);
  const helper='src/items/price.ts';
  const price=n=>'export function total(units:number){return units*'+n+'}';
  async function save(base,changes){
    const result=await rpc(w,'editor/draft',{base,changes});
    assert.equal(result.savedRevision,base+1,result.error);
  }
  // A watcher can deliver the new file before the entry imports it.
  await save(0,{[helper]:price(5)});
  await save(1,{'index.html':entry});
  let priorEntry;
  for(const [revision,value] of [[2,20],[3,28]]){
    if(revision===3)await save(2,{[helper]:price(7)});
    await page.waitForFunction(previous=>{
      const doc=document.querySelector('iframe[data-livepage]')?.contentDocument;
      const entry=doc?.querySelector('script[type=module]');
      return entry && entry.getAttribute('src')!==previous && doc.readyState==='complete' && !!doc.querySelector('button').onclick;
    },priorEntry);
    priorEntry=await frame.locator('script[type=module]').getAttribute('src');
    await frame.locator('button').click();
    await frame.locator('output').filter({hasText:String(value)}).waitFor();
    assert.equal(await frame.locator('title').textContent(),'development');
    const zip=await request(w,'build',{base:revision,vite:true},{accept:'application/zip'});
    assert.equal(zip.status,200);
    const archive=join(dir,revision+'.zip'),out=join(dir,'out'+revision);
    await writeFile(archive,Buffer.from(await zip.arrayBuffer()));
    execFileSync('unzip',['-q',archive,'-d',out]);
    const published=await start('preview','--dist',out,'--json');
    const tab=await browser.newPage();
    tab.setDefaultTimeout(4000);
    await tab.goto(published.url);
    assert.equal(await tab.title(),'production');
    await tab.locator('button').click();
    assert.equal(await tab.locator('output').innerText(),String(value));
    await tab.close();
  }
  assert.deepEqual(errors,[]);
  // Reverting the document must drop both generated modules from the ZIP.
  await save(3,{'index.html':html});
  await frame.locator('script[type=module]').waitFor({state:'detached'});
  const zip=await request(w,'build',{base:4,vite:true},{accept:'application/zip'});
  assert.equal(zip.status,200);
  const archive=join(dir,'reverted.zip');
  await writeFile(archive,Buffer.from(await zip.arrayBuffer()));
  assert.doesNotMatch(execFileSync('unzip',['-Z1',archive],{encoding:'utf8'}),/assets\/[a-f0-9]{64}\.js/);
  assert.doesNotMatch(execFileSync('unzip',['-p',archive,'index.html'],{encoding:'utf8'}),/<script type="module"/);
});
