// Run only when the dependency set, SFC, or utility candidates change.
import {respond} from './worker-output.mjs';
import {createInterface} from "node:readline";
import {existsSync,mkdirSync,writeFileSync,readFileSync} from 'node:fs';
import * as modules from 'node:module';
const {createRequire}=modules;
import {resolve} from 'node:path';
import {fileURLToPath} from 'node:url';

console.log = console.error;
// A service may exit with a builder still idle. Project timers must not
// keep an orphan compiler alive after its owner closes the input pipe.
if(process.argv[2]==='--worker')
  process.stdin.once('end',()=>setTimeout(()=>process.exit(0),1500).unref());
// Enable bytecode reuse before loading any project compiler.
if(process.argv[2]==='--worker'&&!process.env.NODE_COMPILE_CACHE&&!process.env.NODE_DISABLE_COMPILE_CACHE){
  const cache=resolve(process.env.LIVEPAGE_CACHE_DIR||'.livepage','bytecode');
  modules.enableCompileCache?.(process.env.LIVEPAGE_CACHE_DIR||existsSync(cache)?cache:undefined);
}
const project = createRequire(resolve('package.json'));

async function bundle(packages,record) {
  const {build} = await import('esbuild');
  const imports = [];
  const entries = [];
  for (const [id, names] of Object.entries(packages)) {
    if (!/^(@[\w.-]+\/)?[\w-][\w.-]*(\/[\w.-]+)*$/.test(id) || id.split('/').includes('..'))
      throw Error('Unsupported package ' + id);
    const spec = JSON.stringify(id);
    const name = 'p' + entries.length;
    if (!names.length) imports.push('import ' + spec);
    if (names.includes('*')) {
      imports.push('import * as ' + name + ' from ' + spec);
      entries.push(spec + ':{...' + name + ',__esModule:true}');
    } else {
      const fields = names.map((key, i) => {
        const symbol = name + '_' + i;
        if (!/^[\w$]+$/.test(key)) throw Error('Unsupported export ' + key);
        imports.push('import {' + key + ' as ' + symbol + '} from ' + spec);
        return JSON.stringify(key) + ':' + symbol;
      });
      entries.push(spec + ':{__esModule:true,' + fields.join(',') + '}');
    }
  }
  const contents = imports.join(';\n') + ';\nglobalThis.__packages={' + entries.join(',') + '};';
  const result = await build({
    stdin: {contents, resolveDir: process.cwd()},
    metafile: Boolean(record),
    // Bare folders can use the React and Vue runtimes shipped with this checkout.
    nodePaths:existsSync('package.json')?[]:[fileURLToPath(new URL('../node_modules',import.meta.url))],
    bundle: true, write: false, minify: true, format: 'iife', platform: 'browser',
    define: {'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false'},
  });
  if (result.outputFiles.length !== 1) throw Error('Import CSS from the source tree');
  if(record)record(result.outputFiles[0].text,result.metafile.inputs);
  return result.outputFiles[0].text;
}

// Tailwind 4 accumulates utility rules. Share a compiler only while its
// candidate set is a subset of this revision. A removal starts a clean set.
let lastStyle;
async function utilitySheet(css,content,prepare){
  let tools=project;
  try{tools.resolve('@tailwindcss/node');tools.resolve('@tailwindcss/oxide')}
  catch{tools=createRequire(project.resolve('@tailwindcss/vite'))}
  const {Scanner}=tools('@tailwindcss/oxide');
  const tokens=new Set(new Scanner({sources:[]}).scanFiles([{content,extension:'tsx'}]));
  let state=lastStyle;
  lastStyle=undefined;
  if(state?.css!==css||[...state.tokens].some(name=>!tokens.has(name))){
    const {compile}=tools('@tailwindcss/node');
    const compiler=await compile(css,{base:process.cwd(),onDependency(){}});
    state={css,compiler,tokens:new Set()};
  }
  const output=state.compiler.build([...tokens].filter(name=>!state.tokens.has(name)));
  state.tokens=tokens;
  lastStyle=state;
  return prepare?JSON.stringify({css:output,rules:[]}):output;
}

