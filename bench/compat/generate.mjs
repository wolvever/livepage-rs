// Each case specifies a real operation on a three-record response, a UI and
// an independent expected answer. All engines receive byte-identical inputs.
export function app(framework,title,tech,action,formula,expected,options={}){
  return {framework,title,tech,action,formula,expected,...options};
}
export const react=(...args)=>app('React',...args);
export const vue=(...args)=>app('Vue',...args);

export function generate(spec,api){
  const {title,framework,action,formula,imports='',setup='',feature='',head='',style='',files={},config='',extra='',css='',init='',wrap,script=''}=spec;
  const react=framework==='React';
  const ext=react?(spec.jsx?'jsx':'tsx'):'ts';
  const entry='src/main.'+ext;
  const file=react?'src/App.'+ext:'src/App.vue';
  const tags=react?'className':'class';
  const input=feature|| (react?
    '<ul>{rows.map((v,i)=><li key={i}>{v}</li>)}</ul>':
    '<ul><li v-for="(v,i) in rows" :key="i">{{ v }}</li></ul>');
  const view=`<main data-version="0">
    <h1 ${head}>${title}</h1>
    ${input}
    <button data-run ${react?'disabled={!rows.length} onClick={run}':':disabled="!rows.length" @click="run"'}>${action}</button>
    <output ${tags}="result">${react?'{receipt}':'{{ receipt }}'}</output>
  </main>`;
  const main=react?`import React from 'react';import {createRoot} from 'react-dom/client';
    import App from './App';${init}
    createRoot(document.getElementById('root')).render(${wrap??'<App/>'});`:
    `import {createApp} from 'vue';import App from './App.vue';${init}
    createApp(App)${wrap??''}.mount('#app');`;
  const common=`import {load,save} from './service';${imports}
    ${script}`;
  const calculate=`async function calculate(rows){return (${formula})}`;
  const component=react?`import React,{useState,useEffect} from 'react';${common}
    export default function App(){
      const [rows,setRows]=useState([]),[receipt,setReceipt]=useState('');
      useEffect(()=>{load().then(setRows)},[]);
      ${setup}
      ${calculate}
      async function run(){setReceipt(await save(Number(await calculate(rows))+0))}
      return (${view})
    }`:
    `<script setup lang="ts">
      import {ref,onMounted} from 'vue';${common}
      const rows=ref([]), receipt=ref('');
      onMounted(async()=>{rows.value=await load()});
      ${setup}
      ${calculate}
      async function run(){receipt.value=await save(Number(await calculate(rows.value))+0)}
    </script>
    <template>${view}</template>
    ${style}`;
  const adapter=react?'react':'vue';
  const plugins=config.startsWith('plugins:')?'':'plugins:[framework()],';
  return {...spec,api,entry,file,context:{viewport:{width:1280,height:800},...spec.context},
    next:component.replace('data-version="0"','data-version="1"').replace(')+0)',')+1)'),
    files:{
      'index.html':`<!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1">${extra}</head><body><div id="${react?'root':'app'}"></div><script type="module" src="/${entry}"></script></body></html>`,
      'vite.config.mjs':`import framework from '@vitejs/plugin-${adapter}';export default {${plugins}cacheDir:'.vite-case',${config}}`,
      [entry]:main,[file]:component,'src/service.ts':api.source,
      ...(css?{'src/theme.css':css}:{}),...files
    }};
}

export function secondEdit(app){
  const save=`save(Number(await calculate(${app.framework==='React'?'rows':'rows.value'}))+`;
  const next=app.next.replace('data-version="1"','data-version="2"').replace(save+'1)',save+'2)');
  if(!next.includes(save+'2)')||!next.includes('data-version="2"'))throw Error('Missing second edit target');
  return next;
}
