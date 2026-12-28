import {react as r,vue as v} from './generate.mjs';
async function confirm(scope){
  await scope.locator('section[data-ready] button').click();
  await scope.locator('section[data-confirmed]').waitFor();
}
const fill=n=>scope=>scope.locator('input').fill(String(n));
export const cases=[
  r('Order desk','Express + React hydration + decimal pricing','Issue invoice','new Big(rows[1]).times(qty).toNumber()',28,{
    protocol:'express',imports:"import Big from 'big.js';import {hydrateRoot} from 'react-dom/client';import {fragment} from './service';",
    setup:`const [qty,setQty]=useState("1");const target=React.useRef();
      useEffect(()=>{const el=target.current;let active=true,root;
        fragment('react').then(html=>{
          if(!active)return;
          el.innerHTML=html;
          root=hydrateRoot(el,<button onClick={()=>el.dataset.confirmed="yes"}>Confirm price</button>);
          el.dataset.ready="yes"
        });
        return ()=>{active=false;queueMicrotask(()=>root?.unmount())}
      },[]);`,
    feature:'<section ref={target}/><input type="number" value={qty} onChange={e=>setQty(e.target.value)}/>',interact:async s=>{await confirm(s);await fill(7)(s)}}),
  v('Volunteer roster','Express + Vue hydration + CSV','Add volunteers','parse(csv.value).data.length+rows.length',5,{
    protocol:'express',imports:"import {parse} from 'papaparse';import {h,createSSRApp,onBeforeUnmount} from 'vue';import {fragment} from './service';",setup:'const csv=ref("Lee,West\\nKim,East")',
    script:`const target=ref();let app;
      onMounted(async()=>{
        const html=await fragment('vue'),el=target.value;
        if(!el)return;
        el.innerHTML=html;
        app=createSSRApp({render:()=>h('button',{onClick:()=>el.dataset.confirmed="yes"},'Confirm names')});
        app.mount(el);
        el.dataset.ready="yes"
      });
      onBeforeUnmount(()=>app?.unmount());`,
    feature:'<section ref="target"/><textarea v-model="csv"/>',interact:confirm}),
  r('Support requests','Fastify + Nano ID','Issue ticket','nanoid(12).length',12,{
    protocol:'fastify',imports:"import {nanoid} from 'nanoid';",feature:'<p>Generate a 12-character ticket</p>'}),
  v('Package audit','Fastify + YAML','Report missing','parse(manifest).required-rows.length',5,{
    protocol:'fastify',imports:"import {parse} from 'yaml';",setup:'const manifest="required: 8"',
    feature:'<pre>{{manifest}}</pre>'}),
  r('Seat reservations','Hono + optimistic UI','Confirm seats','selected.length*rows[0]',4,{
    protocol:'hono',setup:'const [selected,setSelected]=useState([]);',
    feature:'<div>{rows.map(n=><button key={n} onClick={()=>setSelected(list=>[...new Set([...list,n])])}>Seat {n}</button>)}</div>',
    interact:async s=>{await s.getByText('Seat 2').click();await s.getByText('Seat 4').click()}}),
  v('Receipts archive','Hono + SuperJSON','Archive days','parse(stringify(new Date(2020,0,15))).getDate()',15,{
    protocol:'hono',imports:"import {parse,stringify} from 'superjson';",feature:'<time>15 January 2020</time>'}),
  r('Auction room','WebSocket + numeric input','Place bid','Math.max(...rows)+Number(step)',13,{
    protocol:'socket',setup:'const [step,setStep]=useState("1");',
    feature:'<input value={step} onChange={e=>setStep(e.target.value)}/>',interact:fill(7)}),
  v('Team presence','WebSocket + computed ref','Count online','online.value',2,{
    protocol:'socket',imports:"import {computed} from 'vue';",setup:'const online=computed(()=>rows.value.filter(n=>n<5).length)',
    feature:'<p>Online {{online}}</p>'}),
  r('Error stream','SSE + grouping','Open incidents','rows.filter(x=>x>=level).length',2,{
    protocol:'sse',setup:'const [level,setLevel]=useState(2)',
    feature:'<select value={level} onChange={e=>setLevel(Number(e.target.value))}><option>2</option><option>4</option></select>',
    interact:s=>s.locator('select').selectOption('4')}),
  v('Air quality','SSE + SVG plot','Store peak','Math.max(...rows)*10',60,{
    protocol:'sse',feature:'<svg viewBox="0 0 40 10" width="100"><rect v-for="n in rows" :x="n*4" :height="n" width="3"/></svg>'}),
  r('Film ratings','GraphQL query and mutation','Rate film','Math.round(rows.reduce((a,b)=>a+b)/rows.length)',4,{
    protocol:'graphql',feature:'<table><tbody>{rows.map((v,i)=><tr key={i}><td>Film {i+1}</td><td>{v}</td></tr>)}</tbody></table>'}),
  v('Stock replenishment','GraphQL + reactive form','Restock','rows.reduce((n,v)=>n+Math.max(0,limit.value-v),0)',9,{
    protocol:'graphql',setup:'const limit=ref(4)',feature:'<input type="number" v-model.number="limit">',interact:fill(7)}),
  r('Parts database','SQLite + sorted records','Select median','rows.toSorted((a,b)=>a-b)[1]',4,{
    protocol:'sqlite',feature:'<details open><summary>Prices</summary>{rows.join(" / ")}</details>'}),
  v('Purchase journal','SQLite + checkboxes','Post order','selected.value.reduce((n,v)=>n+v,0)',8,{
    protocol:'sqlite',setup:'const selected=ref([])',
    feature:'<label v-for="n in rows"><input type="checkbox" :value="n" v-model="selected">{{n}}</label>',
    interact:async s=>{await s.locator('input').first().check();await s.locator('input').last().check()}}),
  r('Sensor files','Octet stream + typed arrays','Record checksum','new Uint8Array(rows).reduce((a,b)=>a^b)',0,{
    protocol:'binary',feature:'<pre>{rows.map(n=>n.toString(16)).join(" ")}</pre>'}),
  v('Signal strength','Binary stream + Canvas','Record sample','plot.value.getContext("2d").getImageData(0,0,1,1).data[0]',12,{
    protocol:'binary',setup:'const plot=ref();onMounted(()=>{const g=plot.value.getContext("2d");g.fillStyle="#0c2244";g.fillRect(0,0,80,12)})',
    feature:'<canvas width="80" height="12" ref="plot"/>'}),
  r('Shipping quote','URL-encoded form + reducer','Submit quote','rows[0]*weight',10,{
    protocol:'form',setup:'const [weight,setWeight]=React.useReducer((_,v)=>Number(v),1);',
    feature:'<input type="number" value={weight} onChange={e=>setWeight(e.target.value)}/>',interact:fill(5)}),
  v('Course signup','URL-encoded form + radio group','Enroll','course.value',6,{
    protocol:'form',setup:'const course=ref(2)',
    feature:'<label v-for="n in rows"><input name="course" type="radio" :value="n" v-model="course">Course {{n}}</label>',
    interact:s=>s.locator('input').last().check()}),
  r('Dispatch queue','Axios + priority bands','Dispatch priority','rows.find(n=>n>3)',4,{
    protocol:'axios',feature:'<dl>{rows.map(n=><dt key={n}>Priority {n}</dt>)}</dl>'}),
  v('Polling service','Axios + Vue watch','Record changes','changes.value',3,{
    protocol:'axios',imports:"import {watch} from 'vue';",setup:'const changes=ref(0);watch(rows,v=>changes.value=v.length)',
    feature:'<p>Updates {{changes}}</p>'})
];
