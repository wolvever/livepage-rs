import {execFileSync} from 'node:child_process';
import assert from 'node:assert/strict';

export function memory(...roots) {
  try {
    return sample(roots);
  } catch (e) {
    // A build helper can exit between ps and proc_pid_rusage.
    if (!e.stderr?.toString().includes('ProcessLookupError')) throw e;
    return sample(roots);
  }
}

export function physical(...ids) {
  if (process.platform === 'darwin')
    return Number(execFileSync('python3', [new URL('footprint.py',import.meta.url).pathname,...ids], {stdio:'pipe'}));
}

function sample(roots) {
  const table = execFileSync('ps',['-axo','pid=,ppid=,rss=,time='],{encoding:'utf8'})
    .trim().split('\n').map(row => row.trim().split(/\s+/));
  return roots.map(parent => {
    const ids = new Set([String(parent)]);
    let n;
    do {
      n=ids.size;
      for(const [id,ppid] of table) if(ids.has(ppid)) ids.add(id);
    } while(n !== ids.size);
    let rss=0,cpu=0;
    for(const [id,,kb,time] of table) if(ids.has(id)){
      rss+=Number(kb);
      cpu+=time.split(':').reduce((sum,v)=>sum*60+Number(v),0);
    }
    assert(rss>0);
    const stats=process.platform==='darwin'
      ? JSON.parse(execFileSync('python3',[new URL('footprint.py',import.meta.url).pathname,'--account',...ids],{stdio:'pipe'}))
      : {cpuMs:Math.round(cpu*1000)};
    return {n,rssMiB:Math.round(rss/1024),...stats};
  });
}
