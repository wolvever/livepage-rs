import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn,execFileSync} from 'node:child_process';
import {once} from 'node:events';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {mkdtemp,mkdir,writeFile,symlink,rm,readFile} from 'node:fs/promises';
import {chromium} from 'playwright-core';
import {rpc,request} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const entry='src/main.tsx';
const app=code=>`import React from "react"; import {createRoot} from "react-dom/client";
${code}
createRoot(document.getElementById("root")!).render(<h1>{label}</h1>)`;
const html='<div id="root"></div><script type="module" src="./src/main.tsx"></script>';
async function fixture(t,extra={},selected=entry){
  const dir=await mkdtemp(join(tmpdir(),'lp-parity-'));
  const root=join(dir,'app');
  const write=async(name,data)=>{
    const file=join(root,name);
    await mkdir(join(file,'..'),{recursive:true});
    await writeFile(file,data);
  };
  for(const [name,data] of Object.entries({
    'package.json':'{"type":"module"}','index.html':html,
    [entry]:app('const label="Original";'),'src/lazy.ts':'export default "Lazy";',
    'public/config.json':'{"version":1}','public/robots.txt':'User-agent: *',
    'public/files/mark.png':Buffer.from([0,255,1]),...extra
  }))if(data!==null)await write(name,data);
  await symlink(resolve('node_modules'),join(root,'node_modules'));
  const child=spawn(bin,['serve',root,'--pool','--entry',selected],{stdio:['ignore','pipe','inherit'],
    env:{...process.env,LIVEPAGE_STORE:join(dir,'state'),LIVEPAGE_BROWSER_WARM:'0'}});
  t.after(async()=>{
    if(child.exitCode===null){const done=once(child,'exit');child.kill();await done}
    await rm(dir,{recursive:true,force:true});
  });
  const admin=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(30000)}))[0]);
  const open=()=>rpc(admin,'workspaces',{});
  return {dir,root,write,open,w:await open()};
}

async function viewer(t){
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  return browser.newPage();
}

test('pooled builds resolve added modules and exclude deleted glob matches in both Vite modes',async t=>{
  const {w,open,root}=await fixture(t);
  const other=await open();
  const page=await viewer(t);
  const changes={[entry]:app('import label from "./Added";'),'src/Added.ts':'export default "Added";'};
  assert.equal((await rpc(w,'editor/draft',{base:0,changes})).savedRevision,1);
  for(const mode of ['client','vite','web']){
    const b=await rpc(w,'build',{base:1,mode});
    await page.goto(b.reviewUrl);
    assert.equal(await page.locator('h1').innerText({timeout:4000}),'Added');
  }
  const updated=app('const label=Object.keys(import.meta.glob("./*.ts")).join(",");');
  const d=await rpc(w,'editor/draft',{base:1,changes:{[entry]:updated,'src/lazy.ts':null}});
  assert.equal(d.savedRevision,2,d.error);
  for(const mode of ['vite','web']){
    const b=await rpc(w,'build',{base:2,mode});
    await page.goto(b.reviewUrl);
    assert.equal(await page.locator('h1').innerText({timeout:4000}),'./Added.ts');
  }
  await page.goto((await rpc(other,'build',{mode:'vite'})).reviewUrl);
  assert.equal(await page.locator('h1').innerText({timeout:4000}),'Original');
  await assert.rejects(readFile(join(root,'src/Added.ts')),/ENOENT/);
});

