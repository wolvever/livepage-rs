import {request,asset,rpc} from './http.mjs';
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {once} from 'node:events';
import {copyFile, cp, mkdir, mkdtemp, readFile, readdir, rm, stat, symlink, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';

const bin = resolve(process.env.CARGO_TARGET_DIR ?? 'target', 'release/livepage');
const noNode = {...process.env, PATH: ''};

async function project(t) {
  const dir = await mkdtemp(join(tmpdir(), 'livepage-cache-'));
  t.after(() => rm(dir, {recursive: true, force: true}));
  const root = join(dir, 'starter');
  await mkdir(join(root, 'src'), {recursive: true});
  await symlink(resolve('node_modules'), join(root, 'node_modules'), 'dir');
  for (const name of ['package.json', 'package-lock.json']) await copyFile(name, join(root, name));
  return {dir, root};
}

function warm(root, entry, env = process.env) {
  try {
    const {path,hit,...stats}=JSON.parse(execFileSync(bin, ['cache',root,'--entry',entry,'--json'], {env, encoding: 'utf8', stdio: 'pipe'}));
    assert.equal(path,join(root,'.livepage/cache'));
    assert.equal(typeof hit,'boolean');
    return stats;
  } catch (err) {
    if (err.stdout) throw Error(JSON.parse(err.stdout).error);
    throw err;
  }
}

test('unchanged glob and Wasm outputs keep the same native cache file',async t=>{
  const {root}=await project(t);
  const entry='src/main.ts', dir=join(root,'.livepage/cache');
  await writeFile(join(root,entry),`import init from './codec.wasm?init';
    export const files=import.meta.glob('./*.ts'); export {init};`);
  const wasm=join(root,'src/codec.wasm');
  const module=Buffer.from([0,97,115,109,1,0,0,0]);
  await writeFile(wasm,module);
  await writeFile(join(root,'src/item1.ts'),'export default 1');
  warm(root,entry,noNode);
  const file=join(dir,(await readdir(dir)).find(name=>/^[a-f0-9]{64}$/.test(name)));
  const initial=await stat(file);
  warm(root,entry,noNode);
  assert.equal((await stat(file)).ino,initial.ino);
  await writeFile(join(root,'src/item2.ts'),'export default 2');
  warm(root,entry,noNode);
  assert.match((await readFile(file)).subarray(32).toString(),/item2\.ts/);
  const updated=Buffer.concat([module,Buffer.from([0,2,1,97])]);
  await writeFile(wasm,updated);
  warm(root,entry,noNode);
  assert.ok((await readFile(file)).includes(updated.toString('base64')));
});

test('a copied Vue template can start without Node and compile only one edited module', async (t) => {
  const {dir, root} = await project(t);
  const entry = 'src/App.vue';
  const save = (name, text) => writeFile(join(root, name), text);
  await save(entry, '<script setup>import Item from "./Item.vue"</script><template><Item/></template>');
  await save('src/Item.vue', '<template><h1>First</h1></template><style scoped>h1{color:red}</style>');
  assert.deepEqual(warm(root, entry), {compiled: 2, reused: 0, vendor: 'built', tailwind: 'none'});
  const copy = join(dir, 'fork');
  await cp(root, copy, {recursive: true});
  assert.deepEqual(warm(copy, entry, noNode), {compiled: 0, reused: 2, vendor: 'hit', tailwind: 'none'});
  const before = join(dir, 'before');
  const after = join(dir, 'after');
  execFileSync(bin, ['build',root,'--entry',entry,'--mode','client','--outDir',before]);
  execFileSync(bin, ['build',copy,'--entry',entry,'--mode','client','--outDir',after], {env: noNode});
  for (const file of await readdir(before)) {
    assert.deepEqual(await readFile(join(before, file)), await readFile(join(after, file)));
  }
  await writeFile(join(copy, 'src/Item.vue'), '<template><h1>Other</h1></template>');
  assert.deepEqual(warm(copy, entry), {compiled: 1, reused: 1, vendor: 'hit', tailwind: 'none'});
  const out = join(dir, 'changed');
  execFileSync(bin, ['build',copy,'--entry',entry,'--mode','client','--outDir',out], {env: noNode});
  assert.match(await readFile(join(out, 'app.js'), 'utf8'), /Other/);
  assert.equal(await readFile(join(out, 'style.css'), 'utf8'), '');
});

test('React modules, packages and Tailwind have independent invalidation', async (t) => {
  const {root} = await project(t);
  const entry = 'src/App.tsx';
  await cp('examples/react', join(root, 'src'), {recursive: true});
  assert.deepEqual(warm(root, entry), {compiled: 2, reused: 0, vendor: 'built', tailwind: 'built'});
  assert.deepEqual(warm(root, entry, noNode), {compiled: 0, reused: 2, vendor: 'hit', tailwind: 'hit'});
  const source = await readFile(join(root, entry), 'utf8');
  await writeFile(join(root, entry), source.replace('React preview', 'Updated heading'));
  assert.deepEqual(warm(root, entry, noNode), {compiled: 1, reused: 1, vendor: 'hit', tailwind: 'hit'});
  await writeFile(join(root, entry), source.replace('text-3xl', 'text-4xl'));
  assert.deepEqual(warm(root, entry), {compiled: 1, reused: 1, vendor: 'hit', tailwind: 'built'});
  await writeFile(join(root, 'tailwind.config.cjs'), 'module.exports={theme:{extend:{}}}');
  assert.equal(warm(root, entry).tailwind, 'built');
  await writeFile(join(root, 'package-lock.json'), '{}');
  const result = warm(root, entry);
  assert.equal(result.compiled, 0);
  assert.equal(result.vendor, 'built');
  assert.equal(result.tailwind, 'built');
});

test('a large starter retains only reachable transforms and resolves new or deleted imports', async (t) => {
  const {root, dir} = await project(t);
  const entry = 'src/main.ts';
  const files = Array.from({length: 1000}, (_, i) => 'page' + i);
  await writeFile(
    join(root, entry),
    files.map((n) => 'import "./' + n + '";').join('\n') + '\nexport default () => {}',
  );
  for (let i = 0; i < files.length; i += 50) {
    await Promise.all(
      files.slice(i, i + 50).map((n) => writeFile(join(root, 'src', n + '.ts'), 'export const x=1;')),
    );
  }
  await writeFile(join(root, 'src/unused.tsx'), 'unfinished <');
  assert.equal(warm(root, entry, noNode).compiled, 1001);
  assert.equal(warm(root, entry, noNode).reused, 1001);
  await writeFile(join(root, 'src/page0.tsx'), 'export const lower=true;');
  assert.equal(warm(root, entry, noNode).reused, 1001);
  await writeFile(join(root, 'src/page0.js'), 'export const moved=true;');
  assert.equal(warm(root, entry, noNode).compiled, 1);
  await rm(join(root, 'src/page1.ts'));
  assert.throws(() => warm(root, entry, noNode), /cannot resolve/);
  await writeFile(join(root, 'src/page1.ts'), 'export const x=1;');
  assert.equal(warm(root, entry, noNode).reused, 1001);
  const output = join(dir, 'built');
  execFileSync(bin, ['build',root,'--entry',entry,'--mode','client','--outDir',output], {env: noNode});
  assert.match(await readFile(join(output, 'app.js'), 'utf8'), /page0\.js/);
});

test('corruption is a miss and cache write failures do not block a normal build', async (t) => {
  const {root, dir} = await project(t);
  const entry = 'src/main.ts';
  await writeFile(join(root, entry), 'export default () => "starter";');
  const cache = join(root, '.livepage/cache');
  warm(root, entry);
  const file = (await readdir(cache)).find((s) => !s.startsWith('.'));
  const path = join(cache, file);
  const bytes = await readFile(path);
  const at = bytes.indexOf('starter');
  assert(at > 0);
  bytes[at] = 88;
  await writeFile(path, bytes);
  assert.equal(warm(root, entry).compiled, 1);
  assert.equal(warm(root, entry).reused, 1);
  await rm(cache, {recursive: true});
  await writeFile(cache, 'occupied');
  execFileSync(bin, ['build',root,'--entry',entry,'--mode','client','--outDir',join(dir, 'result')], {stdio: 'pipe'});
  assert.equal(await readFile(cache, 'utf8'), 'occupied');
  assert.match(await readFile(join(dir, 'result/app.js'), 'utf8'), /starter/);
});

test('a cached preview keeps agent drafts and public environment values out of the template', async (t) => {
  const {root, dir} = await project(t);
  const entry = 'src/App.tsx';
  await writeFile(
    join(root, entry),
    'export default function App(){return <h1>{import.meta.env.VITE_TITLE}</h1>}',
  );
  warm(root, entry, {...process.env, VITE_TITLE: 'first-app'});
  const server = spawn(bin, ['serve',root,'--entry',entry], {env: noNode, stdio: ['ignore', 'pipe', 'inherit']});
  t.after(() => server.kill());
  const {url, token, error} = JSON.parse((await once(server.stdout, 'data'))[0].toString());
  assert.equal(error, null);
  const reply = await fetch(url + 'v2/editor/draft', {
    method: 'POST',
    headers: {authorization: 'Bearer ' + token, 'content-type': 'application/json'},
    body: JSON.stringify({
      base: 0,
      draft: true,
      changes: {[entry]: 'export default function App(){return <h1>draft-only</h1>}'},
    }),
  });
  assert.equal(reply.status, 200);
  assert.equal((await reply.json()).error, null);
  const out = join(dir, 'browser');
  execFileSync(bin, ['build',root,'--entry',entry,'--target','browser','--outDir',out], {env: {...noNode, VITE_TITLE: 'second-app'}});
  const js = await readFile(join(out, 'app.js'), 'utf8');
  assert.match(js, /second-app/);
  assert.doesNotMatch(js, /first-app|draft-only/);
  assert.equal(warm(root, entry, noNode).reused, 1);
});

async function pool(t, root, entry, env = process.env) {
  const child = spawn(bin, ['serve',root,'--pool','--entry',entry], {env, stdio: ['ignore', 'pipe', 'inherit']});
  t.after(() => child.kill());
  const [line] = await Promise.race([
    once(child.stdout, 'data'),
    once(child, 'exit').then(([code]) => assert.fail('pool exited with code ' + code)),
  ]);
  return JSON.parse(line.toString());
}

test('one read-only Vue cache serves independent workspaces without Node', async (t) => {
  const {root} = await project(t);
  const entry = 'src/App.vue';
  await writeFile(join(root, entry), '<script setup>import {x} from "./x"</script><template>{{x}}</template>');
  await writeFile(join(root, 'src/x.ts'), 'export const x="starter";');
  warm(root, entry);
  const cache = join(root, '.livepage/cache');
  const file = join(cache, (await readdir(cache)).find(name => !name.startsWith('.')));
  const before = await readFile(file);
  // Force a partial miss. A writable cache would normally replace the snapshot.
  await writeFile(join(root, 'src/x.ts'), 'export const x="updated";');
  const admin = await pool(t, root, entry, noNode);
  const create = async () => (await request(admin, 'workspaces', {})).json();
  assert.equal((await fetch(admin.url + 'v2/workspaces', {method:'POST'})).status, 401);
  const a = await create(), b = await create();
  assert.notEqual(a.url, b.url);
  assert.equal((await request({...a, token:b.token}, 'preview')).status, 401);
  assert.equal((await request(a, 'editor/draft', {base:0, changes:{'src/x.ts':'export const x="only-a";'}})).status, 200);
  const build = async (w, base) => await asset(await rpc(w,'build',{base}),'app.js');
  assert.match(await build(a, 1), /only-a/);
  assert.match(await build(b, 0), /updated/);
  assert.equal((await request(a, 'editor/draft', {base:1, changes:{'src/x.ts':null}})).status, 200);
  assert.match((await (await request(a, 'preview')).json()).error, /cannot resolve/);
  assert.match(await build(await create(), 0), /updated/);
  const path = 'workspaces/' + a.id;
  assert.equal((await request({...admin, token:a.token}, 'DELETE '+path)).status, 401);
  assert.equal((await request(admin, 'DELETE '+path)).status, 204);
  assert.equal((await request(admin, 'DELETE '+path)).status, 404);
  assert.match(await build(b, 0), /updated/);
  assert.deepEqual(await readFile(file), before);
});

test('pooled React edits keep Tailwind candidates private and leave no cache on a miss', async (t) => {
  const {root} = await project(t);
  const entry = 'src/App.tsx';
  await writeFile(join(root, 'src/index.css'), '@tailwind utilities;');
  const code = size => 'import "./index.css";export default () => <h1 className="text-[' + size + 'px]">Title</h1>';
  await writeFile(join(root, entry), code(30));
  const admin = await pool(t, root, entry);
  for (const size of [37, 41]) {
    const workspace = await (await request(admin, 'workspaces', {})).json();
    const edit = await (await request(workspace, 'editor/draft', {base:0,changes:{[entry]:code(size)}})).json();
    assert.equal(edit.error, null);
    const css = await asset(await rpc(workspace,'build',{base:1}),'style.css');
    assert.match(css, new RegExp(size + 'px'));
    if (size === 41) assert.doesNotMatch(css, /37px/);
  }
  await assert.rejects(readdir(join(root,'.livepage/cache')),{code:'ENOENT'});
});

test('an explicit warm freezes custom Tailwind CSS for the pool and checks config changes', async (t) => {
  const {root} = await project(t);
  const entry = 'src/App.tsx';
  await writeFile(join(root, entry), 'import "./index.css";export default () => <p className="p-demo">Test</p>');
  await writeFile(join(root, 'src/index.css'), '@tailwind utilities;');
  const config = size => writeFile(join(root, 'tailwind.config.cjs'),
    'module.exports={theme:{extend:{spacing:{demo:"' + size + 'px"}}}}');
  await config(39);
  assert.equal(warm(root, entry).tailwind, 'built');
  assert.equal(warm(root, entry, noNode).tailwind, 'hit');
  const css = async env => {
    const admin = await pool(t, root, entry, env);
    const workspace = await (await request(admin, 'workspaces', {})).json();
    return await asset(await rpc(workspace,'build',{base:0}),'style.css');
  };
  assert.match(await css(noNode), /39px/);
  await config(43);
  assert.match(await css(process.env), /43px/);
});

test('prepared styles handle fresh sizes and static utilities after Node exits', async t => {
  const {root}=await project(t);
  const entry='src/App.tsx';
  const code=cls=>'import "./index.css";export default () => <h1 className="'+cls+'">Title</h1>';
  await writeFile(join(root,entry),code('text-2xl md:text-3xl'));
  await writeFile(join(root,'src/index.css'),'@tailwind utilities;');
  await writeFile(join(root,'tailwind.config.cjs'),'module.exports={theme:{extend:{spacing:{8:"47px"}}}}');
  warm(root,entry);
  const admin=await pool(t,root,entry,noNode);
  const w=await (await request(admin,'workspaces',{})).json();
  for(const [base,cls] of ['text-[43px] p-8','text-[29px] gap-6','text-xl'].entries()){
    const res=await (await request(w,'editor/draft',{base,changes:{[entry]:code(cls)}})).json();
    assert.equal(res.error,null);
    const css=await asset(await rpc(w,'build',{base:base+1}),'style.css');
    if(base===0)assert.match(css,/font-size: 43px/);
    if(base===0)assert.match(css,/padding: 47px/);
    if(base===1)assert.match(css,/gap: 1.5rem/);
    if(base>0)assert.doesNotMatch(css,/43px/);
    if(base===2)assert.match(css,/font-size: 1.25rem/);
  }
});

test('numeric attributes and logic reuse prepared Tailwind without a compiler', async t=>{
  const {root}=await project(t);
  const entry='src/App.tsx';
  const code=n=>'import "./index.css";export default ()=><main data-count="'+n+'"><h1 className="pl-4">{2+'+n+'}</h1></main>';
  await writeFile(join(root,entry),code(0));
  await writeFile(join(root,'src/index.css'),'@tailwind utilities;');
  warm(root,entry);
  const w=await rpc(await pool(t,root,entry,noNode),'workspaces',{});
  const result=await rpc(w,'editor/draft',{base:0,changes:{[entry]:code(42)}});
  assert.equal(result.error,null);
  assert.equal(result.savedRevision,1);
  const css=await asset(await rpc(w,'build',{base:1}),'style.css');
  assert.match(css,/padding-left: 1rem/);
});

test('importing a new local component does not start Tailwind',async t=>{
  const {root}=await project(t);
  const entry='src/App.tsx';
  const code='import "./index.css";export default () => <h1>Title</h1>';
  await writeFile(join(root,entry),code);
  await writeFile(join(root,'src/index.css'),'@tailwind utilities;');
  warm(root,entry);
  const admin=await pool(t,root,entry,noNode);
  const w=await (await request(admin,'workspaces',{})).json();
  const result=await (await request(w,'editor/draft',{base:0,changes:{
    [entry]:'import Title from "./Title";'+code.replace('>Title<','><Title/><'),
    'src/Title.tsx':'export default () => <span>New title</span>'
  }})).json();
  assert.equal(result.error,null);
  assert.equal(result.savedRevision,1);
});

test('disk builds read only reachable sources and refresh import resolution',async t=>{
  const {dir,root}=await project(t);
  const entry='src/main.ts', output=join(dir,'out');
  const write=(name,text)=>writeFile(join(root,'src',name),text);
  await write('main.ts','import {value} from "./part"; export default (el:Element)=>el.textContent=value');
  await write('part.ts','export const value="old-ts"');
  await write('unrelated.ts',' '.repeat(4*1024*1024+1));
  assert.equal(warm(root,entry,noNode).compiled,2);
  await write('part.js','export const value="new-js"');
  const stats=warm(root,entry,noNode);
  assert.equal(stats.compiled,1);
  assert.equal(stats.reused,1);
  execFileSync(bin,['build',root,'--entry',entry,'--mode','client','--outDir',output],{env:noNode});
  assert.match(await readFile(join(output,'app.js'),'utf8'),/new-js/);
  await rm(join(root,'src/part.ts'));
  await rm(join(root,'src/part.js'));
  await writeFile(join(dir,'else.ts'),'export const value="external"');
  await symlink(join(dir,'else.ts'),join(root,'src/part.ts'));
  assert.throws(()=>warm(root,entry,noNode),/symlink|cannot resolve/);
});

test('HTML caches use the selected directory and recheck the source',async t=>{
  const {dir,root}=await project(t);
  const out=join(dir,'shared');
  const cache=()=>JSON.parse(execFileSync(bin,['cache',root,'--outDir',out,'--json']));
  const file=join(root,'index.html');
  await writeFile(file,'<h1>Before</h1>');
  assert.equal(cache().path,out);
  assert((await readdir(out)).includes('.sources'));
  assert.equal(cache().hit,true);
  await writeFile(file,'<h1>Altered</h1>');
  assert.equal(cache().hit,false);
  assert(!(await readdir(root)).includes('.livepage'));
});

test('native transform cache invalidates changes to Vite defines and style processors',async t=>{
  const {root}=await project(t);
  const entry='src/main.ts';
  const put=(path,text)=>writeFile(join(root,path),text);
  await put(entry,"import './theme.css'; export default (root:HTMLElement)=>root.textContent=LABEL;");
  await put('src/theme.css','h1{color:red}');
  const config=label=>put('vite.config.mjs',`export default {define:{LABEL:JSON.stringify('${label}')}}`);
  const style=color=>put('postcss.config.mjs',`export default {plugins:[{postcssPlugin:'ink',
    Declaration(d){if(d.value==='red')d.value='${color}'}}]}`);
  await config('start');
  await style('blue');
  assert.equal(warm(root,entry).compiled,2);
  assert.equal(warm(root,entry,noNode).reused,2);
  await config('done');
  assert.equal(warm(root,entry).compiled,2);
  await style('green');
  assert.equal(warm(root,entry).compiled,2);
  const lock=join(root,'package-lock.json');
  await writeFile(lock,(await readFile(lock,'utf8'))+'\n');
  assert.equal(warm(root,entry).compiled,1);
  assert.equal(warm(root,entry,noNode).reused,2);
});

test('moving a subtree in and out of a sparse checkout keeps inherited siblings', async t=>{
  const {renameSync,writeFileSync}=await import('node:fs');
  const {setTimeout:wait}=await import('node:timers/promises');
  const {dir,root}=await project(t);
  const entry='src/main.ts',original='src/lib/base.ts',added='src/lib/nested/value.ts';
  const before="import {base} from './lib/base';export default ()=>base";
  const after="import {value} from './lib/nested/value';"+before+'+value';
  await mkdir(join(root,'src/lib'));
  await writeFile(join(root,original),"export const base='Inherited'");
  await writeFile(join(root,entry),before);
  warm(root,entry,noNode);
  const admin=await pool(t,root,entry,{...noNode,LIVEPAGE_STORE:join(dir,'db'),LIVEPAGE_BROWSER_WARM:'0'});
  const w=await rpc(admin,'workspaces',{files:[entry]});
  const staging=join(dir,'staged'),folder=join(w.directory,'src/lib');
  await mkdir(join(staging,'nested'),{recursive:true});
  await writeFile(join(staging,'nested/value.ts'),"export const value='NewHelper'");
  async function saved(present){
    const end=Date.now()+4000;
    do{
      const state=await rpc(w,'GET source');
      assert.ok(state.files.includes(original));
      if(state.files.includes(added)===present && state.revision===state.compiledRevision){
        // A directory move and the entry write can be separate revisions.
        // Require both changes before asking for a revision-pinned build.
        const current=await rpc(w,'GET source',{path:entry});
        const status=await rpc(w,'preview',{});
        if(current.source===(present?after:before)&&status.revision===state.revision&&
            status.savedRevision===state.revision&&!status.error){
          const js=await asset(await rpc(w,'build',{base:state.revision}),'app.js');
          assert.match(js,/Inherited/);
          assert.equal(js.includes('NewHelper'),present);
          return;
        }
      }
      await wait(10);
    }while(Date.now()<end);
    assert.fail('The checkout did not converge after a directory move');
  }
  renameSync(staging,folder);
  writeFileSync(join(w.directory,entry),after);
  await saved(true);
  renameSync(folder,staging);
  writeFileSync(join(w.directory,entry),before);
  await saved(false);
});
