// Reuse the adapter. Use the project's rule files and binaries. Never run package scripts.
import {jobs} from './jobs.mjs';
import {spawnSync} from 'node:child_process';
import {existsSync,readFileSync,realpathSync,statSync,readdirSync,mkdtempSync,rmSync} from 'node:fs';
import {resolve,relative,join,sep} from 'node:path';

import {tmpdir} from 'node:os';
import {createHash} from 'node:crypto';

const home=process.cwd();
let cache, previous;
const digest=data=>createHash('sha256').update(data).digest('hex');
process.on('exit',()=>{if(cache)rmSync(cache,{recursive:true,force:true})});

// Bound the scan and the stored state. Never use a partial or failed check as a baseline.
function snapshot(root,configs){
  try{
    const rules=Object.values(configs).filter(Boolean).concat(['package.json','pnpm-lock.yaml','package-lock.json'].filter(f=>existsSync(f)));
    const key=JSON.stringify([root,configs,rules.map(f=>digest(readFileSync(f)))]);
    const files=new Map();
    let bytes=0;
    function visit(dir){
      for(const item of readdirSync(dir,{withFileTypes:true})){
        const path=join(dir,item.name);
        if(item.isDirectory()){visit(path);continue}
        if(!item.isFile()||files.size>=4096||(bytes+=statSync(path).size)>16<<20)throw Error('full check');
        files.set(path,digest(readFileSync(path)));
      }
    }
    visit('src');
    return {key,files};
  }catch{return undefined}
}

function changed(next){
  if(!next||previous?.key!==next.key)return;
  for(const name of previous.files.keys())if(!next.files.has(name))return;
  const paths=[];
  for(const [name,id] of next.files){
    if(previous.files.get(name)===id)continue;
    if(!/\.(?:[cm]?[jt]sx?|vue|svelte)$/.test(name)||paths.length>=128)return;
    paths.push(name);
  }
  if(paths.length)return paths;
}
await jobs(({query,project,cwd,configs})=>{
  process.chdir(cwd);
  try{return check(query,project,configs)}
  finally{process.chdir(home)}
});

function check(query,project,configs){
  const run=[], failures=[], issues=[];
  const options=query.config??{};
  const root=process.cwd();
  function file(name){
    if(typeof name!=='string'||name.startsWith('-')||!resolve(name).startsWith(root+sep)||
       !statSync(name).isFile())throw Error('Expected a project file');
    return relative(root,resolve(name));
  }
  const files=new Map();
  function add(tool,rule,severity,path,line,column,message,hint){
    path=path?relative(root,resolve(path)):undefined;
    if(query.path&&path&&path!==query.path)return;
    let excerpt;
    if(line && path && !path.startsWith('..') && existsSync(path)){
      if(!files.has(path)) files.set(path,readFileSync(path,'utf8').split(/\r?\n/));
      excerpt=files.get(path)[line-1]?.slice(0,320);
    }
    issues.push({tool,rule,severity,path,line,column,message:message.slice(0,1400),hint:hint?.slice(0,600),excerpt});
  }
  function executable(name){
    const deps=join(project,'node_modules');
    for(const dir of [deps,join(deps,'miaoda-react-devkit/node_modules')]){
      const path=join(dir,'.bin',name);
      if(existsSync(path))return path;
    }
    return name;
  }
  function parse(tool,stdout){
    if(tool==='typescript'){
      for(const line of stdout.split(/\r?\n/)){
        const match=/^(?:(.+)\((\d+),(\d+)\): )?(error|warning) (TS\d+): (.*)$/.exec(line);
        if(match)add(tool,match[5],match[4],match[1],Number(match[2])||undefined,Number(match[3])||undefined,match[6]);
      }
      return;
    }
    const report=JSON.parse(stdout);
    if(tool==='biome'){
      for(const d of report.diagnostics){
        const loc=d.location??{};
        add(tool,d.category,d.severity,loc.path,loc.start?.line,loc.start?.column,d.message,d.advices?.find(a=>a.message)?.message);
      }
      if(report.summary?.diagnosticsNotPrinted)throw Error('Biome truncated diagnostics');
    }else if(tool==='eslint'){
      for(const f of report)for(const d of f.messages){
        add(tool,d.ruleId??'parse',d.severity===2?'error':'warning',f.filePath,d.line,d.column,d.message,d.suggestions?.[0]?.desc);
      }
    }else{
      for(const d of report)add(tool,d.ruleId,d.severity,d.file,d.range.start.line+1,d.range.start.column+1,d.message,d.note);
    }
  }
  const tools=query.tools??[...Object.keys(options),...Object.keys(configs).filter(tool=>configs[tool])];
  if(!Array.isArray(tools)||!tools.length)failures.push({message:'No tools selected or project rule files found'});

  const local=root===project;
  const baseline=local&&!query.path&&!query.tools&&!Object.keys(options).length&&existsSync('src')?snapshot(root,configs):undefined;
  const delta=query.changed&&changed(baseline);
  for(const tool of new Set(Array.isArray(tools)?tools:[])){
    try{
      if(!Object.hasOwn(configs,tool))throw Error('Unknown tool');
      const chosen=options[tool]??configs[tool];
      if(!chosen)throw Error('No rule file found');
      const config=file(chosen);
      const original=realpathSync(config);
      if(!original.startsWith(realpathSync(project)+sep)&&!original.startsWith(root+sep))throw Error('Invalid config');
      const target=query.path?file(query.path):existsSync('src')?'src':'.';
      const targets=delta||[target];
      const ts=executable('tsgo')==='tsgo'?'tsc':'tsgo';
      const commands={
        typescript:[ts,'--noEmit','--pretty','false','-p',config],
        biome:['biome','lint','--config-path='+config,'--reporter=json','--max-diagnostics=none',...targets],
        eslint:['eslint','--config',config,'--format','json',...targets],
        'ast-grep':['ast-grep','scan',config.startsWith('sgconfig.')?'--config':'--rule',config,'--json=compact',target]
      };
      const [command,...args]=commands[tool];
      if(local&&command==='tsgo'){
        cache??=mkdtempSync(join(tmpdir(),'livepage-check-'));
        args.push('--incremental','--tsBuildInfoFile',join(cache,digest(JSON.stringify([root,config]))+'.tsbuildinfo'));
      }
      const env={...process.env};
      if(tool==='eslint'&&config.includes('.eslintrc.'))env.ESLINT_USE_FLAT_CONFIG='false';
      const result=spawnSync(executable(command),args,{encoding:'utf8',env,timeout:30000,maxBuffer:16<<20});
      if(result.error?.code==='ENOENT')throw Error(command+' not found. Install project dependencies or add it to PATH');
      if(result.error)throw result.error;
      const before=issues.length;
      try{parse(tool,result.stdout)}catch(e){throw Error(result.stderr.trim()||e.message)}
      if(result.status!==0&&issues.length===before&&!(tool==='typescript'&&query.path&&/error TS\d+:/.test(result.stdout)))
        throw Error(result.stderr.trim()||result.stdout.trim()||'Tool failed');
      run.push({tool,config});
    }catch(error){
      failures.push({tool,message:error.message.slice(0,900)});
    }
  }
  previous=!issues.length&&!failures.length?baseline:undefined;
  return {run,failures,issues};
}
