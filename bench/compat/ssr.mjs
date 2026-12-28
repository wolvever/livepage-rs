// Run the real framework and its layouts on a disposable copy. A local route
// keeps the check independent of Shopify credentials and the external HN feed.
import {chromium} from 'playwright-core';
import {cp,mkdtemp,rm,mkdir,readFile,writeFile,symlink} from 'node:fs/promises';
import {join,resolve,dirname,basename} from 'node:path';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {tmpdir} from 'node:os';
import assert from 'node:assert/strict';
const [kind,source,modules]=process.argv.slice(2);
assert.ok(['next','nuxt'].includes(kind)&&source&&modules,'Use ssr.mjs next|nuxt CHECKOUT NODE_MODULES');
const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const root=await mkdtemp(join(tmpdir(),'lp-ssr-'));
const next=kind==='next';
let server,browser;
try{
  await cp(source,root,{recursive:true,filter:p=>!['.git','node_modules','.next','.nuxt','.output','.livepage'].includes(basename(p))&&!basename(p).startsWith('.env')});
  await symlink(resolve(modules),join(root,'node_modules'),'dir');
  if(next){
    // Vercel Commerce creates a cart on mount even in an offline checkout.
    // Stub only this external write in the disposable copy.
    const cart=join(root,'components/cart/actions.ts');
    const text=await readFile(cart,'utf8');
    await writeFile(cart,text.replace('let cart = await createCart();','if (!process.env.SHOPIFY_STORE_DOMAIN) return; let cart = await createCart();'));
  }
  const file=join(root,next?'app/lp-check/page.tsx':'app/pages/lp-check.vue');
  await mkdir(dirname(file),{recursive:true});
  const sourceFor=n=>next?
    `'use client';import {useEffect,useState} from 'react';
     export default function Check(){ const [n,set]=useState(0);const [ready,mounted]=useState(false); useEffect(()=>mounted(true),[]);
       return <button data-lp disabled={!ready} onClick={()=>set(n+1)}>Subtotal ${n} / {n}</button> }`:
    `<script setup lang="ts">const n=ref(0),ready=ref(false);onMounted(()=>{ready.value=true})</script>
     <template><button data-lp :disabled="!ready" @click="n++">Subtotal ${n} / {{n}}</button></template>`;
  await writeFile(file,sourceFor(12));
  const args=['dev',root,'--project','--json',...(next?['--','next','dev','--webpack']:[])];
  server=spawn(bin,args,{stdio:['ignore','pipe','inherit'],env:{...process.env,
    NEXT_TELEMETRY_DISABLED:'1',NUXT_TELEMETRY_DISABLED:'1',SITE_NAME:'Shop',CI:'1'}});
  const address=await Promise.race([once(server.stdout,'data').then(([data])=>{const info=JSON.parse(data);if(info.error)throw Error(info.error);return info[0].url}),
    once(server,'exit').then(([code])=>{throw Error('Dev server exited '+code)})]);
  const url=address+'lp-check';
  browser=await chromium.launch({channel:'chrome'});
  const page=await browser.newPage();
  page.on('pageerror',e=>console.error(e.message.slice(0,200)));
  const response=await page.goto(url,{waitUntil:'domcontentloaded',timeout:90000});
  assert.equal(response.status(),200);
  const html=await response.text();
  assert.match(html,/<button[^>]*data-lp[^>]*>Subtotal 12/);
  const button=page.locator('[data-lp]');
  await button.click({timeout:45000});
  await button.filter({hasText:'Subtotal 12 / 1'}).waitFor({timeout:15000});
  await writeFile(file,sourceFor(13));
  await button.filter({hasText:'Subtotal 13'}).waitFor({timeout:35000});
  console.log(kind,'SSR, hydration and live edit passed');
}finally{
  if(server&&server.exitCode===null&&server.signalCode===null){
    const done=once(server,'exit');
    server.kill('SIGTERM');
    await done;
  }
  await browser?.close();
  await rm(root,{recursive:true,force:true,maxRetries:5});
}
