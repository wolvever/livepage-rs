// Run after the last browser sample so a production build cannot warm the
// preview or inflate the preview resource reading.
import {execFileSync} from 'node:child_process';
import {mkdtempSync,rmSync,statSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';

export function archive(bin,app,workspace){
  const dir=mkdtempSync(join(tmpdir(),'lp-bundle-'));
  const zip=join(dir,'site.zip');
  const env={...process.env,LIVEPAGE_URL:workspace.url,LIVEPAGE_TOKEN:workspace.token};
  function write(){
    const start=performance.now();
    const result=JSON.parse(execFileSync(bin,['build','--zip',zip,'--json'],{cwd:app,env,stdio:'pipe',encoding:'utf8',timeout:310000}));
    const ms=+(performance.now()-start).toFixed(1);
    if(result.source!=='memory'||result.bytes!==statSync(zip).size)throw Error('missing workspace archive');
    execFileSync('unzip',['-tq',zip],{stdio:'pipe'});
    const files=execFileSync('unzip',['-Z1',zip],{encoding:'utf8'}).trim().split('\n');
    if(!files.includes('index.html')||files.some(p=>p==='__lp_value.js'||p.startsWith('/')))throw Error('invalid deployment tree');
    return {ms,bytes:result.bytes,files:files.length};
  }
  try{return {first:write(),repeat:write()}}
  catch(e){return {error:(e.stdout?.toString()||e.message).slice(-230)}}
  finally{rmSync(dir,{recursive:true,force:true})}
}
