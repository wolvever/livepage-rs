import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {prepareStyles,stockTable,stockStyles,stockProcessor} from '../scripts/style-index.mjs';

const req=createRequire(import.meta.url);
const css='@tailwind utilities;';

test('precompiled stock utilities preserve the installed compiler cascade and reject misses',async()=>{
  const table=await stockTable(req);
  assert.ok(table.files.includes('stubs/config.full.js'));
  const select=stockStyles(req,table);
  for(const raw of ['class="grid pl-4 gap-2"','const n=12; export default ()=> <p className="font-bold text-3xl p-4 px-1">Test</p>']){
    const actual=select(raw);
    assert.ok(actual);
    const expected=await prepareStyles(req('postcss'),req('tailwindcss'),{content:[{raw,extension:'tsx'}]},css,raw);
    assert.deepEqual(JSON.parse(actual),JSON.parse(expected));
  }
  for(const raw of ['md:grid','p-[35px]','-mx-4','text-red-500','!grid','[color:red]','bg-black/50'])
    assert.equal(select(raw),undefined,raw);
  assert.equal(stockStyles(req,{...table,digest:'bad'}),undefined);
});

test('only a standalone stock Tailwind processor can skip config evaluation',()=>{
  const config="import tw from 'tailwindcss';export default {plugins:[tw({content:['./src/*.tsx']})]}";
  assert.equal(stockProcessor(config),true);
  for(const src of [config+';run()',config.replace("'./src/*.tsx'","someCall()"),config.replace('content:',"prefix:'p',content:"),
    config.replace('tw({','other({'),config.replace('tw({','other(),tw({')])
    assert.equal(stockProcessor(src),false);
});
