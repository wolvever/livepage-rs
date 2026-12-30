import {test} from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync,spawnSync} from 'node:child_process';
import {mkdirSync,mkdtempSync,readFileSync,renameSync,symlinkSync,writeFileSync} from 'node:fs';
import {rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {setTimeout as wait} from 'node:timers/promises';
import {join,resolve} from 'node:path';
import {asset,request,rpc} from './http.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');

test('direct imports from new directories reach the saved preview and Vite build',async t=>{
  const dir=mkdtempSync(join(tmpdir(),'lp-dir-'));
  const app=join(dir,'app');
  const env={...process.env,LIVEPAGE_VITE_WARM:'0',LIVEPAGE_BROWSER_WARM:'0'};
  delete env.LIVEPAGE_STORE;
  const options={cwd:app,env,encoding:'utf8',stdio:'pipe',timeout:30000};
  const run=(...args)=>JSON.parse(execFileSync(bin,[...args,'--json'],options));
  mkdirSync(join(app,'src'),{recursive:true});
  t.after(async()=>{
    spawnSync(bin,['stop'],options);
    await rm(dir,{recursive:true,force:true,maxRetries:5});
  });
  const put=(path,text)=>writeFileSync(join(app,path),text);
  symlinkSync(resolve('node_modules'),join(app,'node_modules'));
  put('package.json','{"type":"module"}');
  put('package-lock.json','{}');
  put('index.html','<div id="root"></div><script type="module" src="/src/main.tsx"></script>');
  put('src/main.tsx',"import {createRoot} from 'react-dom/client';import Page from './Page';createRoot(document.getElementById('root')).render(<Page/>);");
  put('src/Page.tsx','export default function Page(){return <h1>Before</h1>}');
  run('cache','--vite');
  run('dev','--vite','-d');
  assert.equal(run('preview','--sandbox','h1','--expect','Before','--wait','4000').text,'Before');
  const session=JSON.parse(readFileSync(join(app,'.livepage/session.json'),'utf8'));
  const check=async expect=>{
    // An inspection can overlap a newer revision or finish before FULL sync.
    const deadline=Date.now()+4000;
    let view;
    do {
      const response=await request(session,'preview',{sandbox:true,selector:'h1',expect,waitMs:500});
      view=await response.json();
      if(view.code==='stale_revision')continue;
      assert.ok(response.ok,view.error);
      if(view.text===expect && view.savedRevision===view.revision)return view.revision;
    } while(Date.now()<deadline);
    assert.fail(`Expected saved preview "${expect}", got "${view.text}" at r${view.revision} (saved r${view.savedRevision}). ${view.error??''} ${view.issues??''}`);
  };

  // Do not wait between writes or use --after to tell the watcher which files changed.
  mkdirSync(join(app,'src/lib'));
  put('src/lib/title.ts',"export const title:string='CreatedHelper'");
  put('src/Page.tsx',"import {title} from './lib/title';export default function Page(){return <h1>{title}</h1>}");
  const first=await check('CreatedHelper');
  assert.ok(first>0);

  // A directory moved in with its contents has no individual file create events.
  mkdirSync(join(dir,'staged/nested'),{recursive:true});
  writeFileSync(join(dir,'staged/nested/value.ts'),"export const suffix='MovedHelper'");
  renameSync(join(dir,'staged'),join(app,'src/features'));
  put('src/Page.tsx',"import {title} from './lib/title';import {suffix} from './features/nested/value';export default function Page(){return <h1>{title} {suffix}</h1>}");
  const next=await check('CreatedHelper MovedHelper');
  assert.ok(next>first);
  const build=await rpc(session,'build',{mode:'vite'});
  const js=await Promise.all(build.changed.filter(name=>name.endsWith('.js')).map(name=>asset(build,name)));
  assert.match(js.join(''),/CreatedHelper/);
  assert.match(js.join(''),/MovedHelper/);

  // Let the importer fail first. Only the missing source should need a write.
  put('src/Page.tsx',"import {message} from './late/value';export default function Page(){return <h1>{message}</h1>}");
  const deadline=Date.now()+4000;
  while((await rpc(session,'preview',{})).revision===next && Date.now()<deadline)await wait(10);
  const failed=await request(session,'build',{mode:'vite'});
  assert.equal(failed.status,409);
  assert.match(await failed.text(),/late\/value/);
  mkdirSync(join(app,'src/late'));
  put('src/late/value.ts',"export const message='RecoveredHelper'");
  assert.ok(await check('RecoveredHelper')>next);
  const restored=await rpc(session,'build',{mode:'vite'});
  const output=await Promise.all(restored.changed.filter(path=>path.endsWith('.js')).map(path=>asset(restored,path)));
  assert.match(output.join(''),/RecoveredHelper/);
});
