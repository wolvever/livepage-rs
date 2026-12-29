// Run with Node 24 and a local Chrome installation. Only generated apps are executed.
import {execFile,spawn} from 'node:child_process';
import {promisify} from 'node:util';
import {mkdir,mkdtemp,readFile,rm,symlink,writeFile} from 'node:fs/promises';
import {join,resolve,dirname} from 'node:path';
import {tmpdir} from 'node:os';
import {fileURLToPath} from 'node:url';
import {chromium,_electron} from 'playwright-core';
import {preview} from 'vite';
import {once} from 'node:events';
import {createInterface} from 'node:readline';
import {generate,secondEdit} from './generate.mjs';
import {backend} from './backend.mjs';

const exec=promisify(execFile);
const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const deps=fileURLToPath(new URL('.',import.meta.url));
const pkg=JSON.parse(await readFile(join(deps,'package.json')));
const lock=await readFile(join(deps,'package-lock.json'));
const round=Number(process.argv[2]);
if(!Number.isInteger(round)||round<1||round>5)throw Error('Run node bench/compat/run.mjs ROUND [case numbers]');
const {cases}=await import(`./round${round}.mjs`);
if(cases.length!==20)throw Error('Each round must have 20 apps');
const selected=process.argv.slice(3).map(Number);
const engines=(process.env.ENGINES||'stock,rust,optimized').split(',');

const env={...process.env,LIVEPAGE_BROWSER_WARM:'0'};
const timing=process.env.PERF==='1';
const rebuild=process.env.REBUILD==='1';
if(timing&&process.platform!=='darwin')throw Error('Physical memory sampling requires macOS');
const meter=timing&&spawn('python3',['-B',join(deps,'sample.py')],{stdio:['pipe','pipe','inherit']});
const samples=meter&&createInterface({input:meter.stdout});
async function measure(command){
  const reply=once(samples,'line');
  meter.stdin.write(command+'\n');
  return JSON.parse((await reply)[0]);
}
const elapsed=start=>Math.round((performance.now()-start)*10)/10;
const quiet={logLevel:'silent',clearScreen:false};
const host={host:'127.0.0.1',port:0};
const clean=e=>String(e.stderr||e.stdout||e.message||e).trim().replace(/\s+/g,' ').slice(0,380);

// Each Vite runs with the actual app as cwd. In-process createServer({root})
// alone leaves relative PostCSS and Tailwind paths pointing at this repository.
async function stockServer(cwd){
  const child=spawn(process.execPath,[fileURLToPath(new URL('./stock.mjs',import.meta.url))],
    {cwd,env,stdio:['ignore','ignore','pipe','ipc']});
  let errors='';
  child.stderr.on('data',chunk=>{errors=(errors+chunk).slice(-1000);process.stderr.write(chunk)});
  const exit=once(child,'exit');
  try{
    const url=await Promise.race([
      once(child,'message',{signal:AbortSignal.timeout(30000)}).then(([url])=>url),
      exit.then(()=>{throw Error(errors||'Vite exited before listening')})
    ]);
    return {url,close:async()=>{if(child.connected)child.disconnect();await exit}};
  }catch(error){child.kill();throw error}
}

async function cli(cwd,...args){
  const {stdout}=await exec(bin,[...args,'--json'],{cwd,env,timeout:60000}).catch(e=>{
    if(args[0]==='preview'&&e.stdout?.startsWith('{'))return e;
    throw e;
  });
  return JSON.parse(stdout);
}

