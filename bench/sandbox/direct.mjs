// Direct writes into a fresh sparse checkout in each round. See README.md.
import {execFileSync,spawn} from 'node:child_process';
import {once} from 'node:events';
import {existsSync,mkdirSync,mkdtempSync,renameSync,rmSync,writeFileSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {openChrome} from './sandbox-browser.mjs';
import {elapsed,measure} from './sandbox-metrics.mjs';
import {request,rpc,asset} from '../../tests/http.mjs';

const [binary,project,output,count='50',scenario='mkdir,again']=process.argv.slice(2);
const editing=process.env.EDITING==='1';
const steps=scenario.split(',');
if(!output||!Number.isSafeInteger(+count)||+count<1||
   !['mkdir,again','move','text,css,package','package','uncached'].includes(scenario))
  throw Error('Expected BINARY APP OUTPUT [ROUNDS] [mkdir,again | move | text,css,package | package | uncached]');
const bin=resolve(binary),app=resolve(project),dir=mkdtempSync(join(resolve(output),'direct-'));
const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_STORE:join(dir,'db')};
const vue=existsSync(join(app,'src/Page.vue'));
const file=vue?'src/Page.vue':'src/Page.tsx';
const page=(imports,expr)=>vue
  ?'<script setup lang="ts">'+imports+'</script><template><h1>{{ '+expr+' }}</h1></template>'
  :imports+'export default function Page(){return <h1>{'+expr+'}</h1>}';

function change(root,kind,n,text){
  const put=(path,content)=>writeFileSync(join(root,path),content);
  const helper='export const label:string="'+text+'"';
  const folder='src/lib'+n;
  if(kind==='again')return put(folder+'/data.ts',helper);
  if(kind==='css')return put('src/base.css','h1{color:rgb(41,62,73)}');
  if(kind==='move'||kind==='mkdir'){
    if(kind==='move'){
      const tmp=join(dir,'staging');
      mkdirSync(join(tmp,'deep'),{recursive:true});
      writeFileSync(join(tmp,'deep/data.ts'),helper);
      renameSync(tmp,join(root,folder));
    }else{
      mkdirSync(join(root,folder));
      put(folder+'/data.ts',helper);
    }
    put(file,page('import {label} from "./lib'+n+(kind==='move'?'/deep':'')+'/data";','label'));
  }else if(kind==='package'||kind==='uncached'){
    const name=kind==='package'?'import clsx from "clsx";':'import {upperFirst as clsx} from "lodash-es";';
    put(file,page(name,'clsx("'+text+'")'));
  }else put(file,page('',JSON.stringify(text)));
}

async function verify(workspace,text){
  const response=await request(workspace,'build',{mode:'vite'});
  if(!response.ok)return {build:response.status,failure:(await response.text()).includes('UNRESOLVED_IMPORT')?'unresolved import':'build error'};
  const build=await response.json();
  const js=await Promise.all(build.changed.filter(p=>p.endsWith('.js')).map(p=>asset(build,p)));
  return {build:response.status,match:js.join('').includes(text)};
}

let server,browser;
try{
  const cache=JSON.parse(execFileSync(bin,['cache',app,'--vite','--json'],{encoding:'utf8',env})).path;
  server=spawn(bin,['serve',app,'--pool','--cache',cache],{env,stdio:['ignore','pipe','inherit']});
  const pool=JSON.parse((await once(server.stdout,'data',{signal:AbortSignal.timeout(12000)}))[0]);
  browser=await openChrome(dir,'h1');
  for(let n=1;n<=Number(count);n++){
    const start=performance.now();
    const w=await rpc(pool,'workspaces',{files:[file,'src/base.css'],editing});
    await browser.navigate(w.previewUrl);
    let origin=await browser.visible('Before'),text='Before',color,step=0,revision=0;
    const open=elapsed(start);
    for(const kind of steps){
      if(kind==='css')color='rgb(41, 62, 73)';
      else text='Action'+n+'Step'+(++step);
      const result=await measure(async t=>{
        change(w.directory,kind,n,text);
        const write=elapsed(t);
        const seen=await browser.visible(text,{color,timeout:3000});
        const visible=seen?elapsed(t):null;
        const p=await rpc(w,'preview',{});
        const reload=seen?seen!==origin:null;
        const saved=p.revision>revision&&p.revision===p.savedRevision&&!p.error;
        revision=p.revision;
        origin=seen;
        return {write,visible,reload,revision,saved};
      });
      if(kind===steps.at(-1)||!result.visible||!result.saved)Object.assign(result,await verify(w,text));
      console.log(JSON.stringify({framework:vue?'vue':'react',scenario,kind,n,editing,open,...result}));
      if(!result.visible||!result.saved||result.build&&!result.match){
        process.exitCode=1;
        break;
      }
    }
    await browser.blank();
    await request(pool,'DELETE workspaces/'+w.id);
  }
}finally{
  await browser?.close();
  if(server?.pid&&server.exitCode===null&&server.signalCode===null){
    const done=once(server,'exit');
    server.kill('SIGTERM');
    await done;
  }
  rmSync(dir,{recursive:true,force:true,maxRetries:4});
}
