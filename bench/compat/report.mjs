// Convert the JSON lines from the five full runs into a deterministic CSV.
import {readFile} from 'node:fs/promises';
import assert from 'node:assert/strict';

const rows=[];
for(const path of process.argv.slice(2)){
  const data=await readFile(path,'utf8');
  rows.push(...data.trim().split('\n').map(line=>JSON.parse(line)));
}
rows.sort((a,b)=>a.round-b.round||a.id-b.id);
assert.equal(rows.length,100,'Expected five rounds of 20 cases');
assert.equal(new Set(rows.map(r=>r.title)).size,100,'Duplicate application');
const engines=['stock','rust','optimized'];
const timed=rows.some(row=>row.runs.some(r=>r.coldMs!=null));
const rebuilt=rows.some(row=>row.runs.some(r=>'rebuild' in r));
const second=rows.some(row=>row.runs.some(r=>'rebuildCpuMs' in r));
const resources=engine=>second?['reeditToExportMs','rebuildCpuMs','rebuildPeakMiB','rebuildChromeMiB',
  ...(engine==='stock'?[]:['rebuildServerMiB'])]:[];
const extra=rebuilt?['reedit','rebuild',...(!timed?['buildMs']:[]),'rebuildMs']:[];
const metrics=timed?['coldMs','launchMs','devMs','editMs','buildMs','cpuMs','peakMiB','chromeMiB']:[];
const local=['receiptMs','durableMs','serverMiB'];
const status=b=>b?'pass':'fail';
const quote=v=>'"'+String(v).replaceAll('"','""')+'"';
const csv=row=>console.log(row.map(quote).join(','));
csv(['round','case','application','ui','feature','backend','chrome',
  ...engines.flatMap(e=>['preview','edit','build','electron'].map(k=>e+'_'+k)),
  'rust_start','rust_end','optimized_prepared','optimized_start','optimized_end',
  ...engines.flatMap(e=>metrics.map(key=>e+'_'+key)),...(timed?[...['rust','optimized'].flatMap(e=>local.map(k=>e+'_'+k)),'optimized_prepareMs']:[]),
  ...engines.flatMap(e=>[...extra,...resources(e)].map(k=>e+'_'+k))]);
for(const [i,row] of rows.entries()){
  assert.equal(row.round,1+Math.floor(i/20));
  assert.equal(row.id,1+i%20);
  const runs=engines.map(engine=>{
    const run=row.runs.find(r=>r.engine===engine);
    assert.ok(run,'Missing '+engine+' in '+row.title);
    return run;
  });
  const [,rust,optimized]=runs;
  const checks=runs.flatMap(r=>[status(r.dev),status(r.edit),status(r.build),
    r.desktop===undefined?'':status(r.desktop)]);
  if(checks.includes('fail')||!optimized.cache||!optimized.prepared)process.exitCode=1;
  if(rust.start!=='rust'||rust.end!=='rust'||optimized.start!=='vite'||optimized.end!=='vite'){
    console.error(row.title+' switched engine: '+rust.start+' → '+rust.end+', '+optimized.start+' → '+optimized.end);
    process.exitCode=1;
  }
  const values=runs.flatMap(r=>metrics.map(k=>r[k]));
  if(timed){
    for(const r of runs){
      assert.ok(r.devMs>=r.launchMs && r.peakMiB>=r.chromeMiB,'Invalid phase or memory sample for '+row.title);
    }
    for(const r of [rust,optimized]){
      assert.equal(r.durableMs,Math.max(r.editMs,r.receiptMs),'Invalid durable edit for '+row.title);
      assert.ok(r.serverMiB<=r.peakMiB,'Invalid server footprint for '+row.title);
      values.push(...local.map(k=>r[k]));
    }
    values.push(optimized.prepareMs);
    assert.ok(values.every(n=>Number.isFinite(n)&&n>0),'Incomplete timing for '+row.title);
  }
  if(rebuilt){
    for(const r of runs){
      if(!r.reedit||!r.rebuild||![r.buildMs,r.rebuildMs].every(ms=>Number.isFinite(ms)&&ms>0)){
        console.error(row.title+' '+r.engine+' rebuild failed: '+(r.rebuildError??'missing check or timing'));
        process.exitCode=1;
      }
      const samples=resources(r.engine).map(k=>r[k]);
      if(second&&r.rebuild){
        assert.ok(samples.every(n=>Number.isFinite(n)&&n>0),'Incomplete rebuild sample for '+row.title);
        assert.ok(r.reeditToExportMs>=r.rebuildMs&&r.rebuildPeakMiB>=r.rebuildChromeMiB&&
          (r.engine==='stock'||r.rebuildPeakMiB>=r.rebuildServerMiB),'Invalid rebuild sample for '+row.title);
      }
      values.push(status(r.reedit),status(r.rebuild),...(!timed?[r.buildMs??'']:[]),r.rebuildMs??'',...samples);
    }
  }
  csv([row.round,row.id,row.title,row.framework,row.tech,row.protocol,row.chrome,...checks,
    rust.start??'',rust.end??'',Boolean(optimized.prepared),optimized.start??'',optimized.end??'',...values]);
}
