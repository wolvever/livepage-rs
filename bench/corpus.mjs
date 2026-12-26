import {createHash} from 'node:crypto';
import {readFileSync, readdirSync, readlinkSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';

export const projects=JSON.parse(readFileSync(new URL('./projects.json',import.meta.url)));
export const checkout=(dir,p)=>join(dir,p.repo,p.sha);

// Count regular file bytes once. Hash links as links, never follow them.
export function inventory(root,checksum=true) {
  const hash=checksum?createHash('sha256'):null;
  let files=0, bytes=0, links=0;
  function visit(dir) {
    const entries=readdirSync(join(root,dir),{withFileTypes:true});
    entries.sort((a,b)=>a.name<b.name?-1:a.name>b.name?1:0);
    for(const entry of entries) {
      const name=dir+entry.name;
      if(entry.isDirectory()) { visit(name+'/'); continue }
      assert(entry.isFile()||entry.isSymbolicLink(),name);
      const link=entry.isSymbolicLink();
      const path=join(root,name);
      const data=link?readlinkSync(path,{encoding:'buffer'}):readFileSync(path);
      if(link) links++;
      else { files++; bytes+=data.length }
      hash?.update(JSON.stringify([name,link,data.length])).update(data);
    }
  }
  visit('');
  return {files,bytes,links,tree:hash?.digest('hex')};
}

export function verify(root,p) {
  const actual=inventory(root);
  assert.equal(actual.tree,p.tree,p.repo+' differs from the pinned sources. Fetch a clean copy.');
  const app=join(root,p.root);
  assert(readFileSync(join(app,p.sample)).length,p.sample);
  if(p.stack!=='HTML') {
    const {scripts}=JSON.parse(readFileSync(join(app,'package.json')));
    for(const key of [p.dev,p.build]) assert(scripts[key],p.repo+' missing script '+key);
  }
  return actual;
}
