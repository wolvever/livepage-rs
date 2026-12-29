import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';

test('prepared bindings load only the parsers needed by the current module',async()=>{
  const require=createRequire(import.meta.url);
  const loaded=id=>Boolean(require.cache[require.resolve(id)]);
  const {bindings,vueComponents}=await import('../scripts/bindings.mjs');
  const files={
    'src/main.ts':'console.log(1)',
    'src/App.tsx':'export default function App(){return <h1>Hello</h1>}',
    'src/Panel.vue':'<script setup>const n=1</script><template><h1>Hello</h1></template>'
  };
  const packages=[];
  const project=id=>{
    packages.push(id);
    return {version:id.startsWith('react/')?'18':'3'};
  };
  const hooks=bindings(resolve(),files,project);
  vueComponents(resolve(),files);
  hooks.load(resolve('src/main.ts'));
  assert.equal(loaded('@babel/parser'),false);
  assert.match(hooks.load(resolve('src/App.tsx')).code,/livepage:react/);
  assert.equal(loaded('@vue/compiler-sfc'),false);
  assert.deepEqual(packages,['react/package.json']);
  assert.match(hooks.load(resolve('src/Panel.vue')).code,/livepage:vue/);
  assert.equal(loaded('@vue/compiler-sfc'),true);
});
