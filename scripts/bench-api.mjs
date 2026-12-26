// One writable pool, real React + Tailwind, and a 1 MiB source outside the import graph.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {writeFile,readFile,mkdtemp,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve,join} from 'node:path';
import {chromium} from 'playwright-core';
import {exampleCopy} from './example.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const fixture=await exampleCopy('examples/react');
const store=await mkdtemp(join(tmpdir(),'lp-bench-'));
const path='App.tsx',source=await readFile(join(fixture.root,path),'utf8');
await writeFile(join(fixture.root,'large.ts'),'//'+ 'x'.repeat(1<<20));
const proc=spawn(bin,['serve',fixture.root,'--template','--entry',path],{
  env:{...process.env,LIVEPAGE_STORE:store},stdio:['ignore','pipe','inherit']});
async function call(session,route,body={},method='POST',accept='application/json'){
  const res=await fetch(session.url+'v2/'+route,{
    method,headers:{authorization:'Bearer '+session.token,'content-type':'application/json',accept},
    body:method==='GET'?undefined:JSON.stringify(body)});
  if(!res.ok)throw Error(route+' '+res.status+' '+await res.text());
  if(res.status===204)return;
  if(accept==='application/zip')return (await res.arrayBuffer()).byteLength;
  const data=await res.json();
  assert(!data.error,route+' '+data.error);
  return data;
}
async function time(name,fn,n=30){
  const samples=[];
  for(let i=0;i<n;i++){
    const start=performance.now();
    await fn(i);
    samples.push(performance.now()-start);
  }
  const first=samples[0];
  samples.sort((a,b)=>a-b);
  const ms=x=>+x.toFixed(3);
  console.log(JSON.stringify({name,n,first:ms(first),p50:ms(samples[Math.ceil(n*.50)-1]),p95:ms(samples[Math.ceil(n*.95)-1])}));
}
let browser;
try{
  const admin=JSON.parse((await once(proc.stdout,'data',{signal:AbortSignal.timeout(30000)}))[0]);
  const work=await call(admin,'workspaces');
  const api=(...args)=>call(work,...args);
  const peers=[];
  await time('open',async()=>peers.push(await call(admin,'workspaces')));
  await time('close',()=>call(admin,'workspaces/'+peers.pop().id,{},'DELETE'));
  await time('preview',()=>api('preview'));
  await time('files',()=>api('source',{},'GET'));
  let hash;
  await time('largeRead',async()=>{
    const data=await api('source?path=large.ts&offset=768000',{},'GET');
    assert.equal(data.source.length,16000);
    hash=data.sha256;
  });
  await time('after',()=>api('preview',{after:{path:'large.ts',sha256:hash}}));
  await time('lintNoRules',async()=>assert.equal((await api('lint')).ok,false),10);
  if(process.argv.includes('--typescript')){
    const config=join(fixture.root,'tsconfig.json');
    await writeFile(config,JSON.stringify({compilerOptions:{target:'ES2020',skipLibCheck:true,types:[]},files:['large.ts']}));
    await time('typescript',async()=>{
      const report=await api('lint');
      assert(report.ok,JSON.stringify(report.failures));
      assert.equal(report.run[0].tool,'typescript');
    },3);
    await rm(config);
  }
  let last='React preview',base=0;
  await time('sourceEdit',async i=>{
    const next='Sample '+i;
    const r=await api('source',{path,old:last,new:next},'PATCH');
    assert.equal(r.savedRevision,++base);
    last=next;
  },10);
  await time('targets',()=>api('editor/targets',{base,path,tag:'h1',index:0}),10);
  await time('draft',async i=>{
    const r=await api('editor/draft',{base,draft:true,changes:{[path]:source.replace('React preview','Draft '+i)}});
    assert.equal(r.revision,++base);
  });
  await time('diff',()=>api('editor/draft',{},'GET'));
  await time('save',()=>api('editor/draft',{base},'PUT'),1);
  const built=await api('build',{base});
  await time('build',async()=>assert.deepEqual((await api('build',{since:built.id})).changed,[]));
  await time('zip',async()=>assert(await api('build',{},'POST','application/zip')>10000));
  await time('comments',()=>api('editor/comments',{base}));
  await time('review',async()=>assert((await (await fetch(new URL('vendor.js',built.reviewUrl))).arrayBuffer()).byteLength>10000));
  await time('download',async()=>assert((await (await fetch(built.downloadUrl)).arrayBuffer()).byteLength>10000));
  await time('sourceZip',async()=>assert(await api('editor/source.zip',{},'GET','application/zip')>1<<20),10);
  await time('expose',()=>api('editor/files',{paths:[path]},'PUT'),1);
  await time('restore',async()=>{base=(await api('editor/draft',{base,revision:0},'DELETE')).revision},1);
  if(!process.argv.includes('--no-browser')){
    const inspect=async()=>assert.equal((await api('preview',{selector:'h1'})).text,'React preview');
    await time('coldDOM',inspect,1);
    await time('repeatDOM',inspect,5);
    const screenshot=async()=>{
      const data=await api('preview',{selector:'h1',screenshot:true});
      assert.equal(data.text,'React preview');
      assert(data.png.startsWith('iVBOR'));
    };
    await time('coldPNG',screenshot,1);
    await time('repeatPNG',screenshot,3);
    browser=await chromium.launch({channel:'chrome'});
    const page=await browser.newPage();
    let pair;
    await time('invite',async()=>{pair=await api('viewers')},1);
    await time('connect',async()=>{
      await page.goto(pair.url);
      await page.getByText('React preview',{exact:true}).waitFor({timeout:15000});
    },1);
    const viewer=pair.viewer;
    await time('pairedDOM',async()=>assert.equal((await api('preview',{viewer,selector:'h1'})).text,'React preview'));
    await time('pairedAction',async()=>assert.equal((await api('editor/actions',{base,viewer,selector:'h1'})).text,'React preview'));
    await time('disconnect',()=>api('viewers/'+viewer,{},'DELETE'),1);
    await page.getByText('Disconnected').waitFor({timeout:5000});
  }
}finally{
  await browser?.close();
  proc.kill();
  await fixture.remove();
  await rm(store,{recursive:true,force:true});
}
