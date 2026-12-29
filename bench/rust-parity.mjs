// Compare a real edit and production output with the installed Vite in Chrome.
// Run from the repository root after npm ci and cargo build --release.
import {execFileSync} from 'node:child_process';
import {mkdir,mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {chromium} from 'playwright-core';
import {build,createServer,preview} from 'vite';

const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const host={host:'127.0.0.1',port:0};
const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',VITE_PARITY:'visible'};
process.env.VITE_PARITY=env.VITE_PARITY;
const cases=[
  {name:'env',code:'const {MODE,DEV,PROD,SSR,BASE_URL,VITE_PARITY}=import.meta.env;const label=[MODE,DEV,PROD,SSR,BASE_URL,VITE_PARITY].join("/")',
    expected:'development/true/false/false///visible',built:'production/false/true/false/.//visible'},
  {name:'resolution',code:"import a from './value';import b from './also.js';import c from './math.mjs';import d from './data';const label=[a,b,c,d.n].join('/')",
    files:{'value.js':'export default 1','value.ts':'export default 99','also.ts':'export default 2','math.mts':'export default 3','data/index.json':'{"n":4}'},expected:'1/2/3/4'},
  {name:'aliases',config:true,code:"import {a} from '@app/one';import {b} from '~lib/two';const label=a+b",
    files:{'one.ts':"export const a='alias'",'lib/two.ts':"export const b='es'"},expected:'aliases'},
  {name:'cascade',code:"import './z.css';import './a.css';import './b.css';const label='order'",expected:'order',color:true,
    files:{'a.css':'h1{color:red}','z.css':'h1{color:green}','b.css':'h1{color:rgb(12,34,56)}'}},
  {name:'modules',code:"import classes from './card.module.css';const label='card'",expected:'card',color:true,
    files:{'card.module.css':'@media (min-width:1px){@supports(display:grid){:global(.dark) :is(.title,.subtitle){color:rgb(12,34,56)}}}'}},
  {name:'css-url',code:"import './theme/icons.css';const label='icon'",expected:'icon',image:true,
    files:{'theme/icons.css':"h1{background-image:url('../icons/icon.svg')}",'icons/icon.svg':'<svg xmlns="http://www.w3.org/2000/svg" width="12" height="5"/>'}},
  {name:'glob',code:"const pages=import.meta.glob(['./pages/**/*.ts','!./pages/**/skip.ts'],{eager:true,import:'title'});const label=Object.values(pages).join('/')",
    files:{'pages/a.ts':"export const title='a'",'pages/nested/b.ts':"export const title='b'",'pages/nested/skip.ts':"export const title='no'"},expected:'a/b',change:['pages/nested/b.ts',"export const title='c'",'a/c']},
  {name:'raw-glob',code:"const files=import.meta.glob('./docs/**/*.md',{query:'?raw',import:'default',eager:true});const label=files['./docs/en/note.md']",
    files:{'docs/en/note.md':'Read me'},expected:'Read me',change:['docs/en/note.md','Updated','Updated']},
  {name:'inline-url',code:"import icon from './icon.svg?inline';const label='icon';const bg='url('+JSON.stringify(icon)+')'",image:true,expected:'icon',
    files:{'icon.svg':'<svg xmlns="http://www.w3.org/2000/svg" width="12" height="5"/>'}},
];

async function fixture(root,vue,spec){
  const entry=vue?'src/main.ts':'src/main.tsx';
  const app=vue?'App.vue':'App.tsx';
  const cls=spec.name==='modules'?'classes.title':"''";
  const style=spec.name==='inline-url'?'{backgroundImage:bg}':'{}';
  const original=vue?
    `<script setup>\n${spec.code};\nconst version=1;</script><template><main class="dark"><h1 :class="${cls}" :style="${style}">{{label}}:{{version*3}}</h1></main></template>`:
    `import React from 'react';\n${spec.code};\nexport default function App(){const version=1;return <main className="dark"><h1 className={${cls}} style={${style}}>{label}:{version*3}</h1></main>}`;
  const config=`import {defineConfig} from 'vite';
    ${vue?"import vue from '@vitejs/plugin-vue';":''}
    ${spec.config?"import {fileURLToPath,URL} from 'node:url';import path from 'node:path';":''}
    export default defineConfig({plugins:[${vue?'vue()':''}]${spec.config?",resolve:{alias:{'@app':fileURLToPath(new URL('./src',import.meta.url)),'~lib':path.resolve(__dirname,'src/lib')}}":''}})`;
  await symlink(resolve('node_modules'),join(root,'node_modules'),'junction');
  const write=async(name,text)=>{
    const path=join(root,name);
    await mkdir(dirname(path),{recursive:true});
    await writeFile(path,text);
  };
  await write('package.json','{"type":"module","scripts":{"dev":"vite"}}');
  await write('index.html',`<div id="${vue?'app':'root'}"></div><script type="module" src="/${entry}"></script>`);
  if(vue||spec.config)await write('vite.config.mjs',config);
  await write(entry,vue?"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#app')":
    "import React from 'react';import {createRoot} from 'react-dom/client';import App from './App';createRoot(document.getElementById('root')).render(<App/>)");
  for(const [name,text] of Object.entries(spec.files??{}))await write('src/'+name,text);
  await write('src/'+app,original);
  const [file,source]=spec.change??[app,original.replace('version=1','version=2')];
  return {path:'src/'+file,edit:()=>write('src/'+file,source)};
}

async function check(browser,vue,spec,engine){
  const root=await mkdtemp(join(tmpdir(),'lp-rust-parity-'));
  const cli=(...args)=>JSON.parse(execFileSync(bin,[...args,'--json'],{cwd:root,env,encoding:'utf8',stdio:'pipe',timeout:60000}));
  const stock=engine==='vite';
  const config={root,logLevel:'silent',cacheDir:join(root,'.vite')};
  const result={engine,framework:vue?'Vue':'React',feature:spec.name};
  let dev,dist,local=false;
  const page=await browser.newPage();
  const errors=[];
  page.on('pageerror',err=>errors.push(err.message));
  const verify=async(phase,text)=>{
    try{
      await page.waitForFunction(({text,color,image,inline})=>{
        const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
        const h=doc.querySelector('h1');
        if(h?.textContent!==text||!h.checkVisibility())return false;
        if(color&&getComputedStyle(h).color!=='rgb(12, 34, 56)')return false;
        if(image){
          const src=getComputedStyle(h).backgroundImage.match(/^url\("(.*)"\)$/)?.[1];
          if(!src||inline&&!src.startsWith('data:image/'))return false;
          if(doc.probe?.src!==src){
            const img=new Image();img.src=src;
            doc.probe={src,img};
          }
          return doc.probe.img.complete&&doc.probe.img.naturalWidth===12;
        }
        return true;
      },{text,color:spec.color,image:spec.image,inline:spec.name==='inline-url'},{timeout:4000}).then(h=>h.dispose());
      result[phase]=true;
    }catch{
      result[phase]=false;
      result.observed=await page.evaluate(()=>{
        const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
        return doc.querySelector('h1')?.textContent?.slice(0,100);
      }).catch(()=>null);
    }
  };
  try{
    const {path,edit}=await fixture(root,vue,spec);
    let url,start=performance.now();
    const elapsed=()=>Math.round(10*(performance.now()-start))/10;
    if(stock){
      process.env.NODE_ENV="development";
      dev=await createServer({...config,server:host});
      await dev.listen();
      url=dev.resolvedUrls.local[0];
    }else{
      const [session]=cli('dev','-d');
      local=true;
      if(session.error)throw Error(session.error);
      url=session.url;
    }
    await page.goto(url,{waitUntil:'domcontentloaded'});
    await verify('preview',spec.expected+':3');
    result.readyMs=elapsed();
    if(!stock)result.start=cli('preview').engine;
    start=performance.now();
    await edit();
    const edited=spec.change?spec.change[2]+':3':spec.expected+':6';
    await verify('edit',edited);
    result.visibleEditMs=elapsed();
    if(stock){
      await dev.close();dev=null;
      process.env.NODE_ENV="production";
      start=performance.now();
      await build({...config,base:'./'});
    }else{
      const status=cli('preview','--after',path,'--wait','5000');
      result.end=status.engine;
      if(!status.revision||status.savedRevision!==status.revision)throw Error('edit not saved');
      start=performance.now();
      cli('build','--outDir','dist');
    }
    result.buildMs=elapsed();
    dist=await preview({root,configFile:false,preview:host,logLevel:'silent'});
    await page.goto(dist.resolvedUrls.local[0]);
    await verify('build',spec.built?spec.built+':6':edited);
    if(errors.length)result.error=errors[0].slice(0,150);
  }catch(e){result.error=String(e.stderr||e.stdout||e.message).split('\n')[0].slice(0,170)}
  finally{
    await page.close();
    await dev?.close();await dist?.close();
    try{if(local)cli('stop')}finally{await rm(root,{recursive:true,force:true,maxRetries:5})}
  }
  return result;
}

const browser=await chromium.launch({channel:'chrome'});
try{
  for(const vue of [false,true])for(const spec of cases){
    if(process.argv.length>2&&!process.argv.slice(2).includes(spec.name))continue;
    for(const engine of (process.env.ENGINES??'vite,rust').split(',')){
      const result=await check(browser,vue,spec,engine);
      console.log(JSON.stringify(result));
      if(result.error||!result.preview||!result.edit||!result.build||
        (engine==='rust'&&(result.start!=='rust'||result.end!=='rust')))process.exitCode=1;
    }
  }
}finally{await browser.close()}
