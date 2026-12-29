import assert from 'node:assert/strict';
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {mkdir,mkdtemp,readdir,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {test} from 'node:test';
import {chromium} from 'playwright-core';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',PATH:''};

async function check(t,entry,component,files){
  const root=await mkdtemp(join(tmpdir(),'livepage-entry-'));
  t.after(()=>rm(root,{recursive:true,force:true}));
  await mkdir(join(root,'src'));
  await mkdir(join(root,'public'));
  await symlink(resolve('node_modules'),join(root,'node_modules'),'junction');
  await writeFile(join(root,'package.json'),'{"type":"module","scripts":{"dev":"vite"}}');
  for(const [name,source] of Object.entries(files))await writeFile(join(root,name),source);
  const child=spawn(bin,['dev',root,'--json'],{env,stdio:['ignore','pipe','inherit']});
  t.after(async()=>{
    if(child.exitCode===null&&child.signalCode===null){
      const done=once(child,'exit');
      child.kill();
      await done;
    }
  });
  const [line]=await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)});
  const [session]=JSON.parse(line);
  assert.equal(session.entry,entry);
  assert(!session.error,session.error);
  const chrome=await chromium.launch({channel:'chrome'});
  t.after(()=>chrome.close());
  const page=await chrome.newPage();
  page.setDefaultTimeout(6000);
  const errors=[];
  page.on('pageerror',err=>errors.push(err.message));
  await page.goto(session.url);
  const heading=page.locator('h1');
  assert.equal(await heading.innerText(),'Original');
  assert.equal(await heading.evaluate(h=>getComputedStyle(h).color),'rgb(2, 3, 4)');
  if(files['src/icon.svg']||files['public/icon.svg']){
    assert.equal(await page.locator('img').evaluate(async img=>{await img.decode();return img.naturalWidth}),12);
  }
  await writeFile(join(root,component),files[component].replace('Original','Updated'));
  await page.getByText('Updated',{exact:true}).waitFor();
  const out=join(root,'dist');
  execFileSync(bin,['build',root,'--outDir',out],{env,stdio:'pipe',timeout:10000});
  await page.goto('file://'+join(out,'index.html'));
  assert.equal(await heading.innerText(),'Updated');
  assert.deepEqual(errors,[]);
}

test('native React runs JSX in src/index.js and imported .js files without Node',t=>
  check(t,'src/index.js','src/App.js',{
    'src/index.js':"import {createRoot} from 'react-dom/client';import App from './App';import './app.css';createRoot(document.getElementById('root')).render(<App/>);",
    'src/App.js':"import icon from './icon.svg';import {nanoid} from 'nanoid';export default function App(){return <><h1 id={nanoid()}>Original</h1><img src={icon}/></>}",
    'src/icon.svg':'<svg width="12" height="12" xmlns="http://www.w3.org/2000/svg"><circle cx="6" cy="6" r="6"/></svg>',
    'src/app.css':'h1{color:rgb(2,3,4)}'
  }));

test('native Vue runs a standard main.ts bootstrap, scoped CSS and #app without Node',t=>
  check(t,'src/main.ts','src/App.vue',{
    'index.html':'<!doctype html><html><head><meta charset="utf-8"></head><body><div id="app"></div><script type="module" src="/src/main.ts"></script></body></html>',
    'vite.config.ts':"import { defineConfig } from 'vite';import vue from '@vitejs/plugin-vue';export default defineConfig({ plugins: [vue()], });",
    'src/main.ts':"import {createApp} from 'vue';import App from './App.vue';import './base.css';createApp(App).mount('#app');",
    'src/App.vue':'<template><h1>Original</h1></template><style scoped>h1{font-size:24px}</style>',
    'src/base.css':'#app h1{color:rgb(2,3,4)}'
  }));

