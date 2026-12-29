import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtemp,rm,symlink,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {setTimeout as wait} from 'node:timers/promises';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

test('a prepared export works without a second compiler slot',async t=>{
  const root=await mkdtemp(join(tmpdir(),'lp-built-'));
  const env={...process.env,LIVEPAGE_BROWSER_WARM:'0',LIVEPAGE_MAX_FRAMEWORKS:'1'};
  const run=(...args)=>JSON.parse(execFileSync(bin,[...args,'--json'],{cwd:root,env,encoding:'utf8'}));
  t.after(()=>rm(root,{recursive:true,force:true,maxRetries:4}));
  await symlink(resolve('node_modules'),join(root,'node_modules'),'junction');
  await writeFile(join(root,'package.json'),'{"type":"module","scripts":{"dev":"vite"}}');
  await writeFile(join(root,'package-lock.json'),'{}');
  await writeFile(join(root,'index.html'),'<h1></h1><script type="module" src="/main.ts"></script>');
  await writeFile(join(root,'main.ts'),"document.querySelector('h1').textContent='Ready'");
  assert.equal(run('cache','--build').build,true);
  run('dev','--vite','--build','-d');
  try{
    assert.equal(run('preview','--sandbox','h1','--expect','Ready','--wait','5000').ok,true);
    const deadline=Date.now()+5000;
    while(!run('preview').buildReady&&Date.now()<deadline)await wait(100);
    assert.equal(run('preview').buildReady,true);
  }finally{run('stop')}
});
