import {react as r,vue as v} from './generate.mjs';
const color='rgb(12, 34, 56)';
const theme='h1{color:#0c2238}';
export const cases=[
  r('Shift register','JSX','Total hours','rows.reduce((a,b)=>a+b)',12,{jsx:true}),
  v('Solar stations','SFC scoped CSS','Peak output','Math.max(...rows)',6,{style:'<style scoped>'+theme+'</style>',color}),
  r('Delivery zones','TSX + CSS modules','Charge by zone','rows[2]*3',18,{
    imports:"import css from './zone.module.css';",head:'className={css.label}',color,files:{'src/zone.module.css':'.label{color:#0c2238}'}}),
  v('Line efficiency','Vue CSS modules','Average output','rows.reduce((a,b)=>a+b)/rows.length',4,{
    head:':class="$style.line"',color,style:'<style module>.line{color:#0c2238}</style>'}),
  r('Exchange rates','JSON default import','Convert','rows[1]*rate.value',20,{
    imports:"import rate from './rate.json';",files:{'src/rate.json':'{"value":5}'}}),
  v('Tax rules','JSON named import','Apply tax','rows[0]+tax',9,{
    imports:"import {tax} from './tax.json';",files:{'src/tax.json':'{"tax":7}'}}),
  r('Reading queue','raw Markdown','Count words','doc.trim().split(" ").length',4,{
    imports:"import doc from './book.md?raw';",feature:'<article>{doc}</article>',files:{'src/book.md':'Crossing the northern ridge'}}),
  v('Icon inventory','SVG URL','Measure icon','(await fetch(icon).then(r=>r.text())).includes("circle")?rows[0]:0',2,{
    imports:"import icon from './icon.svg?url';",feature:'<img :src="icon" width="32">',files:{'src/icon.svg':'<svg xmlns="http://www.w3.org/2000/svg"><circle r="20"/></svg>'}}),
  r('Prize pool','Dynamic TS import','Split evenly','(await import("./split")).split(30,rows.length)',10,{
    files:{'src/split.ts':'export const split=(prize:number,count:number)=>prize/count'}}),
  v('Image presets','Eager glob','Count presets','Object.keys(import.meta.glob("./preset/*.ts",{eager:true})).length',2,{
    files:{'src/preset/day.ts':'export default 1','src/preset/night.ts':'export default 2'}}),
  r('Report library','Lazy glob','Run report','(await import.meta.glob("./reports/*.ts")["./reports/total.ts"]()).default(rows)',48,{
    files:{'src/reports/total.ts':'export default (a:number[])=>a.reduce((x,y)=>x*y)'}}),
  v('Basket discounts','Vite alias','Apply discount','sale(rows[2])',5,{
    config:"resolve:{alias:{'~tools':new URL('./src/tools',import.meta.url).pathname}}",
    imports:"import {sale} from '~tools/pricing';",files:{'src/tools/pricing.ts':'export const sale=n=>n-1'}}),
  r('Build quota','Vite define','Remaining slots','LIMIT-rows.length',14,{config:'define:{LIMIT:17}'}),
  v('Meal planner','SCSS variables','Portions','rows[1]*rows[2]',24,{
    style:'<style lang="scss">$tone:#0c2238;h1{color:$tone}</style>',color}),
  r('Room booking','Less nesting','Book nights','rows[2]-rows[0]',4,{
    imports:"import './booking.less';",files:{'src/booking.less':'@tone:#0c2238;main{h1{color:@tone}}'},color}),
  v('Media budget','CSS import','Scale reach','rows[0]**rows[1]',16,{
    imports:"import './theme.css';",css:'@import "./media.css";',files:{'src/media.css':theme},color}),
  r('Survey score','Worker module','Calculate score','new Promise(resolve=>{const w=new Worker(new URL("./average.ts",import.meta.url),{type:"module"});w.onmessage=e=>{resolve(e.data);w.terminate()};w.postMessage(rows)})',4,{
    files:{'src/average.ts':'onmessage=e=>postMessage(e.data.reduce((a,b)=>a+b)/e.data.length)'}}),
  v('Transit map','Public JSON asset','Read connections','(await fetch("/route.json").then(r=>r.json())).stops',8,{
    files:{'public/route.json':'{"stops":8}'}}),
  r('Badge printer','PostCSS transform','Print pairs','rows.length*2',6,{
    imports:"import './theme.css';",css:'h1{color:red}',color,files:{'postcss.config.mjs':"export default {plugins:[{postcssPlugin:'tone',Declaration(d){if(d.value==='red')d.value='#0c2238'}}]}"}}),
  v('Pricing console','Vite virtual module','Quote seats','price*rows[1]',32,{
    imports:"import price from 'virtual:price';",config:`plugins:[framework(),{name:'price',resolveId(id){if(id==='virtual:price')return '\\0price'},load(id){if(id==='\\0price')return 'export default 8'}}]`})
];
