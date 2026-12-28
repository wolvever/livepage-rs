// Repeatable background pressure. Keep these workers outside the measured
// process trees. Limit disk traffic to one 64 KiB sync every 20 ms.
import {spawn} from 'node:child_process';
import {once} from 'node:events';
import {closeSync,fsyncSync,mkdtempSync,openSync,rmSync,writeSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {Worker,isMainThread,parentPort,workerData} from 'node:worker_threads';

if(isMainThread){
  const [cmd,...args]=process.argv.slice(2);
  if(!cmd)throw Error('node bench/load.mjs COMMAND [ARGS...]');
  const stop=new Int32Array(new SharedArrayBuffer(4));
  const dir=mkdtempSync(join(tmpdir(),'lp-pressure-'));
  const workers=['cpu','cpu','disk'].map(kind=>new Worker(new URL(import.meta.url),{workerData:{kind,dir,stop}}));
  const exits=workers.map(worker=>once(worker,'exit'));
  try{
    await Promise.all(workers.map(worker=>once(worker,'message')));
    const child=spawn(cmd,args,{stdio:'inherit'});
    const [code]=await Promise.race([once(child,'exit'),...exits]);
    process.exitCode=code??1;
  }finally{
    Atomics.store(stop,0,1);
    Atomics.notify(stop,0);
    await Promise.allSettled(exits);
    rmSync(dir,{recursive:true,force:true});
  }
}else{
  const {kind,dir,stop}=workerData;
  if(kind==='cpu'){
    parentPort.postMessage('ready');
    while(!Atomics.load(stop,0)){}
  }else{
    const fd=openSync(join(dir,'pressure'),'wx');
    const block=Buffer.alloc(65536,1);
    let i=0;
    parentPort.postMessage('ready');
    while(!Atomics.load(stop,0)){
      writeSync(fd,block,0,block.length,(i++%128)*block.length);
      fsyncSync(fd);
      Atomics.wait(stop,0,0,20);
    }
    closeSync(fd);
    console.error('load: 2 CPU workers and %d synced writes',i);
  }
}
