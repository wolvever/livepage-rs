import {asset} from './http.mjs';
import {exampleCopy} from '../scripts/example.mjs';
import {test,before,after} from 'node:test';
import {chromium} from 'playwright-core';
import {spawn,execFileSync} from 'node:child_process';
import {once} from 'node:events';
import {createServer} from 'node:http';
import {mkdtemp,readFile,rm} from 'node:fs/promises';
import {resolve,join,extname} from 'node:path';
import {tmpdir} from 'node:os';
import assert from 'node:assert/strict';

const bin=resolve(process.env.CARGO_TARGET_DIR ?? 'target','release/livepage');
let browser,tmp;
before(async()=>{
  tmp=await mkdtemp(join(tmpdir(),'livepage-'));
  browser=await chromium.launch({channel:'chrome'});
});
after(async()=>{
  await browser?.close();
  if(tmp)await rm(tmp,{recursive:true,force:true});
});

async function serve(t,dir,entry){
  const fixture=await exampleCopy(dir);
  t.after(fixture.remove);
  const child=spawn(bin,['serve',fixture.root,'--entry',entry],{stdio:['ignore','pipe','inherit']});
  t.after(()=>child.kill());
  const {token,url,error}=JSON.parse((await once(child.stdout,'data'))[0].toString());
  assert.equal(error,null);
  const headers={authorization:'Bearer '+token,'content-type':'application/json'};
  async function agent(path,body){
    const r=await fetch(url+'v2/'+path,{headers,method:'POST',body:JSON.stringify(body??{})});
    return [r.status,await r.json()];
  }
  const page=await browser.newPage();
  t.after(()=>page.close());
  await page.goto(url);
  await page.locator('h1').waitFor();
  return {page,agent,url};
}

test('agent edits, stale revisions, diagnostics and temporary suffixes',async t=>{
  const {page,agent,url}=await serve(t,'examples/react','App.tsx');
  assert.equal((await fetch(url+'v2/source')).status,401);
  const title=page.locator('h1');
  assert.equal(await title.evaluate(el=>getComputedStyle(el).fontSize),'30px');
  await page.getByRole('button').click();
  await page.getByText('Count 1').waitFor();
  const initial=await readFile('examples/react/App.tsx','utf8');
  const change=(base,value)=>agent('editor/draft',{base,changes:{'App.tsx':value}});
  await change(0,initial.replace('React preview','New text'));
  await page.getByText('New text').waitFor();
  assert.equal(await page.locator('button').textContent(),'Count 1');
  const [status,bad]=await change(1,'export default () => <');
  assert.equal(status,200);
  assert.match(bad.error,/App.tsx/);
  assert.equal((await change(0,'stale'))[0],409);
  assert.equal(await title.textContent(),'New text');
  const prefix="import './style.css';export default () => <h1 className=\"text-[37px]\">";
  await change(2,prefix);
  await change(3,{append:'Draft',tail:'</h1>'});
  await page.getByText('Draft',{exact:true}).waitFor();
  assert.equal(await title.evaluate(el=>getComputedStyle(el).fontSize),'37px');
  assert.equal((await agent('build',{base:4}))[0],409);
  await change(4,{append:' ready</h1>'});
  await page.getByText('Draft ready').waitFor();
  const [code,assets]=await agent('build',{base:5});
  assert.equal(code,200);
  const js=await asset(assets,'app.js');
  assert.match(js,/Draft ready/);
  assert.doesNotMatch(js,/new Function|WebSocket/);
  assert.equal((await agent('preview'))[1].displayed,5);
});

for (const [name,entry,label] of [['vue','App.vue','Vue'],['react','App.tsx','React'],['dom','main.ts','DOM']]) {
  test(name+' static build and standalone WebAssembly editing',async t=>{
    const project='examples/'+name;
    const out=join(tmp,name);
    execFileSync(bin,['build',project,'--entry',entry,'--mode','client','--outDir',out]);
    assert.doesNotMatch(await readFile(join(out,'app.js'),'utf8'),/new Function|WebSocket|livepage_bg/);
    const page=await browser.newPage();
    t.after(()=>page.close());
    await page.goto('file://'+out+'/index.html');
    await page.getByText(label+' preview').waitFor();
    const site=out+'-web';
    execFileSync(bin,['build',project,'--entry',entry,'--target','browser','--outDir',site]);
    const server=createServer(async(req,res)=>{
      const file=req.url==='/'?'index.html':req.url.slice(1);
      if(!/^[\w.-]+$/.test(file)){res.writeHead(400).end();return;}
      const mime={'.css':'text/css','.html':'text/html','.js':'text/javascript','.wasm':'application/wasm'};
      try{
        const data=await readFile(join(site,file));
        res.writeHead(200,{'Content-Type':mime[extname(file)]??'application/json'}).end(data);
      }catch{res.writeHead(404).end();}
    });
    server.listen(0,'127.0.0.1');
    await once(server,'listening');
    t.after(()=>server.close());
    const requests=[];
    page.on('request',req=>requests.push(req.url()));
    await page.goto('http://127.0.0.1:'+server.address().port+'/');
    await page.getByText(label+' preview').waitFor();
    assert(!requests.some(u=>u.endsWith('.wasm')));
    const source=await readFile(join(project,entry),'utf8');
    const edit=(base,value)=>page.evaluate(({base,entry,value})=>window.livepage.edit({base,changes:{[entry]:value}}),{base,entry,value});
    const result=await edit(0,source.replace('preview','changed'));
    assert.equal(result.error,null);
    await page.getByText(label+' changed').waitFor();
    assert(requests.some(u=>u.endsWith('.wasm')));
    assert.equal(result.savedRevision,1);
    const streaming=await page.evaluate(({entry})=>window.livepage.edit({base:1,draft:true,changes:{[entry]:{append:' '}}}),{entry});
    assert.equal(streaming.savedRevision,1);
    await page.reload();
    await page.evaluate(()=>window.livepage.ready);
    assert.equal(await page.locator('h1').textContent(),label+' changed');
    await page.context().setOffline(true);
    assert((await edit(1,'?')).error);
    assert.equal(await page.locator('h1').textContent(),label+' changed');
    assert.equal((await edit(2,source)).displayed,3);
    assert.equal(await page.locator('h1').textContent(),label+' preview');
  });
}
