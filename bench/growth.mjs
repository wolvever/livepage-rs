// Call once on a disposable copy. Every added module contributes to the
// visible checksum, so a skipped import cannot qualify as a fast preview.
import {mkdirSync,readFileSync,writeFileSync} from 'node:fs';
import {dirname,join} from 'node:path';

export function grow(entry,count){
  if(!Number.isSafeInteger(count)||count<0)throw Error('Expected a nonnegative module count');
  if(!count)return '';
  const source=readFileSync(entry,'utf8');
  if(!source.includes('</h3>'))throw Error('Expected a starter page with an h3');
  const dir=join(dirname(entry),'growth');
  mkdirSync(dir);
  const imports=[],calls=[];
  for(let n=1;n<=count;n++){
    const id='item'+n;
    writeFileSync(join(dir,id+'.ts'),`export default function ${id}(x:number){return x+${n}}\n`);
    imports.push(`import ${id} from "./growth/${id}";`);
    calls.push(id+'(input)');
  }
  const sum='['+calls.join(',')+'].reduce((a,b)=>a+b,0)';
  const prefix=imports.join('\n')+'\nconst input=Number(document.documentElement.dataset.input??0);\n';
  writeFileSync(entry,prefix+source.replace('</h3>',` · checksum {${sum}}</h3>`));
  return ' · checksum '+(count*(count+1)/2);
}
