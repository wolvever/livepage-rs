// Exercise installed MCP clients with a disposable workspace and no provider credentials.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {createServer} from 'node:http';
import {mkdtemp,rm,writeFile} from 'node:fs/promises';
import {resolve,join} from 'node:path';
import {tmpdir} from 'node:os';
import assert from 'node:assert/strict';
import {chromium} from 'playwright-core';
import {exampleCopy} from './example.mjs';
import {rpc} from '../tests/http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const fixture=await exampleCopy('examples/react');
const dir=await mkdtemp(join(tmpdir(),'lp-clients-'));
const service=spawn(bin,['serve',fixture.root,'--entry','App.tsx'],{stdio:['ignore','pipe','inherit']});
const now=()=>performance.now();
const ms=start=>+(now()-start).toFixed(2);
const title='Only in the paired tab';
const tokenNames=['LIVEPAGE_URL','LIVEPAGE_TOKEN'];
let browser;
async function codex(env,steps){
  const start=now();
  await writeFile(join(dir,'config.toml'),[
    '[mcp_servers.livepage]','command = '+JSON.stringify(bin),'args = ["mcp"]',
    'env_vars = '+JSON.stringify(tokenNames),'enabled = true','startup_timeout_sec = 20',
  ].join('\n'));
  const child=spawn('codex',['app-server'],{cwd:dir,env:{...env,CODEX_HOME:dir,OPENAI_BASE_URL:'http://127.0.0.1:1/v1'},stdio:['pipe','pipe','ignore'],timeout:60000});
  try{
    const lines=createInterface({input:child.stdout})[Symbol.asyncIterator]();
    let seq=0;
    async function send(method,params){
      const id=++seq;
      child.stdin.write(JSON.stringify({id,method,params})+'\n');
      for(;;){
        const {value,done}=await lines.next();
        assert(!done,'codex stopped during '+method);
        const message=JSON.parse(value);
        if(message.id!==id)continue;
        if(message.error)throw Error(method+' '+message.error.code+' '+message.error.message.slice(0,150));
        return message.result;
      }
    }
    await send('initialize',{clientInfo:{name:'livepage_test',version:'1.0.0'},capabilities:{experimentalApi:true}});
    child.stdin.write('{"method":"initialized"}\n');
    const {thread}=await send('thread/start',{ephemeral:true,cwd:dir,approvalPolicy:'never',sandbox:'read-only'});
    const {data}=await send('mcpServerStatus/list',{detail:'toolsAndAuthOnly'});
    const server=data.find(s=>s.name==='livepage');
    assert.deepEqual(Object.keys(server?.tools??{}).sort(),['build','lint','preview']);
    const report={client:'codex',setupMs:ms(start)};
    for(const [tool,args,key=tool] of steps){
      const at=now();
      const result=await send('mcpServer/tool/call',{threadId:thread.id,server:'livepage',tool,arguments:args});
      const text=result.content?.[0]?.text;
      assert(text,'expected output for '+tool);
      const output=JSON.parse(text);
      validate(key,output);
      report[key]={ms:ms(at),bytes:Buffer.byteLength(text)};
    }
    console.log(JSON.stringify(report));
  }finally{
    child.stdin.end();
    child.kill();
  }
}

function validate(name,output){
  if(name==='preview'){
    assert.equal(output.text,title);
    assert.match(output.environment.version,/^\d+/);
  }
  if(name==='sandbox'){
    assert.equal(output.text,'React preview');
    assert.equal(output.browserSession,'sandbox');
  }
  if(name==='status'){
    const [id]=output.viewers;
    assert.match(output.diagnostics[id].environment.version,/^\d+/);
  }
  if(name==='build')assert(output.id&&output.downloadUrl);
  if(name==='lint')assert.match(output.failures[0].message,/rule files/);
}

