import {test} from 'node:test';
import assert from 'node:assert/strict';
import {spawn,spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp,writeFile,rm} from 'node:fs/promises';
import {resolve,join} from 'node:path';
import {tmpdir} from 'node:os';
import {createHash} from 'node:crypto';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const run=(args,options={})=>spawnSync(bin,args,{encoding:'utf8',timeout:8000,...options});
test('seven commands, three MCP tools by default and no hidden tools',()=>{
  for(const name of ['agent','state','edit','inspect','files','diff','daemon','page','screenshot','pair','unpair','save','restore','verify','locate','comments','source','check','browser','pool','warm']){
    assert.match(run([name]).stderr,/unknown command/,name);
  }
  for(const source of [false,true]){
    const env={...process.env,LIVEPAGE_URL:'http://127.0.0.1:1/',LIVEPAGE_TOKEN:'test'};
    const requests=[{method:'tools/list'},...['state','stop','verify','save',...(source?[]:['read','edit'])].map(name=>({method:'tools/call',params:{name}}))];
    const input=requests.map((r,id)=>JSON.stringify({id,jsonrpc:'2.0',...r})).join('\n')+'\n';
    const result=run(source?['mcp','--source']:['mcp'],{env,input});
    assert.equal(result.status,0,result.stderr);
    const [list,...errors]=result.stdout.trim().split('\n').map(line=>JSON.parse(line).result);
    assert.deepEqual(list.tools.map(t=>t.name),source?['preview','lint','build','read','edit']:['preview','lint','build']);
    for(const e of errors)assert.match(e.content[0].text,/unknown/);
  }
});

test('v2 rejects old routes, enforces scopes and waits for the written bytes',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-v2-'));
  const path='index.html';
  await writeFile(join(root,path),'<p>Old</p>');
  const proc=spawn(bin,['serve',root],{stdio:['ignore','pipe','inherit']});
  t.after(async()=>{proc.kill();await rm(root,{recursive:true,force:true})});
  const {url,token,agentToken,sourceToken}=JSON.parse((await once(proc.stdout,'data'))[0]);
  assert.equal(new Set([token,agentToken,sourceToken]).size,3);
  function request(path,data,auth=agentToken,method='POST'){
    return fetch(url+path,{method,headers:{authorization:'Bearer '+auth,'content-type':'application/json'},body:JSON.stringify(data)});
  }
  for(const old of ['v1/preview','page','edit','v1/edit','v1/build','build','release','bundle','inspect','stop']){
    assert([404,405].includes((await request(old,{},token)).status),old);
  }
  for(const old of ['state','v1/state','source.zip'])assert.equal((await request(old,undefined,token,'GET')).status,404);
  assert.equal((await request('v2/source',undefined,agentToken,'GET')).status,403);
  assert.equal((await request('v2/viewers',{},sourceToken)).status,403);
  assert.equal((await request('v2/editor/draft',{},agentToken)).status,403);
  assert.equal((await request('v2/preview',{action:'click'})).status,400);
  assert.equal((await request('v2/preview',{viewer:'a',screenshot:true})).status,400);
  const file=await (await request('v2/source?path=index.html',undefined,sourceToken,'GET')).json();
  assert.equal(file.source,'<p>Old</p>');
  const text='<p>New</p>';
  const after={path,sha256:createHash('sha256').update(text).digest('hex')};
  const pending=request('v2/preview',{after,waitMs:5000});
  await new Promise(done=>setTimeout(done,50));
  await writeFile(join(root,path),text);
  const next=await (await pending).json();
  assert.equal(next.revision,1);
  assert.equal(next.clients,0);
  assert.equal((await request('v2/preview',{after:{path,sha256:file.sha256},waitMs:10})).status,409);
  const stale=await request('v2/build',{base:0});
  assert.equal(stale.status,409);
  assert.equal((await stale.json()).code,'stale_revision');
  const saved=await request('v2/source',{path,old:'New',new:'Saved',if_sha256:after.sha256},sourceToken,'PATCH');
  assert.equal((await saved.json()).savedRevision,2);
  assert.equal((await request('v2/source',{base:2,changes:{[path]:''}},sourceToken,'PATCH')).status,400);
  const draft=await request('v2/editor/draft',{base:2,changes:{[path]:'<p>Draft</p>'},draft:true},token);
  assert.equal((await draft.json()).savedRevision,2);
  assert.equal((await request('v2/source',{path,old:'Draft',new:'Lost'},sourceToken,'PATCH')).status,409);
  assert.equal((await (await request('v2/preview',{})).json()).savedRevision,2);
});

test('preview can wait for the first file before opening a browser',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-first-'));
  const proc=spawn(bin,['serve',root],{stdio:['ignore','pipe','inherit']});
  t.after(async()=>{proc.kill();await rm(root,{recursive:true,force:true})});
  const {url,agentToken}=JSON.parse((await once(proc.stdout,'data'))[0]);
  const pending=fetch(url+'v2/preview',{method:'POST',body:JSON.stringify({selector:'h1',expect:'First'}),
    headers:{authorization:'Bearer '+agentToken,'content-type':'application/json'}});
  await new Promise(done=>setTimeout(done,80));
  await writeFile(join(root,'index.html'),'<h1>First</h1>');
  const first=await (await pending).json();
  assert.equal(first.text,'First',JSON.stringify(first));
  assert.equal(first.revision,1);
});

test('MCP preview can finish while lint is running and omits redundant tab metadata',async t=>{
  const {createServer}=await import('node:http');
  const {createInterface}=await import('node:readline');
  let release;
  const server=createServer((req,res)=>{
    res.setHeader('content-type','application/json');
    if(req.url==='/v2/lint'){
      release=()=>res.end('{"ok":true,"issues":[],"revision":2}');
      server.emit('lintStarted');
      return;
    }
    res.end(JSON.stringify({text:'Current',heading:'Current',matches:1,revision:2,displayed:2,savedRevision:2,
      viewer:'tab',viewers:['tab'],url:'http://example.test',ok:true,issues:[]}));
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const child=spawn(bin,['mcp'],{env:{LIVEPAGE_TOKEN:'test',LIVEPAGE_URL:'http://127.0.0.1:'+server.address().port}});
  t.after(()=>{release?.();child.kill();server.closeAllConnections();server.close()});
  const lines=createInterface({input:child.stdout})[Symbol.asyncIterator]();
  const send=(id,name,args)=>child.stdin.write(JSON.stringify({id,method:'tools/call',params:{name,arguments:args}})+'\n');
  const running=once(server,'lintStarted',{signal:AbortSignal.timeout(5000)});
  send(1,'lint',{});
  await running;
  send(2,'preview',{selector:'h1',viewer:'tab'});
  const deadline=setTimeout(release,2000);
  const preview=JSON.parse((await lines.next()).value);
  clearTimeout(deadline);
  assert.equal(preview.id,2);
  const result=JSON.parse(preview.result.content[0].text);
  assert.equal(result.text,'Current');
  assert.equal(result.viewer,'tab');
  for(const key of ['heading','url','viewers'])assert(!(key in result));
  release();
  assert.equal(JSON.parse((await lines.next()).value).id,1);
});