async function visit(app,url,state,phase,edit,window,opened){
  const context=window?null:opened?.context??await chrome.newContext(app.context);
  const page=window??opened?.page??await context.newPage();
  const errors=[];
  const error=e=>errors.push(clean(e));
  const response=r=>{if(r.status()>=400)errors.push(r.status()+' '+r.url().split('?')[0])};
  page.on('pageerror',error);
  page.on('response',response);
  page.setDefaultTimeout(5000);
  try{
    await page.goto(url,{waitUntil:'domcontentloaded',timeout:20000});
    const target=phase==='reedit'||phase==='rebuild'?2:1;
    for(const revision of edit?[target-1,target]:[target]){
      const start=performance.now();
      const changing=edit&&revision===target;
      if(changing)await edit(start);
      const check=changing&&phase==='dev'?'edit':phase;
      await page.waitForFunction(([label,version])=>{
        const doc=document.querySelector('iframe[data-livepage]')?.contentDocument??document;
        const title=doc.querySelector('h1');
        return title?.textContent===label && title.checkVisibility({visibilityProperty:true}) &&
          title.getBoundingClientRect().height>0 &&
          doc.querySelector('[data-version]')?.getAttribute('data-version')===String(version) &&
          doc.querySelector('button[data-run]:enabled');
      },[app.title,revision]).then(handle=>handle.dispose());
      // Reopen revision 1 before editing it, without repeating its interactions.
      if(phase==='reedit'&&!changing)continue;
      if(opened){
        if(check==='edit')state.editMs=elapsed(start);
        else state[phase+'Ms']=elapsed(opened.start);
        if(phase==='cold')return;
        if(!revision)await opened.ready();
      }
      const scope=await page.locator('iframe[data-livepage]').count()?page.frameLocator('iframe[data-livepage]'):page;
      if(app.color){
        const color=await scope.locator('h1').evaluate(el=>getComputedStyle(el).color);
        if(color!==app.color)throw Error('CSS '+color+' expected '+app.color);
      }
      if(app.interact)await app.interact(scope,page);
      const run=scope.locator('button[data-run]');
      const before=app.api.writes;
      if(app.context.hasTouch)await run.tap();else await run.click();
      const text=app.expected+revision;
      await scope.locator('output').filter({hasText:`Saved ${text}!`}).waitFor();
      if(app.api.writes<=before||app.api.value!==String(text))throw Error('server write mismatch');
      if(errors.length)throw Error(errors.join(' '));
      state[check]=true;
    }
  }catch(e){
    const body=await page.locator('body').innerText({timeout:400}).catch(()=>'');
    throw Error([...errors,body.slice(0,140),clean(e)].join(' ').trim());
  }finally{
    page.off('pageerror',error);
    page.off('response',response);
    if(window)await window.goto('about:blank');
    else await context.close();
  }
}