test('public files, secondary inputs and a rebuildable owner archive stay distinct',async t=>{
  const {w,dir}=await fixture(t,{
    'vite.config.js':'export default {build:{rolldownOptions:{input:["index.html","about.html"]}}}',
    'about.html':'<h1>About</h1>','pnpm-lock.yaml':'lockfileVersion: 9',
    '.env':'PRIVATE=never-export','.npmrc':'private','private.txt':'do not export'
  });
  assert.equal(await (await fetch(w.url+'robots.txt')).text(),'User-agent: *');
  const b=await rpc(w,'build',{mode:'vite',manifest:true});
  const url=f=>new URL(f,b.reviewUrl);
  assert.match(await (await fetch(url('about.html'))).text(),/<h1>About/);
  assert.deepEqual(await (await fetch(url('config.json'))).json(),{version:1});
  assert(!b.files['package.json']);
  assert(!b.files['vite.config.js']);
  assert.equal((await fetch(w.url+'vite.config.js')).status,404);
  const zip=join(dir,'project.zip');
  await writeFile(zip,Buffer.from(await (await request(w,'GET editor/source.zip')).arrayBuffer()));
  const listing=execFileSync('unzip',['-Z1',zip],{encoding:'utf8'}).trim().split('\n');
  for(const path of ['package.json','pnpm-lock.yaml','index.html','src/main.tsx','vite.config.js','public/config.json','public/files/mark.png'])
    assert(listing.includes(path),path);
  assert(!listing.some(f=>/private|node_modules|\.env|\.npmrc/.test(f)));
  assert.deepEqual(execFileSync('unzip',['-p',zip,'public/files/mark.png']),Buffer.from([0,255,1]));
  const restored=join(dir,'restore');
  execFileSync('unzip',['-q',zip,'-d',restored]);
  await symlink(resolve('node_modules'),join(restored,'node_modules'));
  execFileSync(bin,['build','--vite','--base','/nested/'],{cwd:restored});
  assert.match(await readFile(join(restored,'dist/index.html'),'utf8'),/\/nested\/assets\//);
  assert.match(await readFile(join(restored,'dist/about.html'),'utf8'),/<h1>About/);
});

test('sandbox actions use short references, reject stale or ambiguous targets and leave viewers alone',async t=>{
  const {w}=await fixture(t,{[entry]:`import React from "react";import {createRoot} from "react-dom/client";
    function Form(){const [name,set]=React.useState("");const [answer,show]=React.useState("");
      return <><input aria-label="User" value={name} onChange={e=>set(e.target.value)}/>
        <button onClick={()=>show("Hello "+name)}>Save</button><button onClick={()=>show("Other")}>Save</button>
        <h1>{answer||"Ready"}</h1></>}
    createRoot(document.querySelector("#root")).render(<Form/>);`});
  const page=await viewer(t);
  await page.goto(w.previewUrl);
  await page.getByText('Ready').waitFor();
  const inspect=steps=>rpc(w,'preview',{sandbox:true,steps});
  const {controls}=await rpc(w,'preview',{sandbox:true});
  const [input,save]=controls;
  assert.match(input.ref,/^@/);
  assert.match((await inspect([{click:'button'}])).error,/2 matches/);
  const result=await inspect([{fill:input.ref,value:'River'},{click:save.ref}]);
  assert.match(result.text,/Hello River/);
  assert.equal(result.completed,2);
  assert.equal(await page.locator('h1').innerText(),'Ready');
  for(const extra of [{},{sandbox:true,viewer:'x'},{sandbox:true,steps:[{click:'button',bad:true}]}])
    assert.equal((await request(w,'preview',{steps:[{click:'button'}],...extra})).status,400);
  await rpc(w,'editor/draft',{base:0,changes:{[entry]:app('const label="New";')}});
  assert.match((await inspect([{click:save.ref}])).error,/stale/i);
});

test('task routes override public pages, reload on edit and ship without the live runtime',async t=>{
  const {w}=await fixture(t,{'public/offer.html':'fallback','tasks/offer.html':'<h1>Offer</h1>','tasks/info/index.htm':'<h1>Info</h1>'});
  const page=await viewer(t);
  await page.goto(w.url+'offer.html');
  assert.equal(await page.locator('h1').innerText({timeout:3000}),'Offer');
  assert.match(await (await fetch(w.url+'tasks/info/')).text(),/Info/);
  assert.deepEqual((await rpc(w,'preview',{})).pages,['/info/index.htm','/offer.html']);
  await rpc(w,'editor/draft',{base:0,changes:{'tasks/offer.html':'<h1>Saved</h1>'}});
  await page.getByText('Saved').waitFor({timeout:4000});
  const b=await rpc(w,'build',{});
  assert.equal(await (await fetch(new URL('offer.html',b.reviewUrl))).text(),'<h1>Saved</h1>');
  await rpc(w,'editor/draft',{base:1,changes:{'tasks/offer.html':null}});
  assert.equal(await (await fetch(w.url+'offer.html')).text(),'fallback');
});

test('visual selection resolves a unique row by value, reports the data line and edits only its literal',async t=>{
  const src=`import React from "react";import {createRoot} from "react-dom/client";
const rows=[{label:'North'},
  {label:'South'}];
createRoot(document.querySelector('#root')).render(<main>{rows.map(r=><button key={r.label}>{r.label}</button>)}</main>);`;
  const {w}=await fixture(t,{[entry]:src});
  const page=await viewer(t);
  await page.goto(w.previewUrl);
  await page.getByText('South').waitFor();
  const located=await rpc(w,'editor/actions',{base:0,action:'locate',selector:'button:last-child'});
  assert.equal(located.location.line,3);
  assert.equal(located.location.kind,'data');
  assert.equal(located.target.instances,2);
  const change={base:0,target:located.target,scope:'one',field:'text',value:'West'};
  await rpc(w,'editor/draft',change);
  await page.getByText('West').waitFor({timeout:4000});
  assert.deepEqual(await page.locator('main button').allTextContents(),['North','West']);
  await assert.rejects(rpc(w,'editor/draft',change),/conflict/);
});

test('native React mounts an entry that imports the default client',async t=>{
  const {w}=await fixture(t,{[entry]:`import React from "react";
    import ReactDOM from "react-dom/client";
    ReactDOM.createRoot(document.getElementById('root')).render(<strong>Mounted</strong>);`});
  const page=await viewer(t);
  await page.goto(w.url);
  await page.locator('strong',{hasText:'Mounted'}).waitFor({timeout:4000});
});

test('local Vite dev runs project transforms, preserves live state on HMR, and builds production bytes',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-vite-'));
  await symlink(resolve('node_modules'),join(root,'node_modules'));
  await mkdir(join(root,'src'));
  await writeFile(join(root,'package.json'),'{"type":"module"}');
  await writeFile(join(root,'index.html'),'<input><h1></h1><script type="module" src="/src/main.ts"></script>');
  await writeFile(join(root,'vite.config.js'),'export default {define:{__TITLE__:JSON.stringify("Config ")}}');
  const update=label=>writeFile(join(root,'src/main.ts'),`document.querySelector('h1').textContent=__TITLE__+'${label}'; if(import.meta.hot)import.meta.hot.accept();`);
  await update('one');
  const child=spawn(bin,['dev',root,'--vite','--json'],{stdio:['ignore','pipe','inherit'],env:{...process.env,LIVEPAGE_BROWSER_WARM:'0'}});
  t.after(async()=>{
    if(child.exitCode===null){const done=once(child,'exit');child.kill();await done}
    // Node flushes the compile cache while the worker exits.
    await rm(root,{recursive:true,force:true,maxRetries:5});
  });
  const [server]=JSON.parse((await once(child.stdout,'data',{signal:AbortSignal.timeout(30000)}))[0]);
  assert(!server.error,server.error);
  const page=await viewer(t);
  const errors=[];
  page.on('pageerror',e=>errors.push(e.message));
  const connected=page.waitForEvent('console',{predicate:m=>m.text().includes('[vite] connected'),timeout:10000}).catch(()=>null);
  await page.goto(server.url);
  const frame=page.frameLocator('iframe[data-livepage]');
  await frame.getByText('Config one').waitFor({timeout:8000});
  assert(await connected,'Vite dev client did not connect');
  assert.equal(await frame.locator('body').evaluate(el=>el.ownerDocument.location.pathname),'/site/');
  const source=new URL('/site/src/main.ts',server.url);
  const etag=(await fetch(source)).headers.get('etag');
  assert(etag);
  const revalidate=()=>fetch(source,{headers:{'If-None-Match':etag}});
  assert.equal((await revalidate()).status,304);
  await frame.locator('input').fill('keep');
  await update('two');
  await frame.getByText('Config two').waitFor({timeout:8000});
  assert.equal(await frame.locator('input').inputValue(),'keep');
  assert.equal((await revalidate()).status,200);
  assert.deepEqual(errors,[]);
  const w=JSON.parse(await readFile(join(root,'.livepage/session.json'),'utf8'));
  assert.equal((await rpc(w,'preview',{})).engine,'vite-dev');
  const build=await rpc(w,'build',{});
  await page.goto(build.reviewUrl);
  await page.getByText('Config two').waitFor({timeout:6000});
  assert.equal(await page.locator('script[src*="@vite"]').count(),0);
  await writeFile(join(root,'src','extra.ts'),'export const extra="Loaded";');
  await writeFile(join(root,'src','main.ts'),"import {extra} from './extra'; document.querySelector('h1').textContent=extra; if(import.meta.hot)import.meta.hot.accept()");
  const status=await rpc(w,'preview',{sandbox:true,expect:'Loaded',waitMs:5000});
  assert.equal(status.text,'Loaded',status.error);
});

