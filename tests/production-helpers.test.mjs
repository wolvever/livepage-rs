import assert from 'node:assert/strict';
import test from 'node:test';
import * as vite from 'vite';
import * as api from '../scripts/vite-api.mjs';
import {productionGraph} from '../scripts/incremental.mjs';

test('TS project build keeps Vite config loading and explicit bundler choices',()=>{
  const files={'vite.config.ts':'export default {plugins:[]}',
    'src/Card.tsx':"import {Heart} from 'lucide-react';export const Card=()=> <Heart/>"};
  const version={...vite,version:'8.3.8',rolldownVersion:'1.2.19'};
  const hook=api.barrelDefaults(version,files);
  assert.equal(hook.config.handler({}).build.rolldownOptions.experimental.lazyBarrel,true);
  const opts={onwarn(){}};
  assert.equal(hook.config.handler({build:{rollupOptions:opts,rolldownOptions:opts}}).build.rolldownOptions.experimental.lazyBarrel,true);
  for(const build of [{rolldownOptions:{experimental:{lazyBarrel:false}}},{rollupOptions:{output:{}}},{lib:{}},{ssr:true}])
    assert.equal(hook.config.handler({build}),undefined);
  assert.equal(hook.config.handler({environments:{client:{}}}),undefined);
  assert.equal(api.barrelDefaults({...version,rolldownVersion:'1.2.0'},files),undefined);
  assert.equal(api.barrelDefaults(version,{...files,'src/Card.tsx':"import * as Icons from 'lucide-react'"}),undefined);
  assert.equal(api.barrelDefaults(version,{...files,'src/Card.tsx':"import { X } from 'lucide-react'; if ("}),undefined);
});

test('new files invalidate implicit Vite globs, including those introduced by edits',()=>{
  const version={version:'8.4.0',rolldownVersion:'1.3.0'};
  const graph=source=>productionGraph(version,process.cwd(),{'src/routes.ts':source});
  for(const source of [
    "import.meta.glob('./pages/*.ts')",
    'import (`./pages/${name}.ts`)',
    'new URL(`./pages/${name}.ts`,import.meta.url)',
  ]){
    assert.equal(graph(source).acceptsNew(),false);
    const active=graph("import( './pages/home.ts' )");
    assert.equal(active.acceptsNew(),true);
    assert.equal(active.accepts({'src/routes.ts':source}),true);
    assert.equal(active.acceptsNew(),false);
  }
});

test('a production graph follows a newly imported leaf and rejects unsafe additions',async t=>{
  const site=await import('../scripts/site.mjs?add');
  t.after(()=>site.closeBuilder());
  const restart=Symbol();
  const build=(files,delta)=>site.buildSite(files,'./',false,[],false,'local',restart,delta);
  const files={'package.json':'{"type":"module"}','index.html':'<script type="module" src="/src/main.ts"></script>',
    'src/main.ts':"document.title='before'",'src/theme.js':'export default 2'};
  await build(files,false);
  const edits={'src/main.ts':"import {title} from './nested/new';document.title=title",
    'src/nested/new.ts':"export const title:string='new-title'"};
  const out=await build(edits,true);
  assert.notEqual(out,restart);
  assert.match(Object.values(out).join(' '),/new-title/);
  assert.equal(site.canAdvance(),true);
  const next={'src/nested/new.ts':"export const title:string='updated-title'"};
  const updated=await build(next,true);
  assert.match(Object.values(updated).join(' '),/updated-title/);
  assert.equal(await build({'src/main.ts':"import x from './theme';document.title=x",'src/theme.ts':'export default 3'},true),restart);
  await site.closeBuilder();
  const clean=await site.buildSite({...files,...edits,...next});
  assert.deepEqual(updated,clean);
});

test('one-shot TS builds evaluate project config and honor an explicit lazy barrel override',async()=>{
  const {buildSite}=await import('../scripts/site.mjs?options');
  const files={'package.json':'{"type":"module"}',
    'index.html':'<script type="module" src="/src/main.ts"></script>',
    'src/main.ts':"import {Label} from 'lucide-react';document.title=Label + PROJECT_VALUE",
    'src/icon.ts':"export const Label='from-project'"};
  for(const enabled of [true,false]){
    files['vite.config.ts']=`import {defineConfig} from 'vite';
      const adapter={name:'adapter-onwarn',config(c){
        const opts=(c.build??={}).rolldownOptions??={};
        opts.onwarn=()=>{};
        c.build.rollupOptions=opts;
      }};
      const label:string='-configured';
      export default defineConfig(({mode})=>({
        plugins:[adapter,{name:'options-check',configResolved(c){
          if(c.build.rolldownOptions.experimental?.lazyBarrel!==${enabled})throw Error('unexpected option')
        }}],
        resolve:{alias:{'lucide-react':__dirname+'/src/icon.ts'}},
        define:{PROJECT_VALUE:JSON.stringify(label+mode)},
        ${enabled?'':'build:{rolldownOptions:{experimental:{lazyBarrel:false}}}'}
      }))`;
    const result=Object.values(await buildSite(files)).join(' ');
    assert.match(result,/from-project/);
    assert.match(result,/-configuredproduction/);
  }
});

