import test from 'node:test';
import assert from 'node:assert/strict';
import {buildOptions} from '../scripts/vite-api.mjs';
import * as vite from 'vite';

const plain="import vue from '@vitejs/plugin-vue';export default {plugins:[vue()],cacheDir:'.cache'}";
const options=(config,more={})=>buildOptions(vite,{'vite.config.mjs':config,...more});

test('only standalone declarative modules use native Vite config loading',()=>{
  assert.equal(options(plain).configLoader,'native');
  for(const source of [
    "import local from './src/theme.js';export default {define:local}",
    "export default {define:{HERE:import.meta.url}}",
    "export default async()=> (await import('./config.js')).default",
    "export default {plugins:[{name:'custom',config(){return {}}}]}",
    "export default {cacheDir:__dirname}",
    "export default {plugins:[...list]}",
    "export default invalid(",
  ])assert.deepEqual(options(source),{});
  assert.deepEqual(options(plain,{'vite.config.js':'export default {}'}),{});
  assert.deepEqual(buildOptions({...vite,version:'6.0.0'},{'vite.config.mjs':plain}),{});
});

test('a single preprocessor can run inline without overriding user CSS settings',()=>{
  assert.equal(options(plain,{'src/a.less':''}).css.preprocessorMaxWorkers,0);
  assert.equal(options(plain,{'src/a.less':'','src/b.scss':''}).css,undefined);
  assert.equal(options("export default {css:{preprocessorMaxWorkers:3}}").css,undefined);
});

test('lazy barrel optimization preserves explicit build and environment options',()=>{
  const icons={'src/App.tsx':"import { Heart } from 'lucide-react'; export const App=()=> <Heart/>"};
  for(const text of ['// import { Heart } from "lucide-react"', 'import type { Heart } from "lucide-react"'])
    assert.equal(options(plain,{'src/App.tsx':text}).build,undefined);
  assert.equal(options(plain,{...icons,'src/Root.vue':''}).build,undefined);
  assert.equal(options(plain).build,undefined);
  assert.equal(options(plain,icons).build.rolldownOptions.experimental.lazyBarrel,true);
  for(const section of ['build:{rolldownOptions:{experimental:{lazyBarrel:false}}}','environments:{client:{}}'])
    assert.equal(options('export default {'+section+'}',icons).build,undefined);
  assert.equal(buildOptions({...vite,rolldownVersion:'1.2.0'},{...icons,'vite.config.mjs':plain}).build,undefined);
});
