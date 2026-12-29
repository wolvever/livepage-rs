// The sandbox has a dedicated Linux cgroup v2. Count Chrome, the service,
// its children, and the test runner. Anonymous memory excludes file cache.
import {readFileSync} from 'node:fs';
const read=name=>readFileSync('/sys/fs/cgroup/'+name,'utf8');
const cpu=()=>Number(/^usage_usec (\d+)$/m.exec(read('cpu.stat'))[1]);
export const elapsed=t=>+(performance.now()-t).toFixed(2);

export async function measure(fn){
  let total=0,anonymous=0;
  function sample(){
    total=Math.max(total,Number(read('memory.current')));
    anonymous=Math.max(anonymous,Number(/^anon (\d+)$/m.exec(read('memory.stat'))[1]));
  }
  sample();
  const before=cpu(),timer=setInterval(sample,25),t=performance.now();
  try{
    const fields=await fn(t);
    const ms=elapsed(t),cpuMs=(cpu()-before)/1000;
    sample();
    return {ms,cpuMs,anonMiB:+(anonymous/1048576).toFixed(2),totalMiB:+(total/1048576).toFixed(2),...fields};
  }finally{clearInterval(timer)}
}
