import {dirname,join} from 'node:path';

// Both servers receive the same source bytes. Checks require a result that
// only appears after executing the helper and the new render expression.
export function change({file,label,name,source,logic,expression},i){
  const translated=name==='usememos/memos'?'currentUser ? accountLabel : t("common.sign-in-to-memos")':null;
  if(!source.includes(translated??label))throw Error('label missing in source');
  const next=label+' lp'+i+'!';
  const changes={};
  const component=logic&&/\.(vue|[jt]sx?)$/.test(file)&&name!=='doublespeakgames/adarkroom';
  let module=source;
  if(component){
    const imp="import {lineTotal} from './line-total.js';";
    changes[join(dirname(file),'line-total.js')]='export function lineTotal(count){return count>0 ? count*2 : 0}';
    if(file.endsWith('.vue')){
      const setup=/<script\b[^>]*\bsetup\b[^>]*>/;
      module=setup.test(source)?source.replace(setup,s=>s+imp):'<script setup>'+imp+'</script>'+source;
    }else module=imp+'\n'+source;
  }
  const calc=component?'(lineTotal('+(i+1)+') / 2 - 1)':'Math.floor('+i+'.9)';
  const code=JSON.stringify(label+' lp')+' + '+calc+' + "!"';
  let replacement=next;
  if(component||expression){
    if(file.endsWith('.vue'))replacement='{{ '+code+' }}';
    else if(source.includes("'"+label+"'")||source.includes('"'+label+'"')){
      const quote=source[source.indexOf(label)-1];
      replacement=quote+' + ('+code+') + '+quote;
    }else replacement='{'+code+'}';
  }
  if(translated)module=module.replace(translated,'('+translated+') + " lp" + '+calc+' + "!"');
  else module=module.replace(label,replacement);
  changes[file]=module;
  return {changes,next};
}