async function run(app,engine,window){
  const root=await mkdtemp(join(tmpdir(),'lp-compat-'));
  const result={engine,dev:false,edit:false,build:false};
  if(rebuild)Object.assign(result,{reedit:false,rebuild:false});
  let server,liveUrl,firstRevision,daemonPid,reeditStart,local=false,metering=false;
  // A timed-out shutdown can already have removed its session file.
  // A second stop would replace the original failure with "no preview".
  const stop=async()=>{
    if(!local)return;
    local=false;
    await cli(root,'stop');
  };
  try{
    const files={'package.json':JSON.stringify(pkg),'package-lock.json':lock,...app.files};
    for(const [file,content] of Object.entries(files)){
      const path=join(root,file);
      await mkdir(dirname(path),{recursive:true});
      await writeFile(path,content);
    }
    await symlink(join(deps,'node_modules'),join(root,'node_modules'),'dir');
    const change=(source=app.next)=>writeFile(join(root,app.file),source);
    const stock=engine==='stock';
    const args=engine==='rust'?['--entry',app.entry]:['--vite'];
    let updated=false,confirmation;
    const edit=async (start,source)=>{
      await change(source);
      updated=true;
      // Pin the receipt to the written bytes. Start the CLI check in parallel
      // with Chrome and timestamp its completion before any interaction.
      if(local)confirmation=cli(root,'preview','--after',app.file,'--wait','5000')
        .then(status=>({status,ms:elapsed(start)}),error=>({error}));
    };
    try{
      for(const cold of timing?[true,false]:[false]){
        const context=timing?await chrome.newContext(app.context):null;
        const page=context&&await context.newPage();
        if(timing&&!cold){await measure('start');metering=true}
        const start=performance.now();
        let url;
        try{
          if(stock){
            server=await stockServer(root);
            url=server.url;
          }else{
            if(engine==='optimized'&&(cold||!timing)){
              const prepare=performance.now();
              try{await cli(root,'cache','--vite');result.cache=true}
              catch(e){result.cache=false;result.cacheError=clean(e)}
              if(timing)result.prepareMs=elapsed(prepare);
            }
            const [s]=await cli(root,'dev','-d',...args);
            local=true;
            result.prepared=s.prepared;
            if(s.error)throw Error(s.error);
            url=s.url;
          }
        }catch(e){await context?.close();throw e}
        if(timing&&!cold)result.launchMs=elapsed(start);
        if(!cold)liveUrl=url;
        const ready=async()=>{
          if(stock)return;
          const status=await cli(root,'preview');
          result.start=status.engine;
          if(timing&&!cold){
            if(!status.pid)throw Error('Missing LivePage process');
            daemonPid=status.pid;
            await measure(String(status.pid));
          }
        };
        if(!timing)await ready();
        await visit(app,url,result,cold?'cold':'dev',edit,null,
          timing?{context,page,start,ready}:null);
        if(cold){
          await stop();
          await server?.close();server=null;
        }
      }
    }catch(e){result.error=clean(e)}
    finally{await server?.close();server=null}
    if(local){
      const receipt=await confirmation;
      if(receipt?.error)throw receipt.error;
      const status=receipt?.status??await cli(root,'preview');
      result.end=status.engine;
      firstRevision=status.revision;
      if(status.error)result.status=clean(status.error);
      if(result.edit&&(!status.revision||status.error||status.savedRevision!==status.revision)){
        result.edit=false;result.error='Edit did not persist';
      }else if(timing&&result.edit){
        result.receiptMs=receipt.ms;
        result.durableMs=Math.max(result.editMs,receipt.ms);
      }
    }
    if(!updated){
      await stop();
      await change();
    }
    const outDir=join(root,'dist');
    const production=async phase=>{
      const building=performance.now();
      if(stock)await exec(process.execPath,[join(root,'node_modules/vite/bin/vite.js'),'build','--logLevel','error'],{cwd:root,env,timeout:60000});
      else await cli(root,'build',...(!local?args:engine==='optimized'?['--vite']:[]),'--outDir',outDir);
      if(timing||rebuild)result[phase+'Ms']=elapsed(building);
      if(timing&&phase==='rebuild')result.reeditToExportMs=elapsed(reeditStart);
      server=await preview({...quiet,root,configFile:false,preview:host,build:{outDir}});
      const url=server.resolvedUrls.local[0];
      await visit(app,url,result,phase);
      return url;
    };
    try{
      const url=await production('build');
      if(metering){Object.assign(result,await measure('end'));metering=false}
      if(window){
        result.desktop=false;
        try{await visit(app,url,result,'desktop',null,window)}
        catch(e){result.desktopError=clean(e)}
      }
    }catch(e){result.buildError=clean(e)}
    // Preserve the original CPU and memory window, including stock's shutdown
    // before build. Only start the second edit after the first output passed.
    if(rebuild&&result.dev&&result.edit&&result.build&&!metering){
      try{
        await server.close();server=null;
        await rm(outDir,{recursive:true});
        if(timing){
          await measure(stock?'start':'start '+daemonPid);
          metering=true;
        }
        if(stock){
          server=await stockServer(root);
          liveUrl=server.url;
        }
        const next=secondEdit(app);
        await visit(app,liveUrl,result,'reedit',start=>{
          reeditStart=start;
          return edit(start,next);
        });
        if(stock){
          await server.close();server=null;
        }else{
          const {status,error}=await confirmation;
          if(error||status.error||status.engine!==result.end||
            !(status.revision>firstRevision)||status.savedRevision!==status.revision){
            result.reedit=false;
            throw error??Error(status.error||'Second edit changed engine or did not persist');
          }
        }
        await production('rebuild');
        if(metering){
          const {cpuMs,peakMiB,chromeMiB,serverMiB}=await measure('end');
          metering=false;
          Object.assign(result,{rebuildCpuMs:cpuMs,rebuildPeakMiB:peakMiB,rebuildChromeMiB:chromeMiB});
          if(!stock)result.rebuildServerMiB=serverMiB;
        }
      }catch(e){result.rebuildError=clean(e)}
    }
    return result;
  }finally{
    if(metering)await measure('end');
    await server?.close();
    await stop();
    await rm(root,{recursive:true,force:true,maxRetries:5});
  }
}

