import {react as r,vue as v} from './generate.mjs';

export const cases=[
  r('Command palette','Keyboard shortcuts','Run command','command',8,{
    setup:'const [command,set]=useState(0);',feature:'<input placeholder="Alt+K" onKeyDown={e=>e.altKey&&e.code==="KeyK"&&set(8)}/>',
    interact:s=>s.locator('input').press('Alt+k')}),
  v('Window manager','Tauri API web fallback','Count panels','isTauri()?0:rows.length',3,{
    imports:"import {isTauri} from '@tauri-apps/api/core';",feature:'<aside>{{isTauri()?"Tauri":"Web"}} panels</aside>'}),
  r('Dialog editor','React DOM portal','Confirm dialog','Number(document.querySelector("dialog").dataset.number)',12,{
    imports:"import {createPortal} from 'react-dom';",feature:'{createPortal(<dialog data-number="12">Preview</dialog>,document.body)}'}),
  v('Project tree','Vue recursive component','Count files','document.querySelectorAll("li").length',3,{
    imports:"import Tree from './Tree.vue';",feature:'<Tree :items="rows"/>',
    files:{'src/Tree.vue':'<script setup>defineProps(["items"])</script><template><ol v-if="items.length"><li>{{items[0]}}<Tree :items="items.slice(1)"/></li></ol></template>'}}),
  r('Metrics studio','Chart.js','Record series','chart.current.data.datasets[0].data.length',3,{
    imports:"import Chart from 'chart.js/auto';",feature:'<canvas ref={canvas} width="120" height="60"/>',
    setup:`const chart=React.useRef(),canvas=React.useRef();React.useLayoutEffect(()=>{
      chart.current=new Chart(canvas.current,{type:'bar',data:{labels:['a','b','c'],datasets:[{data:rows}]},options:{animation:false,responsive:false}});
      return ()=>chart.current.destroy()
    },[rows]);`}),
  v('Codec monitor','WebAssembly ?init','Validate module','(await init()) instanceof WebAssembly.Instance?1:0',1,{
    imports:"import init from './codec.wasm?init';",feature:'<pre>WASM loader</pre>',files:{'src/codec.wasm':Buffer.from([0,97,115,109,1,0,0,0])}}),
  r('CAD estimates','Vite transform hook','Price drawing','rows[0]*Number("UNIT_PRICE")',26,{
    config:`plugins:[framework(),{name:'unit-price',transform(code,id){if(id.endsWith('App.tsx'))return code.replace('UNIT_PRICE','13')}}]`,
    feature:'<p>Price per drawing</p>'}),
  v('Log indexing','Worker import','Index logs','new Promise(ok=>{const w=new Indexer();w.onmessage=e=>{ok(e.data);w.terminate()};w.postMessage([...rows])})',3,{
    imports:"import Indexer from './indexer.ts?worker';",files:{'src/indexer.ts':'onmessage=e=>postMessage(e.data.length)'}}),
  r('Icon catalogue','Lucide React','Count icons','document.querySelectorAll("svg").length',2,{
    imports:"import {Pencil,Code} from 'lucide-react';",feature:'<div><Pencil/><Code/></div>'}),
  v('Menu positioner','Floating UI','Save alignment','(await computePosition(anchor.value,menu.value)).placement==="bottom"?1:0',1,{
    imports:"import {computePosition} from '@floating-ui/dom';",setup:'const anchor=ref(),menu=ref()',feature:'<span ref="anchor">Menu</span><aside ref="menu">Open</aside>'}),
  r('Custom controls','Lit element','Measure gauge','Number(document.querySelector("rate-meter").shadowRoot.querySelector("b").textContent)',18,{
    imports:"import {LitElement,html} from 'lit';",script:'if(!customElements.get("rate-meter"))customElements.define("rate-meter",class extends LitElement{render(){return html\`<b>18</b>\`}})',
    feature:'<rate-meter></rate-meter>'}),
  v('Spreadsheet view','Vue slot table','Sum selected cells','Array.from(document.querySelectorAll("td")).reduce((n,x)=>n+Number(x.textContent),0)',12,{
    imports:"import Sheet from './Sheet.vue';",feature:'<Sheet :cells="rows"><template #default="{value}">{{value}}</template></Sheet>',
    files:{'src/Sheet.vue':'<script setup>defineProps(["cells"])</script><template><table><tbody><tr><td v-for="c in cells"><slot :value="c"/></td></tr></tbody></table></template>'}}),
  r('Backup console','Origin private file system','Write restore point','(await (await navigator.storage.getDirectory()).getFileHandle("checkpoint",{create:true})).name.length',10,{
    feature:'<p>Local restore point</p>'}),
  v('Notification center','Mitt event bus','Dispatch notification','dispatch(rows)',3,{
    imports:"import mitt from 'mitt';",setup:"const bus=mitt();const count=ref(0);bus.on('notice',n=>count.value=n);function dispatch(rows){bus.emit('notice',rows.length);return count.value}",
    feature:'<strong>Queued {{count}}</strong>'}),
  r('Stylesheet inspector','CSS inline query','Inspect rules','css.includes("coral")?1:0',1,{
    imports:"import css from './preview.css?inline';",files:{'src/preview.css':'.preview{color:coral}'},feature:'<code>{css}</code>'}),
  v('Workspace navigator','Vue Router web history','Record route','current.path==="/"?1:0',1,{
    init:"import {createRouter,createWebHistory} from 'vue-router';const router=createRouter({history:createWebHistory(),routes:[{path:'/',component:App}]});",
    wrap:'.use(router)',imports:"import {useRoute} from 'vue-router';",setup:'const current=useRoute();',feature:'<nav>{{current.path}}</nav>'}),
  r('Data dictionary','TS path mapping','Validate fields','validate(rows)',3,{
    imports:"import {validate} from '@/rules';",config:"resolve:{tsconfigPaths:true}",
    files:{'src/rules.ts':'export const validate=(a:number[])=>a.filter(Number.isInteger).length','tsconfig.json':'{"compilerOptions":{"paths":{"@/*":["./src/*"]}}}'}}),
  v('Image batch tool','Vite asset URL','Read sprite','(await fetch(new URL("./sprite.svg",import.meta.url)).then(r=>r.text())).includes("rect")?1:0',1,{
    files:{'src/sprite.svg':'<svg xmlns="http://www.w3.org/2000/svg"><rect width="1" height="1"/></svg>'}}),
  r('Panel designer','Tailwind + PostCSS','Capture grid','parseInt(getComputedStyle(document.querySelector("h1")).paddingLeft)',16,{
    imports:"import './theme.css';",css:'@tailwind utilities;',head:'className="pl-4"',
    files:{'postcss.config.mjs':"import tailwind from 'tailwindcss';export default {plugins:[tailwind({content:['./src/App.tsx']})]}"}}),
  v('Meeting minutes','Vue async component','Mark attendees','document.querySelectorAll("address").length',3,{
    imports:"import {defineAsyncComponent} from 'vue';",setup:'const Team=defineAsyncComponent(()=>import("./Team.vue"));',
    feature:'<Team :people="rows"/>',files:{'src/Team.vue':'<script setup>defineProps(["people"])</script><template><address v-for="n in people">{{n}}</address></template>'},
    interact:s=>s.locator('address').nth(2).waitFor()})
];
