// Check production content separately so clean builds do not warm timed runs.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {fileURLToPath} from 'node:url';
import {generate,secondEdit} from './generate.mjs';
import {backend} from './backend.mjs';

const round=Number(process.argv[2]);
if(!Number.isInteger(round)||round<1||round>5)throw Error('Expected round 1 to 5');
const {cases}=await import(`./round${round}.mjs`);
process.chdir(fileURLToPath(new URL('.',import.meta.url)));
const project={'package.json':await readFile('package.json','utf8'),'package-lock.json':await readFile('package-lock.json','utf8')};
for(const [i,spec] of cases.entries()){
  const {buildSite,closeBuilder,advanceSite,canAdvance}=await import(`../../scripts/site.mjs?case=${i}`);
  const api=await backend(spec.protocol);
  try{
    const app=generate(spec,api);
    const sources=[app.next,secondEdit(app)].map(code=>({...project,...app.files,[app.file]:code}));
    const restart=Symbol();
    const delta={[app.file]:sources[1][app.file]};
    const build=(files,incremental)=>buildSite(files,'./',false,[],false,'app',restart,incremental);
    const first=await build(sources[0],false);
    await advanceSite('app',delta);
    const exports=[first,await build(delta,true)];
    const engine=canAdvance()?'graph':'builder';
    await closeBuilder();
    for(const [revision,files] of sources.entries()){
      const clean=await buildSite(files);
      const actual=exports[revision];
      assert.deepEqual(Object.keys(actual).sort(),Object.keys(clean).sort(),app.title);
      for(const name of Object.keys(clean))
        assert.ok(actual[name]===clean[name],app.title+' revision '+(revision+1)+' differs in '+name);
    }
    console.log(round,i+1,engine,app.title);
  }finally{
    await closeBuilder();
    await api.close();
  }
}