test('a Vue bootstrap loads SFC styles, saves a new component and emits both Vite releases',async t=>{
  const {w}=await fixture(t,{
    [entry]:null,
    'src/main.ts':"import {createApp} from 'vue';import App from './App.vue';createApp(App).mount('#root');",
    'src/App.vue':'<template><h1>Original</h1></template><style scoped>h1{color:rgb(10,20,30)}</style>',
    'index.html':html.replace('main.tsx','main.ts'),
    'vite.config.js':"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}",
  },'index.html');
  const page=await viewer(t);
  await page.goto(w.previewUrl);
  const frame=page.frameLocator('iframe[data-livepage]');
  await frame.getByText('Original').waitFor({timeout:6000});
  assert.equal(await frame.locator('h1').evaluate(el=>el.ownerDocument.defaultView.getComputedStyle(el).color),'rgb(10, 20, 30)');
  const changes={
    'src/App.vue':'<script setup>import Card from "./Card.vue";</script><template><Card/></template>',
    'src/Card.vue':'<template><h1>Updated</h1></template>'
  };
  const d=await rpc(w,'editor/draft',{base:0,changes});
  assert.equal(d.savedRevision,1,d.error);
  await frame.getByText('Updated').waitFor({timeout:6000});
  for(const mode of ['client','vite','web']){
    const b=await rpc(w,'build',{base:1,mode});
    await page.goto(b.reviewUrl);
    await page.getByText('Updated').waitFor({timeout:6000});
  }
});