let processor, current, stock;
async function defaults(){
  if(stock===undefined){
    stock=null;
    try{
      const table=JSON.parse(readFileSync(new URL('../node_modules/.cache/livepage/tailwind.json',import.meta.url)));
      stock=(await import('./style-index.mjs')).stockStyles(project,table)??null;
    }catch{} // Optional install data. Always allow the project's compiler.
  }
  return stock;
}
async function style({css, content, isolated, prepare}) {
  if(/@import\s+["']tailwindcss(?:["']|\/)/.test(css))return utilitySheet(css,content,prepare);
  if (!processor || isolated) {
    const config = ['js','cjs','ts','mjs'].map(ext => resolve('tailwind.config.' + ext)).find(existsSync);
    if(isolated&&prepare&&!config&&css.trim()==='@tailwind utilities;'){
      const select=await defaults();
      if(select)try{
        const result=select(content);
        if(result)return result;
      }catch{} // Missing compiler inputs or unfamiliar package layout.
    }
    const tailwind = project('tailwindcss');
    const postcss = createRequire(project.resolve('tailwindcss'))('postcss');
    const options = config ? project('tailwindcss/loadConfig')(config) : {};
    // Tailwind 3 keeps old classes for the same config. Include the actual
    // content in the config hash when the helper serves different drafts.
    if (isolated) {
      const config = {...options, content:[{raw:content, extension:'tsx'}]};
      if(prepare)return (await import('./style-index.mjs')).prepareStyles(postcss,tailwind,config,css,content);
      return postcss([tailwind(config)]).process(css, {from:undefined}).then(result => result.css);
    }
    // Keep the Tailwind configuration stable while scanning the latest in-memory draft.
    options.content = {files:[{raw:'source',extension:'tsx'}],transform:{tsx:()=>current}};
    processor = postcss([tailwind(options)]);
  }
  current = content;
  return processor.process(css, {from:undefined}).then(result => result.css);
}

// Render the pinned module graph. Never resolve a local import from the working tree.
async function render({render:entry, modules, env}) {
  const cache=new Map();
  function load(path) {
    if(cache.has(path)) return cache.get(path);
    const unit=modules[path], exports={};
    if(!unit) throw Error('Missing module '+path);
    cache.set(path,exports);
    new Function('require','exports','__env',unit.code)(spec => {
      if(unit.links?.[spec]) return load(unit.links[spec]);
      const pkg=project(spec);
      return pkg?.__esModule ? pkg : {...pkg, default:pkg, __esModule:true};
    },exports,env);
    return exports;
  }
  const component=load(entry).default;
  if(entry.endsWith('.vue')) {
    return project('vue/server-renderer').renderToString(project('vue').createSSRApp(component));
  }
  if(!entry.endsWith('x') || !component) throw Error('Use a default React or Vue component for prerendering');
  return project('react-dom/server').renderToString(project('react').createElement(component));
}

const restart=Symbol();
let closeSite;
async function sheet({sheet,path,source}){
  if(sheet==='scss')return project('sass').compileString(source,{style:'compressed'}).css;
  if(sheet==='less')return (await project('less').render(source,{javascriptEnabled:false})).css;
  const config=['mjs','cjs','js'].map(ext=>resolve('postcss.config.'+ext)).find(existsSync);
  if(!config)throw Error('Unsupported PostCSS configuration');
  if(source.trim()==='@tailwind utilities;'&&config.endsWith('.mjs')&&await defaults()&&
    (await import('./style-index.mjs')).stockProcessor(readFileSync(config,'utf8')))return source;
  stock=null;
  const {pathToFileURL}=await import('node:url');
  const opts=(await import(pathToFileURL(config))).default;
  if(!Array.isArray(opts?.plugins))throw Error('Expected a PostCSS processor array');
  // The utility compiler scans the live draft. Mixed pipelines need Vite.
  if(source.includes('@tailwind')){
    if(opts.plugins.length===1&&opts.plugins[0]?.postcssPlugin==='tailwindcss')return source;
    throw Error('Unsupported Tailwind pipeline');
  }
  const result=await project('postcss')(opts.plugins).process(source,{from:resolve(path),map:false});
  if(result.messages.some(m=>m.type.includes('dependency')))throw Error('External PostCSS inputs');
  return result.css;
}

async function run(request) {
  if(request.advance){
    const {advanceSite}=await import('./site.mjs');
    await advanceSite(request.owner,request.advance);
    return 'ready';
  }
  if(request.preload){
    // Load compiler modules only. Evaluating a project config or invoking
    // its build hooks requires an explicit production request.
    const {projectVite}=await import('./vite-api.mjs');
    await projectVite(project);
    if(request.sfc)project('vue/compiler-sfc');
    return 'ready';
  }
  if(request.sheet)return sheet(request);
  if(request.vite){
    const {buildSite,hasBuilder,closeBuilder,canAdvance}=await import('./site.mjs');
    closeSite=closeBuilder;
    const site=await buildSite(request.vite,request.base,request.preset,request.binary,request.preview,request.owner,restart,request.incremental,request.namespace);
    return site===restart?restart:{site,retained:hasBuilder(),graph:canAdvance()};
  }
  if(request.select||request.mark){
    const {mark,select}=await import('./selection.mjs');
    return JSON.stringify(request.mark?mark(request.mark):select(request.select));
  }
  if (request.render) return render(request);
  if (request.vue) {
    const {compileVue} = await import('../web/sfc.mjs');
    return JSON.stringify(compileVue(request.vue, request.source));
  }
  if (request.packages) return bundle(request.packages);
  return style(request);
}

if(process.argv[2]==='--runtimes'){
  // Prepare framework-only bundles once at installation, outside project folders.
  const dest=resolve('node_modules/.cache/livepage');
  mkdirSync(dest,{recursive:true});
  const {build}=await import('esbuild');
  await build({entryPoints:['web/sfc.mjs'],bundle:true,minify:true,format:'esm',outfile:resolve(dest,'sfc.js')});
  const runtimes={
    react:{react:['*'],'react-dom':['*'],'react-dom/client':['*'],'react/jsx-runtime':['*']},
    vue:{vue:['*']}
  };
  if(existsSync(resolve('node_modules/tailwindcss/package.json'))){
    const {stockTable}=await import('./style-index.mjs');
    writeFileSync(resolve(dest,'tailwind.json'),JSON.stringify(await stockTable(project)));
  }
  const {createHash}=await import('node:crypto');
  const {runInNewContext}=await import('node:vm');
  const digest=data=>createHash('sha256').update(data).digest('hex');
  // Only certify flat installs. Capture the exact sources esbuild read and
  // the package manifests that selected them, including transitive imports.
  for(const [name,imports] of Object.entries(runtimes)){
    if(!existsSync(resolve('node_modules',name)))continue;
    const file=resolve(dest,name+'.js');
    let manifest='';
    const script=await bundle(imports,(code,inputs)=>{
      const files={};
      for(const path of Object.keys(inputs)){
        if(path==='<stdin>')continue;
        if(!path.startsWith('node_modules/'))return;
        const id=path.slice('node_modules/'.length);
        if(id.includes('/node_modules/'))return;
        const pkg=id.split('/').slice(0,id.startsWith('@')?2:1).join('/');
        files[id]=digest(readFileSync(path));
        files[pkg+'/package.json']??=digest(readFileSync(resolve('node_modules',pkg,'package.json')));
      }
      const scope={};
      runInNewContext(code,scope);
      const bindings=Object.fromEntries(Object.entries(scope.__packages).map(([id,value])=>[id,Object.keys(value)]));
      manifest=JSON.stringify({runtime:digest(code),files,bindings});
    });
    writeFileSync(file,script);
    writeFileSync(file+'.json',manifest);
  }
}else for await (const line of createInterface({input:process.stdin})) {
  try {
    const request=JSON.parse(line);
    const output=await run(request);
    if(output===restart){
      await closeSite?.();
      respond({restart:true},()=>process.exit(0));
      break;
    }
    respond(request.vite?output:{output});
  } catch (e) {
    respond({error:String(e)});
  }
}
await closeSite?.();
