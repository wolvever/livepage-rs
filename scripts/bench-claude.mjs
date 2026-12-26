import {exampleCopy} from '../scripts/example.mjs';
// --check only tests Claude Code's stdio connection. --run sends example code to the configured model.
import assert from 'node:assert/strict';
import {spawn, execFile} from 'node:child_process';
import {once} from 'node:events';
import {mkdtemp, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {resolve, join} from 'node:path';
import {promisify} from 'node:util';
import {chromium} from 'playwright-core';

const run = promisify(execFile);
const mode = process.argv[2];
assert(['--check','--run'].includes(mode), 'choose --check or --run');
const live = mode === '--run';
const bin = resolve(process.env.CARGO_TARGET_DIR ?? 'target','release/livepage');
const {ANTHROPIC_BASE_URL, ANTHROPIC_MODEL, ANTHROPIC_AUTH_TOKEN, ANTHROPIC_API_KEY} = process.env;
if (live) assert(ANTHROPIC_BASE_URL && ANTHROPIC_MODEL && (ANTHROPIC_AUTH_TOKEN || ANTHROPIC_API_KEY),
  'Set the provider URL, model and credential in the environment');
const tasks = [
  ['inspect','react','App.tsx','List files. Read the entry and report its path and the current h1. Do not edit.'],
  ['edit','react','App.tsx','Change only the heading to "Green meadow" with a targeted edit.'],
  ['preview','vue','App.vue','Change only the heading to "Ocean view". Wait for the browser receipt and report the rendered heading.'],
  ['download','dom','main.ts','Build the current revision. Return the preview and ZIP download URLs.'],
  ['incremental','react','App.tsx','Build, then change only the heading to "Final version". Build again with the previous filename-to-hash map as known. List the changed files.'],
];
const config = {command:bin,args:['mcp'],type:'stdio',env:{ANTHROPIC_API_KEY:'',ANTHROPIC_AUTH_TOKEN:''}};

async function benchmark([name,example,entry,task], browser) {
  const dir = await mkdtemp(join(tmpdir(),'livepage-claude-'));
  const local = {HOME:dir, CLAUDE_CONFIG_DIR:join(dir,'.claude'), PATH:process.env.PATH, TMPDIR:dir,
    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC:'1', DISABLE_AUTOUPDATER:'1'};
  const fixture=await exampleCopy('examples/'+example);
  const server = spawn(bin,['serve',fixture.root,entry],{env:local,stdio:['ignore','pipe','inherit']});
  let page;
  try {
    const [data] = await once(server.stdout,'data',{signal:AbortSignal.timeout(60000)});
    const {token,url,previewUrl,error} = JSON.parse(data);
    assert.equal(error,null);
    const env = {...local,LIVEPAGE_TOKEN:token,LIVEPAGE_URL:url};
    const options = {cwd:dir, env,timeout:120000,maxBuffer:8<<20};
    if (!live) {
      env.ANTHROPIC_BASE_URL = 'http://127.0.0.1:1';
      await run('claude',['mcp','add-json','--scope','local','livepage',JSON.stringify(config)],options);
      const start = performance.now();
      const {stdout} = await run('claude',['mcp','list'],options);
      assert(/livepage:.*Connected/i.test(stdout),'Claude Code did not connect');
      return {name,connected:true,healthCheckMs:Math.round(performance.now()-start)};
    }
    Object.assign(env,{ANTHROPIC_BASE_URL,ANTHROPIC_MODEL,ANTHROPIC_AUTH_TOKEN,ANTHROPIC_API_KEY,
      NO_PROXY:process.env.NO_PROXY,no_proxy:process.env.no_proxy});
    const file = join(dir,'mcp.json');
    await writeFile(file,JSON.stringify({mcpServers:{livepage:config}}),{mode:0o600});
    const api = async (path,body) => {
      const res = await fetch(url+path,{method:body?'POST':'GET',body:body && JSON.stringify(body),
        headers:{authorization:'Bearer '+token,'content-type':'application/json'}});
      assert(res.ok);
      return res.json();
    };
    page = await browser.newPage();
    await page.route('**/*',r=>new URL(r.request().url()).origin===new URL(url).origin?r.continue():r.abort());
    await page.goto(previewUrl);
    await page.locator('h1').waitFor();
    const before = await api('release',{base:0});
    const start = performance.now();
    const {stdout} = await run('claude',['-p','Use only the livepage MCP tools. '+task,'--bare',
      '--strict-mcp-config','--mcp-config',file,'--tools','','--allowedTools','mcp__livepage__*',
      '--no-session-persistence','--model',ANTHROPIC_MODEL,'--verbose','--output-format','stream-json'],options);
    const elapsedMs = Math.round(performance.now()-start);
    const events = stdout.trim().split('\n').map(line=>JSON.parse(line));
    const result = events.find(e=>e.type==='result');
    assert(result && !result.is_error,'Claude Code did not complete the task');
    const calls = events.flatMap(e=>e.type==='assistant'?e.message.content:[]).filter(c=>c.type==='tool_use');
    const tools = calls.map(c=>c.name.replace(/^mcp__livepage__/, ''));
    const state = await api('preview',{waitMs:3000});
    assert(state.ready);
    if (name==='inspect') {
      assert(tools.includes('inspect') && result.result.includes(entry) && result.result.includes('React preview'));
      assert.equal(state.revision,0);
    } else if (name==='download') {
      assert(tools.includes('build') && result.result.includes(before.downloadUrl) && result.result.includes(previewUrl));
      const zip = await fetch(before.downloadUrl);
      assert(zip.ok && (await zip.arrayBuffer()).byteLength > 0);
    } else {
      assert(tools.includes('edit'));
      assert.equal(state.heading,{edit:'Green meadow',preview:'Ocean view',incremental:'Final version'}[name]);
      if (name==='preview') assert(tools.includes('preview'));
      if (name==='incremental') {
        assert(tools.filter(t=>t==='build').length>=2);
        const known = Object.fromEntries(Object.entries(before.files).map(([f,v])=>[f,v.hash]));
        assert.deepEqual(calls.findLast(c=>c.name.endsWith('__build')).input.known,known);
        assert.deepEqual(Object.keys(await api('build',{base:state.revision,known})),['app.js']);
      }
    }
    return {name,elapsedMs,modelApiMs:result.duration_api_ms,turns:result.num_turns,
      inputTokens:result.usage?.input_tokens,outputTokens:result.usage?.output_tokens,tools,verified:true};
  } finally {
    await page?.close();
    server.kill();
    await fixture.remove();
    await rm(dir,{recursive:true,force:true});
  }
}

const browser = live ? await chromium.launch({channel:'chrome'}) : undefined;
try {
  for (const task of tasks) {
    try {
      console.log(JSON.stringify(await benchmark(task,browser)));
    } catch (err) {
      // Do not print child output, workspace tokens or provider headers.
      console.error(JSON.stringify({failed:task[0],code:err.code ?? err.name}));
      process.exitCode=1;
      if (!live || err.code !== 'ERR_ASSERTION') break;
    }
  }
} finally {
  await browser?.close();
}