test('full-file callers restart the graph when an imported helper is deleted',async t=>{
  const site=await import('../scripts/site.mjs?delete');
  t.after(()=>site.closeBuilder());
  const restart=Symbol();
  const files={'index.html':'<script type="module" src="/src/main.js"></script>',
    'src/main.js':"import {x} from './helper'; document.title=x",
    'src/helper.js':"export const x='keep'"};
  const build=()=>site.buildSite({...files},'./',false,[],false,'local',restart);
  await build();
  delete files['src/helper.js'];
  assert.equal(await site.buildSite({...files},'./',false,[],false,'local',restart),restart);
});

const app={'package.json':'{"type":"module"}',
  'index.html':'<script type="module" src="/src/main.ts"></script>',
  'vite.config.ts':"export default {plugins:[{name:'custom',configResolved(c){if(c.build.watch)throw Error('watch')}}]}",
  'src/main.ts':"import './style.css'; document.title='first'",
  'src/style.css':'body{color:red}'};

const utilities={...app,
  'postcss.config.js':'export default {plugins:{tailwindcss:{}}}',
  'tailwind.config.js':"export default {content:['./src/**/*.ts'],theme:{extend:{colors:{brand:'#123456'}}}}",
  'src/main.ts':"import './style.css'; document.body.className='text-brand'",
  'src/style.css':'@tailwind utilities;'};

test('non-watch builds follow a new helper in the same checkout and recheck imports',async t=>{
  for(const original of [app,utilities]){
    const site=await import('../scripts/site.mjs?plain-'+Object.keys(original).length);
    t.after(()=>site.closeBuilder());
    const restart=Symbol();
    const build=(changes,delta=true)=>site.buildSite(changes,'./',false,[],false,'local',restart,delta);
    const files={...original,'src/theme.js':'export default 1'};
    await build(files,false);
    assert.equal(site.canAdvance(),false);
    assert.equal(await build({'src/orphan.ts':'export const orphan=2'}),restart);
    const delta={'src/main.ts':"import './style.css'; import {title} from './nested/new'; document.title=title",
      'src/nested/new.ts':"export const title:string='text-blue-500'",
      'src/nested/other.ts':"export const alternate:string='unused-helper'"};
    const out=await build(delta);
    assert.notEqual(out,restart);
    assert.equal(site.canAdvance(),false);
    assert.match(Object.values(out).join(' '),/text-blue-500/);
    assert.equal(await build({'src/main.ts':"import value from './theme';document.title=value",'src/theme.ts':'export default 2'}),restart);
    if(original===app)assert.equal(await build({'src/style.css':'@tailwind utilities;'}),restart);
    await site.closeBuilder();
    const clean=await site.buildSite({...files,...delta});
    assert.deepEqual(out,clean);
  }
});

test('a retained Vite builder discards removed and reintroduced Tailwind utilities',async t=>{
  const site=await import('../scripts/site.mjs?tailwind-edits');
  t.after(()=>site.closeBuilder());
  const restart=Symbol();
  const build=(files,delta=true)=>site.buildSite(files,'./',false,[],false,'local',restart,delta);
  await build(utilities,false);
  const change={'src/main.ts':utilities['src/main.ts'].replace('text-brand','bg-red-600')};
  const changed=await build(change);
  const restored=await build({'src/main.ts':utilities['src/main.ts']});
  await site.closeBuilder();
  assert.deepEqual(changed,await site.buildSite({...utilities,...change}));
  assert.deepEqual(restored,await site.buildSite(utilities));
});

test('adding a helper reloads a Vite config that enumerates source files',async t=>{
  const site=await import('../scripts/site.mjs?config-scan');
  t.after(()=>site.closeBuilder());
  const restart=Symbol();
  const files={...app,
    'vite.config.ts':`import {readdirSync} from 'node:fs';
      export default {define:{COUNT:String(readdirSync('src').length)}}`,
    'src/main.ts':'document.title=String(COUNT)'};
  await site.buildSite(files,'./',false,[],false,'scan',restart,false);
  const added={'src/main.ts':"import {title} from './helper';document.title=title+COUNT",
    'src/helper.ts':"export const title='count'"};
  assert.equal(await site.buildSite(added,'./',false,[],false,'scan',restart,true),restart);
});
