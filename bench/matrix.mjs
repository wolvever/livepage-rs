// Use an isolated host. This runner executes the selected upstream projects.
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {constants,cpSync,existsSync,mkdirSync,mkdtempSync,readdirSync,readFileSync,rmSync,symlinkSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve,relative} from 'node:path';
import {stage,prefetch} from './stage.mjs';
import {archive} from './archive.mjs';
import {change} from './change.mjs';
import {parseArgs} from 'node:util';
import {chromium} from 'playwright-core';
import {memory} from '../scripts/memory.mjs';
import {checkout,projects,verify,inventory} from './corpus.mjs';
import {checks,frontend} from './checks.mjs';
import {stock} from './vite.mjs';
import {fixtures,measure} from './latency.mjs';

const {positionals:[dir,...names],values}=parseArgs({allowPositionals:true,options:{
  nfs:{type:'boolean'},navigations:{type:'string',default:'1'},'fresh-context':{type:'boolean'},zip:{type:'boolean'},preload:{type:'boolean'},logic:{type:'boolean'},expressions:{type:'boolean'},editing:{type:'boolean'},local:{type:'boolean'},deps:{type:'string'},edits:{type:'string',default:'20'},engine:{type:'string'},mode:{type:'string',default:'all'}
}});
if(!dir||!values.deps||!Number.isInteger(+values.edits)||+values.edits<0
  ||!Number.isSafeInteger(+values.navigations)||+values.navigations<1
  ||!['all','build','browser','cold','cached','pool','latency','evaluation','stock','release'].includes(values.mode)
  ||(values.engine&&!['native','vite','project','single'].includes(values.engine)))throw Error('matrix.mjs CORPUS [owner/repo ...] --deps DIR');
if(values.nfs&&(!['cold','latency'].includes(values.mode)||values.editing||values.zip
  ||values.mode==='cold'&&(values.preload||values['fresh-context'])))
  throw Error('use --nfs with --mode cold or --mode latency, without --editing or --zip');