const queue=cases.map((spec,i)=>({spec,id:i+1})).filter(({id})=>!selected.length||selected.includes(id));
async function worker(){
  if(round!==5||!env.ELECTRON_BIN)return consume();
  const cwd=await mkdtemp(join(tmpdir(),'lp-electron-'));
  let electron;
  try{
    electron=await _electron.launch({executablePath:env.ELECTRON_BIN,cwd,
      args:[fileURLToPath(new URL('./desktop.cjs',import.meta.url)),'--user-data-dir='+cwd],
      env:{...env,HOME:cwd,CFFIXED_USER_HOME:cwd},timeout:90000});
    if(timing)await measure('exclude '+electron.process().pid);
    await consume(await electron.firstWindow());
  }finally{
    await electron?.close();
    await rm(cwd,{recursive:true,force:true,maxRetries:5});
  }
}
async function consume(window){
  while(queue.length){
    const {spec,id}=queue.shift();
    const api=await backend(spec.protocol);
    try{
      const app=generate(spec,api);
      const row={round,id,title:app.title,framework:app.framework,tech:spec.tech,protocol:spec.protocol??'http',chrome:chrome.version(),runs:[]};
      // Rotate order to balance filesystem and Chrome warmup effects.
      const split=timing?(id-1+round)%engines.length:0;
      for(const engine of [...engines.slice(split),...engines.slice(0,split)]){
        try{row.runs.push(await run(app,engine,window))}
        catch(e){row.runs.push({engine,error:clean(e)})}
      }
      console.log(JSON.stringify(row));
      if(row.runs.some(r=>r.engine==='rust'&&(r.start!=='rust'||r.end!=='rust')||
          r.engine==='optimized'&&(r.start!=='vite'||r.end!=='vite')))process.exitCode=1;
      if(row.runs.some(r=>!r.dev||!r.edit||!r.build||r.cache===false||
        (rebuild&&(!r.reedit||!r.rebuild))||
        (r.engine==='optimized'&&!r.prepared)||(window&&!r.desktop)))process.exitCode=1;
    }finally{await api.close()}
  }
}
if(!queue.length||engines.some(e=>!['stock','rust','optimized'].includes(e)))throw Error('Invalid selection');
// Apply the same sandbox memory settings to every engine, including stock Vite.
const args=(await readFile(new URL('../../scripts/chrome.args',import.meta.url),'utf8')).trim().split(/\s+/);
const chrome=await chromium.launch({channel:'chrome',args});
try{
  if(timing){
    const cdp=await chrome.newBrowserCDPSession();
    const {processInfo}=await cdp.send('SystemInfo.getProcessInfo');
    await cdp.detach();
    await measure('browser '+processInfo.find(p=>p.type==='browser').id);
  }
  await Promise.all(Array.from({length:timing?1:Math.min(2,queue.length)},worker));
}
finally{await chrome.close();if(meter)meter.stdin.end()}