test('preview and release select native or project Vite for each feature',async t=>{
  const page=await viewer(t);
  const lazy=`import React from "react";import {createRoot} from "react-dom/client";
    import("./lazy").then(m=>createRoot(document.querySelector("#root")).render(<h1>{m.default}</h1>));`;
  for(const [feature,source,expected,extra] of [
    ['dynamic import',lazy,'Lazy',{}],
    ['glob',app('const label=Object.keys(import.meta.glob("./*.ts")).join(",");'),'./lazy.ts',{}],
    ['define',app('const label=__TITLE__;'),'From config',{'vite.config.js':'export default {define:{__TITLE__:JSON.stringify("From config")}}'}],
    ['Vite alias',app('import label from "~card";'),'Lazy',{
      'vite.config.mjs':"export default {resolve:{alias:{'~card':new URL('./src/lazy.ts',import.meta.url).pathname}}}"}],
    ['CSS import',app('import "./main.css";const label="Imported";'),'Imported',{
      'src/main.css':'@import "./tone.css";','src/tone.css':'h1{color:rgb(10,20,30)}'}],
    ['PostCSS',app('import "./main.css";const label="Processed";'),'Processed',{
      'src/main.css':'h1{color:red}',
      'postcss.config.mjs':"export default {plugins:[{postcssPlugin:'tone',Declaration(d){if(d.value==='red')d.value='rgb(10,20,30)'}}]}"}],
    ['PostCSS module',app('import classes from "./tone.module.css";const label="Together";').replace('<h1>','<h1 className={classes.title}>'),'Together',{
      'src/tone.module.css':'.title{color:red}',
      'postcss.config.mjs':"export default {plugins:[{postcssPlugin:'tone',Declaration(d){if(d.value==='red')d.value='rgb(10,20,30)'}}]}"}],
    ['Vue CSS modules',"import {createApp} from 'vue';import Card from './Card.vue';createApp(Card).mount('#root');",'Styled',{
      'vite.config.mjs':"import vue from '@vitejs/plugin-vue';export default {plugins:[vue()]}",
      'src/Card.vue':'<template><h1 :class="$style.label">Styled</h1></template><style module>.label{color:rgb(10,20,30)}</style>'}],
    ['computed configuration',app("const label=TEXT;"),'Custom',{
      'vite.config.mjs':"export default ()=>({define:{TEXT:JSON.stringify('Custom')}})"}],
    ['module CSS',app('import classes from "./title.module.css";const label="Color";').replace('<h1>','<h1 className={classes.title}>'),'Color',{'src/title.module.css':'.title{color:rgb(10,20,30)}'}],
  ]){
    await t.test(feature,async sub=>{
      const {w}=await fixture(sub,{[entry]:source,...extra});
      const native=feature!=='computed configuration';
      assert.equal((await rpc(w,'preview',{})).engine,native?'rust':'vite');
      await page.goto(w.previewUrl);
      const inspect=async heading=>{
        assert.equal(await heading.innerText({timeout:6000}),expected);
        if(feature.includes('CSS'))assert.equal(await heading.evaluate(el=>el.ownerDocument.defaultView.getComputedStyle(el).color),'rgb(10, 20, 30)');
      };
      await inspect(native?page.locator('h1'):page.frameLocator('iframe[data-livepage]').locator('h1'));
      await page.goto((await rpc(w,'build',{})).reviewUrl);
      await inspect(page.locator('h1'));
    });
  }
});

test('public inside src is an editable module folder, distinct from root public assets',async t=>{
  const path='src/pages/public/Title.ts';
  const {w,open}=await fixture(t,{
    [entry]:app('import label from "./pages/public/Title";'),
    [path]:'export default "Visible";'
  });
  const sibling=await open();
  const page=await viewer(t);
  async function title(session,mode){
    const b=await rpc(session,'build',{mode});
    await page.goto(b.reviewUrl);
    return page.locator('h1').innerText({timeout:4000});
  }
  assert.equal(await title(w,'vite'),'Visible');
  const edit=await rpc(w,'editor/draft',{base:0,changes:{[path]:'export default "Updated";'}});
  assert.equal(edit.savedRevision,1,edit.error);
  assert.equal(await title(w,'client'),'Updated');
  assert.equal(await title(sibling,'vite'),'Visible');
});