const bin=process.env.LIVEPAGE_BIN??resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
const now=()=>performance.now();
const elapsed=t=>+(now()-t).toFixed(1);
const env={...process.env,LIVEPAGE_PROFILE:'1',LIVEPAGE_BROWSER_WARM:'0',CI:'true',NEXT_TELEMETRY_DISABLED:'1',NUXT_TELEMETRY_DISABLED:'1',ASTRO_TELEMETRY_DISABLED:'1'};
delete env.NODE_COMPILE_CACHE;
delete env.LIVEPAGE_VITE_MOUNT;
delete env.LIVEPAGE_URL;
delete env.LIVEPAGE_TOKEN;
function command(app,args,stages={}) {
  const proc=spawn(bin,['--json',...args],{env,cwd:app,stdio:['ignore','pipe','pipe'],detached:true});
  let log='';
  createInterface({input:proc.stderr}).on('line',line=>{
    const stage=/^livepage ([a-z-]+) ([0-9.]+) ms$/.exec(line);
    if(stage)stages[stage[1]]=Number(stage[2]);
    else log=(log+line+'\n').slice(-1800);
  });
  proc.error=()=>log.slice(-480);
  return proc;
}
function signal(proc,sig){
  if(!proc?.pid)return;
  try{process.kill(-proc.pid,sig)}catch(e){if(e.code!=='ESRCH')throw e}
}
async function stop(proc){
  if(!proc)return;
  if(proc.exitCode!==null||proc.signalCode!==null){
    // A script can leave a watcher behind after its parent has exited.
    try{signal(proc,'SIGTERM')}catch(e){if(e.code!=='EPERM')throw e}
    return;
  }
  // Vite inherits stderr. Wait for the worker to finish flushing its
  // bytecode cache before removing the checkout, even if Rust exits first.
  const done=once(proc,'close');
  signal(proc,'SIGTERM');
  const kill=setTimeout(()=>signal(proc,'SIGKILL'),3000);
  try{await done}finally{clearTimeout(kill)}
}
async function run(app,args){
  const start=now(),proc=command(app,args);
  let output='';
  proc.stdout.on('data',s=>{output=(output+s).slice(-1800)});
  const kill=setTimeout(()=>signal(proc,'SIGKILL'),600000);
  try {
    const [code,reason]=await once(proc,'exit');
    return {ms:elapsed(start),status:code===0?'ok':'error',...(code===0?{}:{error:reason??(output+' '+proc.error()).slice(-500)})};
  } finally {clearTimeout(kill); await stop(proc)}
}
async function visible(page,text,timeout=12000){
  // Playwright polls the immediate return value. An async predicate can
  // return a truthy Promise while its result is still false.
  const until=now()+timeout;
  while(now()<until){
    try{
      await page.waitForFunction(text=>{
        const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
        return doc.body?.innerText.toLowerCase().includes(text.toLowerCase());
      },text,{timeout:Math.max(1,until-now())});
      const painted=await page.evaluate(async text=>{
        await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done())));
        const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
        return doc.body?.innerText.toLowerCase().includes(text.toLowerCase());
      },text);
      if(painted){
        if(text==='Uptime Kuma'&&await page.evaluate(()=>(
          document.querySelector('iframe[data-livepage]')?.contentDocument??document
        ).body.innerText.includes('Page Not Found')))throw Error('unexpected 404 route');
        return;
      }
    }catch(e){
      if(!e.message.includes('Execution context was destroyed'))throw e;
    }
  }
  throw Error('page text did not persist across paint');
}
function account(pid,chrome){
  const [server,browser]=memory(pid,chrome);
  const mib=server.physicalMiB!=null?'physicalMiB':'rssMiB';
  return {server,browser,totalMiB:+(server[mib]+browser[mib]).toFixed(1),cpuMs:server.cpuMs+browser.cpuMs};
}
// Read the frame's own resource timings after the visible-content clock.
async function traffic(page){
  return page.evaluate(()=>{
    const perf=document.querySelector('iframe[data-livepage]')?.contentWindow.performance??performance;
    const items=perf.getEntriesByType('resource').filter(e=>new URL(e.name).origin===location.origin);
    const deps=items.filter(e=>new URL(e.name).pathname.includes('/deps/'));
    const bytes=list=>list.reduce((sum,e)=>sum+e.transferSize,0);
    return {requests:items.length,bytes:bytes(items),dependencies:deps.length,dependencyBytes:bytes(deps)};
  });
}
async function browserTrial(app,args,path,label,edits,pool=false,release,project){
  const r={stages:{}};
  let source;
  const started=now();
  let chrome,client,worker,page;
  const errors=[],helpers=new Set();
  try{
    r.stage='source';
    source=readFileSync(path,'utf8');
    r.stage='chrome';
    // For self-contained apps, bypass request interception so Chrome can use
    // its HTTP cache. Route external URLs to an unavailable local proxy.
    const proxy=values.local?{server:'http://127.0.0.1:1',bypass:'localhost,127.0.0.1,[::1]'}:undefined;
    chrome=await chromium.launchServer({channel:'chrome',proxy});
    client=await chromium.connect(chrome.wsEndpoint());
    r.chrome=client.version();
    page=await client.newPage({serviceWorkers:'block'});
    page.on('console',msg=>{
      if(msg.type()==='error')r.lastConsoleError=msg.text().slice(0,180);
    });
    page.on('pageerror',e=>errors.push(e.message.slice(0,120)));
    if(!values.local)await page.route('**/*',route=>{
      const {hostname,pathname}=new URL(route.request().url());
      if(hostname==='automation.vuejs.org'&&pathname==='/data.json')
        return route.fulfill({json:{special:[],platinum:[],platinum_china:[],gold:[],silver:[],bronze:[]}});
      if(hostname==='app.vuejobs.com'&&pathname==='/feed/vuejs/docs')
        return route.fulfill({json:{data:[]}});
      if(['conduit.productionready.io','api.realworld.show'].includes(hostname)&&pathname.startsWith('/api/'))
        return route.fulfill({headers:{'access-control-allow-origin':'*'},json:{articles:[],articlesCount:0,tags:[]}});
      if(hostname==='api.github.com'&&pathname==='/repos/TanStack/query')
        return route.fulfill({json:{full_name:'TanStack/query',description:'Query',subscribers_count:1,stargazers_count:2,forks_count:3}});
      if(!['127.0.0.1','localhost','[::1]'].includes(hostname))return route.abort();
      if(pathname==='/api/auth/me'&&env.VITE_APP_API_URL==='/api')
        return route.fulfill({json:{data:null}});
      if(project==='preactjs/preact-www'&&pathname==='/.netlify/functions/release')
        return route.fulfill({json:{version:'10.0.0',url:'/release-fixture'}});
      if(pathname.includes('/.netlify/functions/repos'))return route.fulfill({json:[]});
      return route.continue();
    });
    if(release||project)await fixtures(page,release??project);
    r.chromeMs=elapsed(started);
    r.stage='start';
    const start=now();
    worker=command(app,pool?['serve','--pool',...args]:[release?'preview':'dev',...args],r.stages);
    // Keep a live process sample even if the framework exits before listening.
    const pending=setTimeout(()=>{
      if(worker.exitCode===null)try{r.pending=account(worker.pid,chrome.process().pid)}catch{}
    },3000).unref();
    const [line]=await Promise.race([once(createInterface({input:worker.stdout}),'line',{signal:AbortSignal.timeout(150000)}),
      once(worker,'exit').then(()=>{throw Error(worker.error()||'server exited')})]);
    clearTimeout(pending);
    const result=JSON.parse(line);
    let session=result[0]??result;
    if(session.error||session.waiting)throw Error(session.error||'no entry');
    r.readyMs=elapsed(start);
    if(session.prepared!=null)r.viteCacheHit=session.prepared;
    if(pool){
      r.stage='workspace';
      const admin=session;
      r.workspaceMs=[];
      r.createMs=[];
      r.domMs=[];
      for(let trial=0;trial<10;trial++){
        const request=now();
        const reply=await fetch(admin.url+'v2/workspaces',{method:'POST',headers:{authorization:'Bearer '+admin.token,'content-type':'application/json'},body:'{}'});
        if(!reply.ok)throw Error('workspace '+reply.status);
        session=await reply.json();
        r.createMs.push(elapsed(request));
        await page.goto(session.previewUrl,{waitUntil:'domcontentloaded',timeout:15000});
        r.domMs.push(elapsed(request));
        await visible(page,label);
        if(errors.length)throw Error(errors[0]);
        r.workspaceMs.push(elapsed(request));
      }
      const sorted=[...r.workspaceMs].sort((a,b)=>a-b);
      r.medianMs=+(0.5*(sorted[4]+sorted[5])).toFixed(1);
      r.p95Ms=sorted[9];
      r.final=account(worker.pid,chrome.process().pid);
      delete r.stage;
      r.status='ok';
      return r;
    }
    r.stage='visible';
    const load=async()=>{
      let response=await page.goto(session.url,{waitUntil:'domcontentloaded',timeout:60000});
      // Nitro can open the socket before the SSR environment accepts requests.
      for(let i=0;i<8;i++){
        if(response?.status()!==503&&!(response?.status()===500&&
          /Vite environment ".+" is unavailable/.test(await page.locator('body').innerText())))break;
        await new Promise(resolve=>setTimeout(resolve,800));
        r.readinessRetries=(r.readinessRetries??0)+1;
        response=await page.reload({waitUntil:'domcontentloaded',timeout:30000});
      }
      r.domMs??=elapsed(start);
      try{
        await visible(page,label,60000);
      }catch(error){
        // A dev server may replace its dependency graph mid-navigation.
        // Keep the page error and the full wait in the result.
        if(!project||r.moduleRetry||!errors.some(e=>e.includes('Failed to fetch dynamically imported module')))throw error;
        r.moduleRetry=true;
        await page.reload({waitUntil:'domcontentloaded',timeout:60000});
        await visible(page,label,60000);
      }
    };
    await load();
    r.startToPageMs=elapsed(start);
    r.freshChromeMs=elapsed(started);
    const vite=args.includes('--vite')&&!release;
    if(vite)r.firstTraffic=await traffic(page);
    const repeats=[];
    const count=release?20:+values.navigations;
    for(let n=0;n<count;n++){
      const repeat=now();
      await load();
      repeats.push(elapsed(repeat));
    }
    r.warmMs=repeats[0];
    if(vite)r.repeatTraffic=await traffic(page);
    if(repeats.length>1)r.navigationsMs=repeats;
    if(repeats.length>=20)r.warmP95Ms=[...repeats].sort((a,b)=>a-b)[Math.ceil(.95*count)-1];
    r.stage='account';
    r.initial=account(worker.pid,chrome.process().pid);
    if(edits){
      r.stage='edit';
      r.editsMs=[];
      const translated='{t("welcomeScreen.app.center_heading_line2")}';
      const key=source.includes(label)?label:source.includes(translated)?translated:null;
      const logic=vite&&values.logic;
      if(!key&&!logic)throw Error('edit text missing from source');
      const file=relative(app,path);
      for(let i=1;i<=edits;i++){
        const patch=logic?change({name:project,file,label,source,logic},i):null;
        const changed=patch?.next??label+' lp'+i+'!';
        const changes=patch?.changes??{[file]:source.replace(key,key===label?changed:key+" lp"+i+"!")};
        const t=now();
        for(const [name,body] of Object.entries(changes)){
          if(name===file)writeFileSync(path,body);
          else if(i===1){
            const helper=join(app,name);
            writeFileSync(helper,body,{flag:'wx'});
            helpers.add(helper);
          }
        }
        if(release){
          await stop(worker);
          const rebuild=await run(app,['build','--project']);
          r.rebuild=rebuild;
          if(rebuild.status!=='ok')throw Error(rebuild.error);
          worker=command(app,['preview',...args]);
          const [data]=await once(createInterface({input:worker.stdout}),'line',{signal:AbortSignal.timeout(150000)});
          const address=JSON.parse(data);
          session=address[0]??address;
          if(!session.url)throw Error(session.error??'no preview URL');
          await page.goto(session.url,{waitUntil:'domcontentloaded',timeout:60000});
          await visible(page,changed,60000);
          r.editsMs.push(elapsed(t));
          continue;
        }
        try{await visible(page,changed,project==='solidjs/solid-docs'?13000:6000)}
        catch(err){
          if(!err.message.includes('Timeout'))throw err;
          // Some dev servers rebuild HTML without notifying the browser.
          // Keep reload recovery separate from hot updates and time both.
          r.reloads=(r.reloads??0)+1;
          await page.reload({waitUntil:'domcontentloaded',timeout:30000});
          await visible(page,changed,45000);
        }
        r.editsMs.push(elapsed(t));
      }
      const times=[...r.editsMs].sort((a,b)=>a-b);
      if(edits>=20)r.editP95Ms=times[Math.ceil(.95*edits)-1];
      r.final=account(worker.pid,chrome.process().pid);
    }
    if(vite&&values.zip){
      r.stage='archive';
      r.archive=archive(bin,app,JSON.parse(readFileSync(join(app,'.livepage/session.json'),'utf8')));
      if(r.archive.error)throw Error(r.archive.error);
    }
    r.verified=true;
    if(errors.length)throw Error(errors[0]);
    delete r.stage;
    r.status='ok';
  }catch(e){
    r.status='error';
    r.error=errors[0]||e.message.slice(0,200);
    r.log=worker?.error();
    if(page&&!page.isClosed())r.text=await page.evaluate(()=>(
      document.querySelector('iframe[data-livepage]')?.contentDocument??document
    ).body?.innerText?.slice(0,220)).catch(()=>undefined);
    if(worker?.pid&&worker.exitCode===null&&chrome){
      try{r.failureSample=account(worker.pid,chrome.process().pid)}catch{}
    }
  } finally {
    await stop(worker);
    // This browser owns a disposable profile. Avoid flushing it to the
    // benchmark disk after sampling the whole process tree.
    if(chrome)await chrome.kill().catch(()=>{});
    if(client)await client.close().catch(()=>{});
    if(r.editsMs)writeFileSync(path,source);
    for(const helper of helpers)rmSync(helper,{force:true});
  }
  return r;
}

