// A foreground dev session registers asynchronously. Polling includes
// discovery overhead, so this is an upper bound on the first checkpoint.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {join} from 'node:path';
import {setTimeout as delay} from 'node:timers/promises';

export async function checkpoint(cwd){
  const signal=AbortSignal.timeout(10000);
  let session;
  for(;;){
    signal.throwIfAborted();
    if(!session)session=await readFile(join(cwd,'.livepage/session.json'),'utf8').then(JSON.parse,e=>{
      if(e.code!=='ENOENT')throw e;
    });
    if(session){
      const response=await fetch(session.url+'v2/preview',{method:'POST',body:'{}',headers:{authorization:'Bearer '+session.token,'content-type':'application/json'},signal});
      assert.equal(response.status,200);
      const state=await response.json();
      assert.equal(state.error,null);
      if(state.savedRevision>0&&state.savedRevision===state.revision)return state.savedRevision;
    }
    await delay(3);
  }
}
