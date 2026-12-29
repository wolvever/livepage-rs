import test from 'node:test';
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';

function run(args){
  const child=spawnSync(process.execPath,['--input-type=module','-e',String.raw`
    import {respond} from './scripts/worker-output.mjs';
    const site={'empty':'','🎨.js':'界\n"\0'.repeat(24000),'img.png':'AAEC'};
    process.stdout.write('build log');
    process.stdout.setDefaultEncoding('latin1');
    respond({site,retained:true,graph:false});
    respond({site:{small:'OK'}});
    respond({error:'next'});
  `,'test','--worker',...args],{timeout:5000});
  assert.equal(child.status,0,child.stderr?.toString());
  assert.equal(child.stderr.toString(),'build log');
  return child.stdout;
}

test('large Vite replies keep byte boundaries and leave the next JSON reply intact',()=>{
  const original=run([]).toString().trimEnd().split('\n').map(line=>JSON.parse(line));
  const plain=original[0].site;
  assert.equal(plain['🎨.js'],'界\n"\0'.repeat(24000));
  const bytes=run(['--site-bytes']);
  const start=bytes.indexOf(10)+1;
  const header=JSON.parse(bytes.subarray(0,start));
  assert.deepEqual(header,{retained:true,graph:false,
    siteBytes:Object.entries(plain).map(([name,text])=>[name,Buffer.byteLength(text)])});
  const data=Buffer.from(Object.values(plain).join(''));
  assert.equal(bytes.subarray(start,start+data.length).equals(data),true);
  assert.deepEqual(bytes.subarray(start+data.length).toString().trimEnd().split('\n').map(line=>JSON.parse(line)),original.slice(1));
});
