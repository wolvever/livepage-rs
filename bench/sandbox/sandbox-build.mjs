// CLI timers start at spawn, finish on exit, and exclude output validation.
// Use fresh result directories so the benchmark never deletes a user's cache.
import {spawn,spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {request} from 'node:http';
import {once} from 'node:events';
import {closeSync,mkdtempSync,openSync,rmSync,statSync} from 'node:fs';
import {join} from 'node:path';
import {elapsed,measure} from './sandbox-metrics.mjs';

const pack=`
from pathlib import Path
from zipfile import ZipFile, ZIP_STORED
import sys
root=Path(sys.argv[1])
with ZipFile(sys.argv[2],"w",compression=ZIP_STORED) as z:
    for p in sorted(root.rglob("*")):
        if p.is_file(): z.write(p,p.relative_to(root))
`;
const verify=`
import sys,zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
    assert z.read("index.html") and z.testzip() is None
`;

export async function builds({binary,cache,app,dir,count,record,prebuilt}){
  const log=openSync(join(dir,'build.log'),'a');
  async function run(cmd,args,extra={}){
    const proc=spawn(cmd,args,{env:{...process.env,...extra},cwd:app,stdio:['ignore',log,log]});
    const [exit]=await once(proc,'exit');
    if(exit!==0)throw Error('Build command failed. See build.log');
  }
  async function live(target){
    await run(binary,['build',app,'--cache',cache,'--zip',join(target,'site.zip'),'--json'],
      {LIVEPAGE_CACHE_DIR:target});
  }
  try{
    let target;
    for(let n=1;n<=count;n++){
      target=mkdtempSync(join(dir,'export-'));
      const zip=join(target,'site.zip'),out=join(target,'dist');
      const result=await measure(async t=>{
        if(binary){await live(target);return}
        await run(process.execPath,[join(app,'node_modules/vite/bin/vite.js'),'build','--outDir',out]);
        const directoryMs=elapsed(t);
        await run('python3',['-c',pack,out,zip]);
        return {directoryMs};
      });
      await run('python3',['-c',verify,zip]);
      record({kind:prebuilt?'prebuilt':'build',n,...result,bytes:statSync(zip).size});
      if(n<count)rmSync(target,{recursive:true,force:true});
    }
    if(binary&&!prebuilt)for(let n=1;n<=count;n++){
      const result=await measure(()=>live(target));
      const zip=join(target,'site.zip');
      await run('python3',['-c',verify,zip]);
      record({kind:'repeat',n,...result,bytes:statSync(zip).size});
    }
  }finally{closeSync(log)}
}

// Measure a download on the same session and revision as the visible page.
export async function download(session,base,text,href){
  let bytes;
  const timing=await measure(async()=>{
    // Receive directly into the final buffer. Keep the full HTTP transfer
    // in the timer without additional copies of a large binary response.
    const req=href?request(href):request(session.url+'v2/build',{
      method:'POST',headers:{authorization:'Bearer '+session.token,'content-type':'application/json',accept:'application/zip'}
    });
    const reply=once(req,'response');
    req.end(href?undefined:JSON.stringify({base}));
    const [res]=await reply;
    if(res.statusCode!==200)throw Error('Build request failed '+res.statusCode);
    bytes=Buffer.allocUnsafe(Number(res.headers['content-length']));
    let offset=0;
    res.on('data',chunk=>{chunk.copy(bytes,offset);offset+=chunk.length});
    await once(res,'end');
    if(offset!==bytes.length)throw Error('Incomplete ZIP');
  });
  const check=spawnSync('python3',['-c',`
import io,sys,zipfile
with zipfile.ZipFile(io.BytesIO(sys.stdin.buffer.read())) as z:
    assert z.testzip() is None and z.read('index.html')
    assert any(sys.argv[1].encode() in z.read(n) for n in z.namelist() if n.endswith('.js'))
`,text],{input:bytes});
  if(check.status!==0)throw Error('Bad ZIP or missing production label');
  return {...timing,bytes:bytes.length,sha256:createHash('sha256').update(bytes).digest('hex')};
}
