import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {dirname,join,sep} from 'node:path';

// Ask the installed Tailwind compiler for common rules and their actual cascade positions.
// Extra selectors live only in the cache. Page CSS gets just the requested rules.
export async function prepareStyles(postcss,tailwind,config,source,content) {
  const compile=async options=>postcss([tailwind(options)]).process(source,{from:undefined});
  const plain=async()=>JSON.stringify({css:(await compile(config)).css,rules:[]});
  const keep=config.safelist ?? [];
  if(config.prefix || config.important || keep.some(x=>typeof x!=='string') ||
     !source.includes('@tailwind utilities'))return plain();

  const probes=new Set();
  const add=name=>{if(!content.includes(name)&&!keep.includes(name))probes.add(name)};
  for(const name of 'flex grid block inline-block inline-flex hidden items-center justify-center flex-col flex-row flex-wrap w-full h-full w-auto h-auto mx-auto font-bold font-normal font-medium font-semibold text-center text-left text-right rounded rounded-lg rounded-md rounded-full text-white text-black bg-white bg-black bg-transparent'.split(' '))add(name);
  for(const size of 'xs sm base lg xl 2xl 3xl 4xl 5xl 6xl 7xl 8xl 9xl'.split(' '))add('text-'+size);
  for(const name of 'gap gap-x gap-y p px py pt pb pl pr m mx my mt mb ml mr w h'.split(' ')){
    for(const value of [0,1,2,3,4,5,6,7,8,9,10,12,14,16,20,24,32,40,48,64])add(name+'-'+value);
  }
  for(const name of 'text leading gap gap-x gap-y w h min-w min-h max-w max-h p px py pt pb pl pr m mx my mt mb ml mr rounded'.split(' ')){
    for(const value of [987654,987655])add(name+'-['+value+'px]');
  }
  const result=await compile({...config,safelist:[...keep,...probes]});
  let css='',offset=0;
  const rules=[];
  for(const node of result.root.nodes){
    const name=node.raws.tailwind?.candidate;
    const text=node.toString()+'\n';
    if(probes.has(name)){
      if(node.type!=='rule'||node.selector.replaceAll('\\','')!=='.'+name)return plain();
      rules.push([name,offset,text]);
    }else{
      css+=text;
      offset+=Buffer.byteLength(text);
    }
  }
  // Arbitrary lengths are eligible only if the compiler varied the literal and selector together.
  const lookup=new Map(rules.map(([name,,text])=>[name,text]));
  const supported=rules.filter(([name,,text])=>{
    if(!name.endsWith('px]'))return true;
    return name.includes('987654')&&text.split('987654').length>=3&&
      lookup.get(name.replace('987654','987655'))===text.replaceAll('987654','987655');
  });
  // Stock utilities always have a name. Custom rules or extractors can
  // give a bare number a meaning, so only skip it on the standard path.
  const numbers=!config.plugins?.length&&!config.presets?.length&&!config.content?.extract&&
    !config.content?.transform&&!config.separator&&!config.corePlugins;
  return JSON.stringify({css,rules:supported,numbers});
}

// A default content list is replaced with the actual in-memory graph.
// Config expressions, other options and mixed processors require the usual loader.
export function stockProcessor(source){
  const match=/^\s*import\s+([a-zA-Z_$][\w$]*)\s+from\s+(['"])tailwindcss\2\s*;\s*export\s+default\s*\{\s*plugins\s*:\s*\[\s*\1\(\s*\{\s*content\s*:\s*\[([^\]]*)\]\s*\}\s*\)\s*\]\s*\}\s*;?\s*$/.exec(source);
  return !!match&&match[3].split(',').every(path=>/^(['"])[\w./*?-]+\1$/.test(path.trim()));
}

function fingerprint(project,files){
  const root=dirname(project.resolve('tailwindcss/package.json'));
  const hash=createHash('sha256');
  for(const path of files)hash.update(readFileSync(join(root,path)));
  hash.update(readFileSync(createRequire(project.resolve('tailwindcss')).resolve('postcss/package.json')));
  return hash.update(readFileSync(new URL(import.meta.url))).digest('hex');
}

// At installation, ask the same compiler for a table with no selected rules.
// Keep its exact order and all potential utility families for miss detection.
export async function stockTable(project){
  const tw=project('tailwindcss');
  const postcss=createRequire(project.resolve('tailwindcss'))('postcss');
  const config={content:[{raw:'',extension:'tsx'}]};
  const {rules}=JSON.parse(await prepareStyles(postcss,tw,config,'@tailwind utilities;',''));
  const options=project('tailwindcss/resolveConfig')(config);
  const ctx=project('tailwindcss/lib/lib/setupContextUtils').createContext(options);
  const keys=[...ctx.candidateRuleMap.keys()].filter(k=>typeof k==='string');
  const bare=ctx.getClassOrder(keys).filter(([,order])=>order!==null).map(([name])=>name);
  const root=dirname(project.resolve('tailwindcss/package.json'));
  const files=['package.json',...Object.keys(project.cache)
    .filter(p=>p.startsWith(root+sep+'lib'+sep)||p.startsWith(root+sep+'stubs'+sep))
    .map(p=>p.slice(root.length+1).split(sep).join('/'))];
  return {files,digest:fingerprint(project,files),keys,bare,rules};
}

export function stockStyles(project,table){
  if(table.digest!==fingerprint(project,table.files))return;
  return content=>select(project,table,content);
}

function select(project,table,content){
  const extract=project('tailwindcss/lib/lib/defaultExtractor').defaultExtractor({tailwindConfig:{separator:':',prefix:''}});
  const families=new Set(table.keys),bare=new Set(table.bare);
  const selected=new Set();
  for(const line of content.split('\n'))for(const name of extract(line.trim())){
    if(name.includes('['))return;
    const base=name.split(':').at(-1).replace(/^!?-?/,'');
    if(bare.has(base)){selected.add(name);continue}
    for(const match of base.matchAll(/[-/]/g)){
      if(families.has(base.slice(0,match.index))){selected.add(name);break}
    }
  }
  let css='',offset=0;
  const rules=[];
  for(const [name,,text] of table.rules){
    if(selected.delete(name)){
      css+=text;
      offset+=Buffer.byteLength(text);
    }else if(!content.includes(name))rules.push([name,offset,text]);
  }
  if(selected.size)return;
  return JSON.stringify({css,rules,numbers:true});
}
