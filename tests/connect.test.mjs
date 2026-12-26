import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {once} from 'node:events';
import {resolve} from 'node:path';
import {chromium} from 'playwright-core';
import {exampleCopy} from '../scripts/example.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

test('v1 pairs Chrome once, scopes inspection to its tab and revokes live access',async t=>{
  const fixture=await exampleCopy('examples/react');
  const child=spawn(bin,['serve',fixture.root,'App.tsx'],{
    env:{...process.env,LIVEPAGE_PUBLIC_ORIGIN:'http://localhost:{port}'},stdio:['ignore','pipe','inherit']
  });
  t.after(async()=>{child.kill();await fixture.remove()});
  const {url,token}=JSON.parse((await once(child.stdout,'data'))[0]);
  const api=(route,data,extra={})=>fetch(url+'v1/'+route,{
    method:data?'POST':'GET',headers:{authorization:'Bearer '+token,'content-type':'application/json',...extra},
    body:data&&JSON.stringify(data)
  });
  assert.equal((await api('state',null,{authorization:'Bearer invalid'})).status,401);
  assert.equal((await api('pair',{},{origin:'https://other.invalid'})).status,403);
  assert.equal((await api('edit',{changes:{}})).status,400);
  assert.equal((await api('edit',{base:1,changes:{}})).status,409);
  assert.equal((await api('bundle',{base:1})).status,409);
  assert.equal((await api('state')).headers.get('cache-control'),'no-store');
  const env={...process.env,LIVEPAGE_URL:url,LIVEPAGE_TOKEN:token};
  const pair=JSON.parse(execFileSync(bin,['pair','--json'],{env}));
  const link=new URL(pair.url);
  assert.equal(link.hostname,'localhost');
  assert(!pair.url.includes(token));
  assert(link.hash&&!link.search);
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  assert.equal((await page.request.get(link.origin+'/')).status(),403);
  assert.equal(await page.locator('h1').count(),0);
  await page.goto(pair.url);
  await page.waitForSelector('h1',{timeout:5000});
  assert(!page.url().includes(link.hash));
  assert(!await page.evaluate(()=>document.cookie));
  assert.equal(await page.evaluate(async()=> (await fetch('/v1/state')).status),403);
  assert.equal(await page.evaluate(async()=> (await fetch('/state')).status),403);
  const second=await browser.newPage();
  await second.goto(pair.url);
  await second.getByText(/expired|invalid/i).waitFor({timeout:3000});
  await page.locator('h1').evaluate(node=>node.textContent='Only this tab');
  const inspect=await (await api('page',{base:0,viewer:pair.viewer,selector:'h1'})).json();
  assert.equal(inspect.text,'Only this tab');
  assert.equal(inspect.viewer,pair.viewer);
  const response=await api('edit',{base:0,changes:{'App.tsx':{find:'React preview',replace:'New preview'}}});
  assert.equal((await response.json()).savedRevision,1);
  await page.getByText('New preview',{exact:true}).waitFor({timeout:3000});
  const result=await api('unpair',{viewer:pair.viewer});
  assert.equal(result.status,200);
  await page.getByText('Disconnected').waitFor({timeout:3000});
  assert.equal((await api('page',{viewer:pair.viewer})).status,409);
  assert.equal(await page.evaluate(async()=> (await fetch('/vendor.js')).status),403);
  const fresh=await (await api('pair',{})).json();
  await page.goto(fresh.url);
  await page.getByText('New preview',{exact:true}).waitFor({timeout:4000});
  await page.getByText('Disconnect agent').click({timeout:3000});
  await page.getByText('Disconnected',{exact:true}).waitFor({timeout:3000});
  assert.equal((await api('page',{viewer:fresh.viewer})).status,409);
});