async function evaluate(p){
  const root=checkout(resolve(dir),p);
  verify(root,p);
  const [selected,file,label]=checks[p.repo];
  const engine=values.engine??selected;
  console.error(new Date().toISOString(),p.repo,engine);
  const r={repo:p.repo,sha:p.sha,engine,...(values.local?{local:true}:{})};
  const temp=mkdtempSync(join(tmpdir(),'lp-matrix-'));
  const monorepo=p.repo==='excalidraw/excalidraw'&&engine==='project';
  const checkoutApp=name=>join(temp,name,monorepo?p.root:'.');
  const app=checkoutApp('app');
  // Required by this app's public environment schema. No backend or credentials.
  const before={...env};
  if(p.repo==='remix-run/indie-stack')Object.assign(env,{DATABASE_URL:'file:'+join(temp,'demo.db'),SESSION_SECRET:'local-test-only'});
  if(p.repo==='shadcn-ui/taxonomy'){
    // Inert local fixtures satisfy the marketing page schema. No service access.
    const schema=readFileSync(join(root,'env.mjs'),'utf8');
    for(const [,key] of schema.matchAll(/process\.env\.([A-Z_]+)/g))env[key]='local-test-only';
    Object.assign(env,{NEXT_PUBLIC_APP_URL:'http://127.0.0.1',NEXTAUTH_URL:'http://127.0.0.1',DATABASE_URL:'mysql://127.0.0.1:1/demo'});
  }
  if(monorepo)Object.assign(env,{VITE_APP_ENABLE_ESLINT:'false',VITE_APP_ENABLE_PWA:'false',VITE_APP_DISABLE_SENTRY:'true',COREPACK_ENABLE_PROJECT_SPEC:'0',npm_config_manage_package_manager_versions:'false',pnpm_config_verify_deps_before_run:'false'});
  if(p.repo==='elk-zone/elk')env.NUXT_STORAGE_DRIVER='memory';
  if(p.repo==='taniarascia/takenote')Object.assign(env,{DEMO:'true',NODE_OPTIONS:env.NODE_OPTIONS??'--openssl-legacy-provider'});
  if(p.repo==='alan2207/bulletproof-react')env.VITE_APP_API_URL='/api';
  try{
    let from=join(root,p.root);
    let tree=root;
    if(values.mode==='latency'&&engine==='project')return {...r,skipped:'no template pool for project scripts'};
    // The selected example can live below a workspace lock. Preserve that
    // lock (or the frozen install's lock) outside the unpacked source tree.
    if(values.nfs&&engine==='native'){
      for(const name of ['package-lock.json','pnpm-lock.yaml','bun.lock','yarn.lock']){
        const lock=[join(root,name),resolve(values.deps,p.repo,name)].find(path=>existsSync(path));
        if(lock)cpSync(lock,join(temp,name));
      }
    }
    const cachedVite=values.nfs&&engine==='vite'&&values.mode==='latency';
    if(values.nfs&&!cachedVite){
      if(engine==='single'){
        const selected=join(temp,'selected');
        cpSync(join(from,file),join(selected,file),{recursive:true});
        from=selected;
      }
      const staged=join(temp,'staged');
      r.io=await stage(monorepo?root:from,staged,temp);
      if(monorepo)tree=staged;
      else from=staged;
    }
    function populate(app){
      if(monorepo){
        // Preserve parent scripts, workspace packages and pnpm's relative links.
        cpSync(tree,resolve(app,'..'),{recursive:true,verbatimSymlinks:true,mode:constants.COPYFILE_FICLONE});
        const installed=resolve(values.deps,p.repo+'-workspace');
        const parent=resolve(app,'..');
        const packages=readdirSync(join(parent,'packages')).map(n=>join('packages',n));
        // Keep relative workspace links local so TypeScript sees one package identity.
        for(const pkg of ['',p.root,...packages]){
          const deps=join(installed,pkg,'node_modules');
          if(existsSync(deps))cpSync(deps,join(parent,pkg,'node_modules'),{
            recursive:true,verbatimSymlinks:true,mode:constants.COPYFILE_FICLONE
          });
        }
        return;
      }
      if(engine==='single')cpSync(join(from,file),join(app,file),{recursive:true});
      else cpSync(from,app,{recursive:true,verbatimSymlinks:true,mode:constants.COPYFILE_FICLONE});
      if(existsSync(join(app,'package.json'))){
        const deps=resolve(values.deps,p.repo,'node_modules');
        if(!existsSync(deps))throw Error('missing installation');
        if(p.repo==='gothinkster/angular-realworld-example-app'){
          // GitHub source archives omit the pinned realworld submodule.
          cpSync(resolve(values.deps,p.repo,'realworld/assets'),join(app,'realworld/assets'),{recursive:true});
        }
        // Turbopack and SvelteKit restrict serving files outside the workspace.
        if(['vercel/commerce','sveltejs/realworld','solidjs/solid-docs','elk-zone/elk'].includes(p.repo))cpSync(deps,join(app,'node_modules'),{
          recursive:true,verbatimSymlinks:true,mode:constants.COPYFILE_FICLONE
        });
        else symlinkSync(deps,join(app,'node_modules'),'junction');
        if(p.repo==='solidjs/solid-docs')cpSync(resolve(values.deps,p.repo,'osmium/node_modules'),join(app,'osmium/node_modules'),{
          recursive:true,verbatimSymlinks:true,mode:constants.COPYFILE_FICLONE
        });
        if(p.repo==='elk-zone/elk')execFileSync(process.execPath,['scripts/prepare-translation-status.ts'],{cwd:app,env,stdio:'pipe'});
      }
    }
    const nativeEntry={'midudev/aprendiendo-react':'src/main.jsx','TanStack/query':'src/index.tsx'}[p.repo];
    const args=engine==='project'?['--project']:engine==='vite'?['--vite']:engine==='single'?['--entry',file]:nativeEntry?['--entry',nativeEntry]:[];
    // These upstream configs set a fixed port outside package.json.
    const port={'taniarascia/takenote':'3000','hakimel/reveal.js':'8000'}[p.repo];
    const preview=engine==='project'&&frontend[p.repo]?[...args,'--',...frontend[p.repo]]:
      engine==='project'&&port?[...args,'--port',port]:args;
    if(['all','build','evaluation'].includes(values.mode)){
      const build=checkoutApp('build');
      populate(build);
      r.build=await run(build,['build',...args,...(engine==='project'?[]:['--outDir',join(temp,'out')])]);
      if(values.mode==='build')return r;
    }
    populate(app);
    if(cachedVite){
      const pack=JSON.parse(execFileSync(bin,['cache',app,'--vite','--outDir',join(temp,'mount'),'--json'],{env,encoding:'utf8'}));
      const pod=join(temp,'pod');
      mkdirSync(pod);
      symlinkSync(resolve(values.deps,p.repo,'node_modules'),join(pod,'node_modules'),'junction');
      for(const lock of ['package-lock.json','pnpm-lock.yaml','bun.lock','yarn.lock']){
        if(existsSync(join(app,lock)))cpSync(join(app,lock),join(pod,lock));
      }
      const cached=prefetch(bin,pod,pack,join(temp,'cache'));
      r.io={...inventory(from,false),...cached.io};
      r.latency=await measure({app:pod,sourceRoot:from,name:p.repo,sha:p.sha,mode:engine,file,label,args:['--cache',pack.path],
        storage:cached.env,preload:values.preload,freshContext:values['fresh-context'],launches:20,logic:values.logic,expression:values.logic||values.expressions},+values.edits);
      if(r.latency.status==='ok'&&(!r.latency.io?.length||r.latency.io.some(x=>x.serialNs!==0)))
        throw Error('expected a local cache hit and local edits');
      return r;
    }
    if(values.mode==='release'){
      r.build=await run(app,['build','--project']);
      if(r.build.status!=='ok')return r;
      const serve=['solidjs/solid-docs','taniarascia/takenote'].includes(p.repo)?['--dist','dist']:['--project'];
      r.release=await browserTrial(app,serve,join(app,file),label,1,false,p.repo);
      return r;
    }
    if(values.mode==='stock'){
      r.vite=await stock({app,name:p.repo,file,label,logic:values.logic,expression:Boolean(values.expressions||values.logic)&&/\.(vue|[jt]sx?)$/.test(file)},+values.edits);
      return r;
    }
    if(p.repo==='solidjs/solid-docs'&&engine==='project'){
      cpSync(new URL('./solid.config.ts',import.meta.url),join(app,'livepage.config.ts'));
      // Both are transitive CommonJS dependencies of the pinned MDX tools.
      for(const dep of ['source-map-js','error-stack-parser']){
        const modules=join(app,'node_modules'),nested=join(modules,'.pnpm/node_modules',dep);
        if(!existsSync(join(modules,dep))&&existsSync(nested))symlinkSync(nested,join(modules,dep),'junction');
      }
    }
    if((values.mode==='evaluation'&&engine==='project')||!['evaluation','latency','cached','pool'].includes(values.mode))r.cold=await browserTrial(app,preview,join(app,file),label,+values.edits,false,null,p.repo);
    if(engine!=='project'&&values.mode!=='cold'){
      r.prepare=await run(app,['cache',...args]);
      if(r.prepare.status!=='ok'&&values.mode==='evaluation'){
        r.cold=await browserTrial(app,preview,join(app,file),label,1);
      }
      if(r.prepare.status==='ok'){
        if(['latency','evaluation'].includes(values.mode)){
          r.latency=await measure({app,launches:values.nfs?20:0,zip:values.zip,preload:values.preload,freshContext:values['fresh-context'],name:p.repo,sha:p.sha,mode:engine,args,file,label,editing:values.editing,logic:values.logic,expression:Boolean(values.editing||values.expressions||values.logic)&&/\.(vue|[jt]sx?)$/.test(file)},+values.edits);
          return r;
        }
        if(values.mode!=='pool')r.prepared=await browserTrial(app,args,join(app,file),label,+values.edits);
        r.pool=await browserTrial(app,args,join(app,file),label,0,true);
      }
    }
    return r;
  }finally{
    for(const key of Object.keys(env))if(!(key in before))delete env[key];
    Object.assign(env,before);
    // Exiting Node workers may still be flushing their bytecode cache.
    rmSync(temp,{recursive:true,force:true,maxRetries:5});
  }
}
for(const name of names.length?names:projects.map(p=>p.repo)){
  const project=projects.find(p=>p.repo===name);
  if(!project)throw Error('unknown repository '+name);
  try{console.log(JSON.stringify(await evaluate(project)))}
  catch(e){console.log(JSON.stringify({repo:name,error:e.message}))}
}