try{
  const session=JSON.parse((await once(service.stdout,'data',{signal:AbortSignal.timeout(30000)}))[0]);
  const {viewer,url}=await rpc(session,'viewers',{});
  browser=await chromium.launch({channel:'chrome'});
  const page=await browser.newPage();
  await page.goto(url);
  await page.locator('h1').evaluate((h,title)=>h.textContent=title,title);
  const env={HOME:dir,PATH:process.env.PATH,TMPDIR:dir,LIVEPAGE_URL:session.url,LIVEPAGE_TOKEN:session.agentToken};
  const steps=[['preview',{selector:'h1',viewer}],['preview',{selector:'h1',sandbox:true},'sandbox'],
    ['preview',{},'status'],['lint',{}],['build',{}]];
  if(!process.argv.includes('--claude'))await codex(env,steps);
  if(!process.argv.includes('--codex'))await claude(env,steps);
  await rpc(session,'DELETE viewers/'+viewer);
  await page.getByText('Disconnected').waitFor({timeout:5000});
}finally{
  await browser?.close();
  service.kill();
  await fixture.remove();
  await rm(dir,{recursive:true,force:true});
}

// A loopback Messages fixture drives real Claude Code tool dispatch. No model inference.
async function claude(env,steps){
  const report={client:'claude'};
  const start=now();
  let issued=0,received=0,sent;
  const server=createServer(async(req,res)=>{
    try{
      let body='';
      for await(const chunk of req)body+=chunk;
      if(!req.url.startsWith('/v1/messages')||req.url.includes('count_tokens')){
        res.writeHead(200,{'Content-Type':'application/json'}).end('{"input_tokens":1}');
        return;
      }
      const data=JSON.parse(body);
      const last=data.messages.at(-1).content;
      if(issued){
        const block=last.find(b=>b.type==='tool_result');
        const text=typeof block.content==='string'?block.content:block.content[0].text;
        const [tool,,key=tool]=steps[issued-1];
        validate(key,JSON.parse(text));
        received++;
        report[key]={ms:ms(sent),bytes:Buffer.byteLength(text)};
      }else report.setupMs=ms(start);
      const step=steps[issued++];
      const item=step?{type:'tool_use',id:'toolu_'+issued,name:'mcp__livepage__'+step[0],input:step[1]}:{type:'text',text:'Complete'};
      if(step)assert(data.tools.some(t=>t.name===item.name),'MCP tool missing');
      const message={id:'msg_'+issued,type:'message',role:'assistant',content:[],model:data.model,stop_reason:null,stop_sequence:null,usage:{input_tokens:1,output_tokens:1}};
      const reason=step?'tool_use':'end_turn';
      sent=now();
      if(!data.stream){
        res.writeHead(200,{'Content-Type':'application/json'}).end(JSON.stringify({...message,content:[item],stop_reason:reason}));
        return;
      }
      res.writeHead(200,{'Content-Type':'text/event-stream'});
      const emit=(type,fields)=>res.write('event: '+type+'\ndata: '+JSON.stringify({type,...fields})+'\n\n');
      emit('message_start',{message});
      emit('content_block_start',{index:0,content_block:step?{...item,input:{}}:{type:'text',text:''}});
      emit('content_block_delta',{index:0,delta:step?{type:'input_json_delta',partial_json:JSON.stringify(item.input)}:{type:'text_delta',text:item.text}});
      emit('content_block_stop',{index:0});
      emit('message_delta',{delta:{stop_reason:reason,stop_sequence:null},usage:{output_tokens:1}});
      emit('message_stop',{});
      res.end();
    }catch(error){
      console.error('Unexpected Claude tool exchange',issued,error.name);
      res.writeHead(400).end();
    }
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  try{
    const config=JSON.stringify({mcpServers:{livepage:{command:bin,args:['mcp'],type:'stdio'}}});
    const cli=spawn('claude',['-p','Check the paired page.','--bare','--strict-mcp-config','--mcp-config',config,
      '--tools','','--allowedTools','mcp__livepage__*','--no-session-persistence','--model','claude-sonnet-4-6'],{
      cwd:dir,timeout:60000,stdio:'ignore',env:{...env,CLAUDE_CONFIG_DIR:dir,CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC:'1',
        DISABLE_AUTOUPDATER:'1',ANTHROPIC_BASE_URL:'http://127.0.0.1:'+server.address().port,ANTHROPIC_API_KEY:'local-test'}});
    const [code]=await once(cli,'exit');
    assert.equal(code,0,'Claude Code failed');
    assert.equal(received,steps.length);
    console.log(JSON.stringify(report));
  }finally{
    server.close();
  }
}
