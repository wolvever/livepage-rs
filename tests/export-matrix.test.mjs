import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdir,mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {chromium} from 'playwright-core';
import {rpc,request} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const main='src/main.tsx',sfc='src/App.vue';
const react=code=>`import React,{useState} from 'react';import {createRoot} from 'react-dom/client';
  ${code}
  createRoot(document.getElementById('root')).render(<App/>);`;
const cart=(imports,total)=>react(`${imports}
  function App(){const [n,set]=useState(1);
    return <><button onClick={()=>set(n+1)}>Add item</button><output>Total {${total}}</output></>}`);
const rank=points=>`import React,{useState} from 'react';import styles from './Rank.module.css';
  export default function Rank(){const [score,set]=useState(0);
    return <><button onClick={()=>set(score+${points})}>Claim</button>
      <output className={styles.points}>{score} points</output></>}`;
const contact=name=>`import React from 'react';export default function Contact(){
  return <output>{location.hash.slice(2)}: ${name}</output>}`;
const calendar=rate=>`<script setup>
  import {ref,computed} from 'vue';const nights=ref(1);const total=computed(()=>nights.value*${rate})
  </script><template><button @click="nights++">Extend stay</button><output>Cost {{total}}</output></template>
  <style scoped>output {color:rgb(66,77,88)}</style>`;
const reports=label=>`<template><output>Report ${label}</output></template>`;

// Every pair keeps the same button. A stale archive can load and pass a text
// probe, but must fail the check for the specific result of the interaction.
const cases=[
  {
    name:'Standalone HTML retains inline events with an unused starter entry',
    files:{[main]:"throw Error('unused entry')",
      'index.html':'<button>Count</button><output></output><script>document.querySelector("button").onclick=()=>document.querySelector("output").textContent="One"</script>'},
    changes:{'index.html':'<button>Count</button><output></output><script>document.querySelector("button").onclick=()=>document.querySelector("output").textContent="Two"</script>'},
    before:'One',after:'Two'
  },
  {
    name:'React cart imports a new nested pricing helper',
    files:{[main]:cart('','n*10')},
    changes:{[main]:cart("import {price} from './shop/lib/price';",'price(n)'),
      'src/shop/lib/price.ts':'export function price(n:number){return n*10-3}'},
    before:'Total 20',after:'Total 17'
  },
  {
    name:'React scoreboard updates a component and CSS Module',
    files:{[main]:react("import App from './Rank'"),'src/Rank.tsx':rank(10),
      'src/Rank.module.css':'.points{color:rgb(20,30,40)}'},
    changes:{'src/Rank.tsx':rank(25),'src/Rank.module.css':'.points{color:rgb(10,90,60)}'},
    before:'10 points',after:'25 points',color:'rgb(10, 90, 60)'
  },
  {
    name:'React gallery loads a lazy module and a local image',
    files:{[main]:react(`function App(){const [photo,set]=useState(null);
      return <><button onClick={()=>import('./photo').then(set)}>Load photo</button>
        {photo&&<><img alt="Cover" src={photo.src}/><output>{photo.title}</output></>}</>}`),
      'src/photo.ts':"export {default as src} from './cover.svg';export const title='Summer'",
      'src/cover.svg':'<svg xmlns="http://www.w3.org/2000/svg" width="42" height="20"><circle r="8"/></svg>'+' '.repeat(5000)},
    changes:{'src/photo.ts':"export {default as src} from './cover.svg';export const title='Autumn'"},
    before:'Summer',after:'Autumn',image:42
  },
  {
    name:'React address book opens a nested hash route',
    files:{[main]:react(`import Contact from './Contact';
      function App(){const [route,set]=useState(location.hash);
        React.useEffect(()=>{const visit=()=>set(location.hash);
          addEventListener('hashchange',visit);return ()=>removeEventListener('hashchange',visit)},[]);
        return <><button onClick={()=>location.hash='/contacts/7'}>Details</button>
          {route==='#/contacts/7'&&<Contact/>}</>}`),'src/Contact.tsx':contact('Ana')},
    changes:{'src/Contact.tsx':contact('Ben')},before:'contacts/7: Ana',after:'contacts/7: Ben'
  },
  {
    name:'Vue booking updates a computed price with scoped styles',
    files:{[sfc]:calendar(30)},changes:{[sfc]:calendar(40)},
    before:'Cost 60',after:'Cost 80',color:'rgb(66, 77, 88)'
  },
  {
    name:'Vue dashboard loads an edited async SFC',
    files:{[sfc]:`<script setup>import {ref,defineAsyncComponent} from 'vue';
      const show=ref(false);const Report=defineAsyncComponent(()=>import('./Report.vue'))
      </script><template><button @click="show=true">Show report</button><Report v-if="show"/></template>`,
      'src/Report.vue':reports('May')},
    changes:{'src/Report.vue':reports('June')},before:'Report May',after:'Report June'
  },
  {
    name:'Vue inventory filters edited JSON data',
    files:{[sfc]:`<script setup>import {ref} from 'vue';import items from './items.json';
      const selected=ref('')</script><template>
      <button @click="selected=items.find(i=>i.count>0).name">In stock</button><output>{{selected}}</output></template>`,
      'src/items.json':'[{"name":"pear","count":1}]'},
    changes:{'src/items.json':'[{"name":"pear","count":0},{"name":"plum","count":2}]'},
    before:'pear',after:'plum'
  },
  {
    name:'Vue lesson index discovers a new module through a glob',
    files:{[sfc]:`<script setup>import {ref} from 'vue';const lessons=import.meta.glob('./lessons/*.ts',{eager:true});
      const names=ref('');const list=()=>names.value=Object.values(lessons).map(m=>m.default).sort().join(', ')
      </script><template><button @click="list">List lessons</button><output>{{names}}</output></template>`,
      'src/lessons/one.ts':"export default 'Geography'"},
    changes:{'src/lessons/two.ts':"export default 'History'"},before:'Geography',after:'Geography, History'
  }
];

