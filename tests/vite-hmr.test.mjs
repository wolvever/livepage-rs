import {test} from 'node:test';
import assert from 'node:assert/strict';
import {once} from 'node:events';
import {spawn} from 'node:child_process';
import {mkdtemp,rm,symlink} from 'node:fs/promises';
import {join,resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {chromium} from 'playwright-core';

test('Vite transforms an accepted edit once while the browser request is in flight',{timeout:30000},async t=>{
  const cwd=await mkdtemp(join(tmpdir(),'lp-hmr-'));
  await symlink(resolve('node_modules'),join(cwd,'node_modules'),'junction');
  const child=spawn(process.execPath,[resolve('scripts/vite-dev.mjs'),'--worker'],{cwd});
  const exit=once(child,'exit');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(async()=>{
    child.stdin.end();
    await browser.close();
    await exit;
    await rm(cwd,{recursive:true,force:true,maxRetries:4});
  });
  const send=async message=>{
    const out=once(child.stdout,'data',{signal:AbortSignal.timeout(15000)});
    child.stdin.write(JSON.stringify(message)+'\n');
    return JSON.parse((await out)[0]);
  };
  const transformed=Promise.withResolvers();
  let log='';
  child.stderr.on('data',chunk=>{
    log+=chunk;
    if(log.includes('custom-transform-ran'))transformed.resolve();
  });
  const source=text=>'document.querySelector("h1").textContent="'+text+'";if(import.meta.hot)import.meta.hot.accept()';
  const {output:port}=await send({files:{
    'index.html':'<h1></h1><script type="module" src="/src/main.js"></script>',
    'src/main.js':source('before'),
    'vite.config.mjs':`export default {plugins:[{name:'custom',transform(code,id){
      if(id.endsWith('/src/main.js')&&code.includes('after')){
        console.error('custom-transform-ran');
        return code.replace('after','transformed');
      }
    }}]}`
  }});
  const page=await browser.newPage();
  const connected=Promise.withResolvers();
  page.on('websocket',socket=>socket.on('framereceived',({payload})=>{
    if(JSON.parse(payload).type==='connected')connected.resolve();
  }));
  const pending=Promise.withResolvers();
  await page.route(/\/src\/main\.js\?t=/,route=>pending.resolve(route));
  await page.goto('http://127.0.0.1:'+port+'/site/');
  await page.getByText('before').waitFor({timeout:6000});
  await connected.promise;
  await send({changes:{'src/main.js':source('after')}});
  const route=await pending.promise;
  await transformed.promise;
  await route.continue();
  await page.getByText('transformed').waitFor({timeout:6000});
  assert.equal(log.match(/custom-transform-ran/g)?.length,1);
});

test('a self-accepting React entry without exports reloads once per save',async t=>{
  const cwd=await mkdtemp(join(tmpdir(),'lp-refresh-'));
  await symlink(resolve('node_modules'),join(cwd,'node_modules'),'junction');
  const child=spawn(process.execPath,[resolve('scripts/vite-dev.mjs'),'--worker'],{cwd});
  const exit=once(child,'exit');
  const browser=await chromium.launch({channel:'chrome'});
  t.after(async()=>{
    child.stdin.end();
    await browser.close();
    await exit;
    await rm(cwd,{recursive:true,force:true,maxRetries:4});
  });
  const send=async message=>{
    const out=once(child.stdout,'data',{signal:AbortSignal.timeout(10000)});
    child.stdin.write(JSON.stringify(message)+'\n');
    return JSON.parse((await out)[0]);
  };
  // Refresh marks a component in the entry as an HMR boundary. The
  // bootstrap itself has no exports and cannot replace its running root.
  const source=n=>'document.body.textContent="visit '+n+'"';
  const {output}=await send({files:{
    'index.html':'<script type="module" src="/src/main.jsx"></script>',
    'src/main.jsx':source(0),
    'vite.config.mjs':`export default {plugins:[{name:'vite:react-refresh',transform(code,id){
      if(id.endsWith('/src/main.jsx'))return code+';if(import.meta.hot)import.meta.hot.accept(()=>import.meta.hot.invalidate())';
    }}]}`
  }});
  const page=await browser.newPage();
  const events=[];
  page.on('websocket',socket=>socket.on('framereceived',({payload})=>{
    const {type}=JSON.parse(payload);
    if(type==='update'||type==='full-reload')events.push(type);
  }));
  await page.goto('http://127.0.0.1:'+output+'/site/');
  for(let n=1;n<=3;n++){
    await page.getByText('visit '+(n-1)).waitFor({timeout:4000});
    const navigation=page.waitForEvent('framenavigated',{timeout:4000});
    await send({changes:{'src/main.jsx':source(n)}});
    await navigation;
    await page.getByText('visit '+n).waitFor({timeout:4000});
    assert.deepEqual(events,Array(n).fill('full-reload'));
  }
});
