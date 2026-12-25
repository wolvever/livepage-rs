import {test, before, after} from 'node:test';
import {execFileSync, spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {resolve} from 'node:path';
import assert from 'node:assert/strict';

const bin = resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'release/livepage');
let child, env, url, token;

before(async () => {
  child = spawn(bin, ['serve','examples/react','App.tsx'], {stdio:['ignore','pipe','inherit']});
  ({url, token} = JSON.parse((await once(child.stdout,'data'))[0]));
  env = {...process.env, LIVEPAGE_URL:url, LIVEPAGE_TOKEN:token};
});
after(() => child.kill());

function cli(name, input = {}) {
  return JSON.parse(execFileSync(bin, ['agent', name, JSON.stringify(input)], {env, stdio:'pipe'}));
}

test('inspection is scoped to one workspace and matches CLI and stdio MCP', async t => {
  assert.equal((await fetch(url+'inspect',{method:'POST',body:'{}'})).status,401);
  const info = cli('inspect');
  assert.equal(info.entry, 'App.tsx');
  assert(info.files.includes('style.css'));
  const file = cli('inspect',{path:info.entry});
  assert.match(file.source, /React preview/);
  assert.throws(() => cli('inspect',{path:'../Cargo.toml'}));
  const mcp = spawn(bin,['mcp'],{env});
  t.after(() => mcp.kill());
  const lines = createInterface({input:mcp.stdout})[Symbol.asyncIterator]();
  async function rpc(id, method, params = {}) {
    mcp.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n');
    if (id === undefined) return;
    const response = JSON.parse((await lines.next()).value);
    assert.equal(response.id,id);
    return response.result;
  }
  assert((await rpc(1,'initialize',{protocolVersion:'2025-11-25'})).capabilities.tools);
  await rpc(undefined,'notifications/initialized');
  assert((await rpc(2,'tools/list')).tools.some(tool => tool.name === 'inspect'));
  const result = await rpc(3,'tools/call',{name:'inspect',arguments:{path:info.entry}});
  assert.deepEqual(JSON.parse(result.content[0].text),file);
  assert((await rpc(4,'tools/call',{name:'inspect',arguments:{path:'missing.ts'}})).isError);
});

test('targeted edits reject ambiguity, stale revisions and partial batches', () => {
  const replace = (base, find, replace) => cli('edit',{base,changes:{'App.tsx':{find,replace}}});
  assert.throws(() => replace(0,'count','x'));
  assert.throws(() => cli('edit',{base:0, changes:{'App.tsx':{find:'React preview',replace:'wrong'}, 'style.css':{find:'missing',replace:'bad'}}}));
  assert.equal(cli('state').revision,0);
  assert.equal(replace(0,'React preview','Updated').revision,1);
  assert.throws(() => replace(0,'Updated','stale'));
  assert.match(cli('inspect',{path:'App.tsx'}).source,/Updated/);
});
