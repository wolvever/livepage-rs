// Aggregate complete runs. Do not average percentiles or count busy responses as saves.
import {readFileSync} from 'node:fs';
import assert from 'node:assert/strict';

const paths=process.argv.slice(2);
const groups=new Map();
for(const path of paths.length?paths:[new URL('./scale.jsonl',import.meta.url)]){
  for(const line of readFileSync(path,'utf8').trim().split('\n')){
    const row=JSON.parse(line);
    const key=[row.variant??'local',row.size,row.kind,row.parallel??'-'].join('\t');
    if(!groups.has(key))groups.set(key,[]);
    groups.get(key).push(row);
  }
}
const sum=a=>a.reduce((v,n)=>v+n,0);
const sorted=a=>a.sort((a,b)=>a-b);
const median=a=>(a[(a.length-1)>>1]+a[a.length>>1])/2;
console.log('version\tsize\tphase\tparallel\tsamples\tbusy\tmedian_ms\tp95_ms\tops/s\tcpu_ms/op\tMiB');
for(const [key,rows] of groups){
  const times=sorted(rows.flatMap(r=>r.times??(r.readyMs==null?[]:[r.readyMs])));
  const count=sum(rows.map(r=>r.count??0));
  const busy=sum(rows.map(r=>r.busy?.length??0));
  if(count)assert.equal(count,times.length);
  const rate=count?Math.round(count*1000/sum(rows.map(r=>r.ms))):'-';
  const cpu=count&&rows.every(r=>r.cpuMs!=null)?(sum(rows.map(r=>r.cpuMs))/count).toFixed(3):'-';
  const mib=median(sorted(rows.map(r=>r.mib??r.physicalMiB??r.rssMiB)));
  console.log([key,times.length,busy,times.length?median(times).toFixed(2):'-',
    times.length?times[Math.ceil(times.length*0.95)-1].toFixed(2):'-',rate,cpu,mib.toFixed(1)].join('\t'));
}
