import test from 'node:test';
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {mkdtemp,mkdir,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {parallelCss} from '../scripts/vite-css.mjs';
import {createServer} from 'vite';

const source={
  'package.json':'{"type":"module"}',
  'postcss.config.js':'export default {plugins: {tailwindcss:{}, autoprefixer:{},}};',
  'tailwind.config.js':"export default {content:['./src/**/*.jsx']}",
  'src/main.jsx':"document.body.className='text-red-500 flex card'",
  'src/index.css':"@tailwind base;@tailwind utilities;@layer utilities{.card{@apply p-2;background-image:url('./icon.svg')}}",
  'src/icon.svg':'<svg xmlns="http://www.w3.org/2000/svg"></svg>'
};

test('only the standard PostCSS pipeline can use a separate worker',()=>{
  const project=path=>({version:path.startsWith('tailwind')?'3.4.18':path.startsWith('autoprefixer')?'10.1.0':'8.4.0'});
  for(const config of [{css:{postcss:{plugins:[]}}},{css:{devSourcemap:true}},{build:{sourcemap:true}},{environments:{}}]){
    assert.equal(parallelCss('.',source,project).config.handler(config),undefined);
  }
  for(const config of ["export default {plugins:{tailwindcss:{config:'./tw.js'},autoprefixer:{}}}",
    "export default {plugins:{autoprefixer:{},tailwindcss:{}}}",'export default getConfig()'])
    assert.equal(parallelCss('.',{...source,'postcss.config.js':config},project),undefined);
});

test('parallel Tailwind retains CSS URLs, import dependencies and subsequent utility updates',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-css-'));
  const initial=process.cwd();
  t.after(async()=>{process.chdir(initial);await rm(root,{force:true,recursive:true,maxRetries:4})});
  await mkdir(join(root,'src'));
  await mkdir(join(root,'node_modules/autoprefixer'),{recursive:true});
  for(const name of ['tailwindcss','postcss'])
    await symlink(resolve('node_modules',name),join(root,'node_modules',name),'junction');
  await writeFile(join(root,'node_modules/autoprefixer/package.json'),'{"name":"autoprefixer","version":"10.0.0","main":"index.js"}');
  await writeFile(join(root,'node_modules/autoprefixer/index.js'),`
    module.exports=()=>({postcssPlugin:'prefix',OnceExit(root){
      root.append({selector:'.worker-'+require('node:worker_threads').isMainThread,nodes:[{prop:'display',value:'flex'}]})
    }})`);
  for(const [file,text] of Object.entries(source))await writeFile(join(root,file),text);
  process.chdir(root);
  const hook=parallelCss(root,source,createRequire(join(root,'package.json')));
  const server=await createServer({root,logLevel:'error',plugins:[hook],
    optimizeDeps:{noDiscovery:true},server:{middlewareMode:true,watch:null,hmr:false}});
  try{
    const id='/src/index.css?direct';
    const first=await server.transformRequest(id);
    assert.match(first.code,/worker-false/);
    assert.match(first.code,/text-red-500/);
    const css=await server.moduleGraph.getModuleByUrl(id);
    for(const name of ['src/icon.svg','src/main.jsx','tailwind.config.js'])
      assert.ok([...css.importedModules].some(module=>module.url.endsWith('/'+name)),name);
    await writeFile(join(root,'src/main.jsx'),source['src/main.jsx']+";document.body.classList.add('bg-blue-400')");
    server.moduleGraph.invalidateAll();
    const second=await server.transformRequest(id);
    assert.match(second.code,/bg-blue-400/);
  }finally{await server.close()}
});