async function run(t,browser,c){
  const dir=await mkdtemp(join(tmpdir(),'lp-export-matrix-'));
  const app=join(dir,'app'),children=[];
  t.after(async()=>{
    await Promise.all(children.map(async child=>{
      if(child.exitCode!==null||child.signalCode!==null)return;
      const done=once(child,'exit');child.kill();await done;
    }));
    await rm(dir,{recursive:true,force:true,maxRetries:5});
  });
  const vue=sfc in c.files;
  const entry=vue?'src/main.ts':main;
  const env={...process.env,TMPDIR:dir,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_VITE_WARM:'0',LIVEPAGE_STORE:join(dir,'state')};
  async function write(files){
    for(const [name,source] of Object.entries(files)){
      const file=join(app,name);
      await mkdir(dirname(file),{recursive:true});await writeFile(file,source);
    }
  }
  await write({
    'package.json':'{"type":"module","scripts":{"dev":"vite"}}','package-lock.json':'{}',
    'index.html':`<!doctype html><div id="root"></div><script type="module" src="/${entry}"></script>`,
    ...(vue?{'vite.config.mjs':"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}",
      [entry]:"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#root')"}:{}),
    ...c.files
  });
  await symlink(resolve('node_modules'),join(app,'node_modules'),'junction');
  async function start(...args){
    const child=spawn(bin,args,{env,stdio:['ignore','pipe','inherit']});
    children.push(child);
    return JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(15000)}))[0]);
  }
  const pack=JSON.parse(execFileSync(bin,['cache',app,'--vite','--build','--json'],{env}));
  const admin=await start('serve',app,'--pool','--cache',pack.path);
  const w=await rpc(admin,'workspaces',{});
  async function check(url,expected,preview=false){
    const page=await browser.newPage();
    try{
      const errors=[];
      const origin=new URL(url).origin;
      page.on('pageerror',e=>errors.push(e.message));
      page.on('request',r=>{
        if(!preview&&r.url().startsWith('http')&&new URL(r.url()).origin!==origin)errors.push(r.url());
      });
      page.on('response',r=>{if(r.status()>=400&&!r.url().endsWith('/favicon.ico'))errors.push(r.url())});
      page.setDefaultTimeout(5000);
      await page.goto(url);
      const root=preview?page.frameLocator('iframe[data-livepage]'):page;
      await root.getByRole('button').click();
      const result=root.locator('output');
      await result.filter({hasText:expected}).waitFor();
      assert.equal(await result.innerText(),expected);
      if(c.color&&expected===c.after)assert.equal(await result.evaluate(el=>getComputedStyle(el).color),c.color);
      if(c.image)assert.equal(await root.locator('img').evaluate(async img=>{await img.decode();return img.naturalWidth}),c.image);
      assert.deepEqual(errors,[]);
    }finally{await page.close()}
  }
  async function archive(base,expected){
    const res=await request(w,'build',{base,vite:true},{accept:'application/zip'});
    if(!res.ok)assert.fail(await res.text());
    const zip=join(dir,base+'.zip'),dist=join(dir,'dist'+base);
    await writeFile(zip,Buffer.from(await res.arrayBuffer()));
    execFileSync('unzip',['-q',zip,'-d',dist]);
    const published=await start('preview','--dist',dist,'--json');
    assert.notEqual(new URL(published.url).origin,new URL(w.previewUrl).origin);
    await check(published.url,expected);
  }
  await archive(0,c.before);
  const saved=await rpc(w,'editor/draft',{base:0,changes:c.changes});
  assert.equal(saved.savedRevision,1,saved.error);
  await check(w.previewUrl,c.after,true);
  const stale=await request(w,'build',{base:0,vite:true},{accept:'application/zip'});
  assert.equal(stale.status,409);
  await archive(1,c.after);
  // The same saved sources must produce the same behavior with stock Vite.
  await write(c.changes);
  const output=join(dir,'stock');
  execFileSync(process.execPath,[resolve('node_modules/vite/bin/vite.js'),'build',
    '--base','./','--outDir',output,'--emptyOutDir','--logLevel','error'],{cwd:app,env});
  const stock=await start('preview','--dist',output,'--json');
  await check(stock.url,c.after);
}

test('changed ZIPs run independently of the workspace',async t=>{
  const browser=await chromium.launch();
  t.after(()=>browser.close());
  for(const c of cases)await t.test(c.name,sub=>run(sub,browser,c));
});