test('auto dev respects a Vite config with generated modules and keeps its cache after shutdown',async t=>{
  const root=await mkdtemp(join(tmpdir(),'livepage-auto-'));
  // Node can still be flushing bytecode when the parent exits.
  t.after(()=>rm(root,{recursive:true,force:true,maxRetries:4}));
  await mkdir(join(root,'src'));
  await symlink(resolve('node_modules'),join(root,'node_modules'),'junction');
  await writeFile(join(root,'package.json'),'{"type":"module","scripts":{"dev":"vite"}}');
  await writeFile(join(root,'index.html'),'<div id="app"></div><script type="module" src="/src/main.ts"></script>');
  await writeFile(join(root,'src/main.ts'),"import text from 'virtual:message';document.querySelector('#app').textContent=text;");
  await writeFile(join(root,'vite.config.js'),`export default {
    plugins:[{name:'message',apply:'serve',
      resolveId(id){if(id==='virtual:message')return id},
      load(id){if(id==='virtual:message')return 'export default "served"'}
    }]
  }`);
  const child=spawn(bin,['dev',root,'--json'],{env:{...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_PROFILE:'1'},stdio:['ignore','pipe','pipe']});
  let profile='';
  child.stderr.on('data',chunk=>{profile+=chunk});
  try {
    const [line]=await once(child.stdout,'data',{signal:AbortSignal.timeout(20000)});
    const [session]=JSON.parse(line);
    assert(!session.error,session.error);
    const chrome=await chromium.launch({channel:'chrome'});
    t.after(()=>chrome.close());
    const page=await chrome.newPage();
    await page.goto(session.url);
    await page.frameLocator('iframe[data-livepage]').getByText('served').waitFor({timeout:6000});
  } finally {
    if(child.exitCode===null&&child.signalCode===null){
      const done=once(child,'exit');child.kill();await done;
    }
  }
  assert.match(profile,/livepage vite-create-server [0-9.]+ ms/);
  assert.match(profile,/livepage workspace-and-render [0-9.]+ ms/);
  assert((await readdir(join(root,'.livepage','vite'))).length>0);
});

test('auto dev keeps extra HTML and scripts in the document',async t=>{
  const root=await mkdtemp(join(tmpdir(),'livepage-shell-'));
  t.after(()=>rm(root,{recursive:true,force:true}));
  await mkdir(join(root,'src'));
  await writeFile(join(root,'index.html'),'<body><header>Keep this</header><div id="app"></div><script type="module" src="/src/main.js"></script></body>');
  await writeFile(join(root,'src/main.js'),"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#app');");
  await writeFile(join(root,'src/App.vue'),'<template>hello</template>');
  const child=spawn(bin,['dev',root,'--json'],{env,stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const [line]=await once(child.stdout,'data',{signal:AbortSignal.timeout(10000)});
  const [session]=JSON.parse(line);
  assert.equal(session.entry,'index.html');
});

test('native aliases, lazy import, public asset and CSS modules work together',t=>
  check(t,'src/index.js','src/Button.js',{
    'tsconfig.json':JSON.stringify({compilerOptions:{paths:{'~ui/*':['./src/*']}}}),
    'src/index.js':"import {createRoot} from 'react-dom/client';import {lazy,Suspense} from 'react';import './app.css';const Button=lazy(()=>import('~ui/Button'));createRoot(document.getElementById('root')).render(<Suspense fallback={null}><Button/></Suspense>);",
    'src/Button.js':"import style from './Button.module.css';import icon from '/icon.svg';export default function Button(){return <h1 className={style.title}><img src={icon}/>Original</h1>}",
    'src/Button.module.css':'.title:hover{opacity:.9} .title{color:rgb(2, 3, 4)}',
    'src/app.css':'.title {color:red}',
    'public/icon.svg':'<svg width="12" height="12" xmlns="http://www.w3.org/2000/svg"></svg>'
  }));

test('native Vue recognizes a static Vite alias in a standard shell without Node',t=>
  check(t,'src/main.ts','src/App.vue',{
    'index.html':'<div id="app"></div><script type="module" src="/src/main.ts"></script>',
    'vite.config.ts':"import {defineConfig} from 'vite';import vue from '@vitejs/plugin-vue';import {fileURLToPath} from 'node:url';export default defineConfig({plugins:[vue()],resolve:{alias:{'~app':fileURLToPath(new URL('./src',import.meta.url))}}})",
    'src/main.ts':"import {createApp} from 'vue';import App from './App.vue';import '~app/base.css';createApp(App).mount('#app');",
    'src/App.vue':'<template><h1>Original</h1></template>',
    'src/base.css':'#app h1{color:rgb(2,3,4)}'
  }));

test('a Vue MTS entry can mount, edit and export through a shared runtime',t=>
  check(t,'src/main.mts','src/App.vue',{
    'index.html':'<div id="app"></div><script type="module" src="/src/main.mts"></script>',
    'src/main.mts':"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#app');",
    'src/App.vue':'<template><h1>Original</h1></template><style>h1{color:rgb(2,3,4)}</style>'
  }));
