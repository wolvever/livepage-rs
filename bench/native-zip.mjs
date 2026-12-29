// Time a native deployment download from an active session. Requires unzip.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdirSync,mkdtempSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {request,rpc} from '../tests/http.mjs';

const bin=resolve(process.env.BIN??join(process.env.CARGO_TARGET_DIR??'target','release/livepage'));
const cwd=mkdtempSync(join(tmpdir(),'lp-native-zip-'));
const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_STORE:join(cwd,'.livepage/store')};
const cli=(...args)=>JSON.parse(execFileSync(bin,[...args,'--json'],{cwd,env,stdio:'pipe',timeout:60000}));
const media=Buffer.alloc(2<<20);
for(let i=0;i<media.length;i++)media[i]=(i*13+(i>>12))&255;
let running=false;
try{
  mkdirSync(join(cwd,'public'));
  writeFileSync(join(cwd,'public/media.mp4'),media);
  writeFileSync(join(cwd,'App.tsx'),'export default function App(){return <h1>Revision 1000</h1>}');
  cli('dev','-d','--entry','App.tsx');
  running=true;
  const session=JSON.parse(readFileSync(join(cwd,'.livepage/session.json')));
  const file=join(cwd,'out.zip');
  const extract=name=>execFileSync('unzip',['-p',file,name],{maxBuffer:4<<20});
  assert.equal((await rpc(session,'preview')).engine,'rust');
  for(let i=0;i<=20;i++){
    if(i){
      const edit=await rpc(session,'PATCH source',{path:'App.tsx',old:'Revision '+(999+i),new:'Revision '+(1000+i)});
      assert.equal(edit.savedRevision,i);
    }
    let first;
    const ms=[];
    for(let n=0;n<4;n++){
      const start=performance.now();
      const r=await request(session,'build',{base:i,baseUrl:'/app/'},{accept:'application/zip'});
      assert.equal(r.status,200);
      const data=Buffer.from(await r.arrayBuffer());
      ms.push(+(performance.now()-start).toFixed(2));
      if(first)assert(first.equals(data));
      else first=data;
    }
    writeFileSync(file,first);
    assert(extract('media.mp4').equals(media));
    assert(extract('index.html').includes('/app/assets/app-'));
    assert(extract('assets/app-*.js').includes('Revision '+(1000+i)));
    console.log(JSON.stringify({revision:i,bytes:first.length,ms}));
  }
}finally{
  try{if(running)cli('stop')}
  finally{rmSync(cwd,{recursive:true,force:true,maxRetries:4})}
}
