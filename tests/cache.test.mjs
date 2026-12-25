import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync, spawn} from 'node:child_process';
import {once} from 'node:events';
import {copyFile, cp, mkdir, mkdtemp, readFile, readdir, rm, symlink, writeFile} from 'node:fs/promises';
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
  return JSON.parse(execFileSync(bin, ['warm', root, entry], {env, encoding: 'utf8', stdio: 'pipe'}));
}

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
  execFileSync(bin, ['build', root, entry, before]);
  execFileSync(bin, ['build', copy, entry, after], {env: noNode});
  for (const file of await readdir(before)) {
    assert.deepEqual(await readFile(join(before, file)), await readFile(join(after, file)));
  }
  await writeFile(join(copy, 'src/Item.vue'), '<template><h1>Other</h1></template>');
  assert.deepEqual(warm(copy, entry), {compiled: 1, reused: 1, vendor: 'hit', tailwind: 'none'});
  const out = join(dir, 'changed');
  execFileSync(bin, ['build', copy, entry, out], {env: noNode});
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
  await writeFile(join(root, 'src/page0.tsx'), 'export const moved=true;');
  assert.equal(warm(root, entry, noNode).compiled, 1);
  await rm(join(root, 'src/page1.ts'));
  assert.throws(() => warm(root, entry, noNode), /cannot resolve/);
  await writeFile(join(root, 'src/page1.ts'), 'export const x=1;');
  assert.equal(warm(root, entry, noNode).reused, 1001);
  const output = join(dir, 'built');
  execFileSync(bin, ['build', root, entry, output], {env: noNode});
  assert.match(await readFile(join(output, 'app.js'), 'utf8'), /page0\.tsx/);
});

test('corruption is a miss and cache write failures do not block a normal build', async (t) => {
  const {root, dir} = await project(t);
  const entry = 'src/main.ts';
  await writeFile(join(root, entry), 'export default () => "starter";');
  const cache = join(root, '.livepage-cache');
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
  execFileSync(bin, ['build', root, entry, join(dir, 'result')], {stdio: 'pipe'});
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
  const server = spawn(bin, ['serve', root, entry], {env: noNode, stdio: ['ignore', 'pipe', 'inherit']});
  t.after(() => server.kill());
  const {url, token, error} = JSON.parse((await once(server.stdout, 'data'))[0].toString());
  assert.equal(error, null);
  const reply = await fetch(url + 'edit', {
    method: 'POST',
    headers: {authorization: 'Bearer ' + token, 'content-type': 'application/json'},
    body: JSON.stringify({
      base: 0,
      changes: {[entry]: 'export default function App(){return <h1>draft-only</h1>}'},
    }),
  });
  assert.equal(reply.status, 200);
  assert.equal((await reply.json()).error, null);
  const out = join(dir, 'browser');
  execFileSync(bin, ['browser', root, entry, out], {env: {...noNode, VITE_TITLE: 'second-app'}});
  const js = await readFile(join(out, 'app.js'), 'utf8');
  assert.match(js, /second-app/);
  assert.doesNotMatch(js, /first-app|draft-only/);
  assert.equal(warm(root, entry, noNode).reused, 1);
});
