import {react as r,vue as v} from './generate.mjs';
const context={viewport:{width:390,height:844},isMobile:true,hasTouch:true,deviceScaleFactor:2};
const tap=s=>s.locator('[data-tap]').tap();
const choose=s=>s.locator('input[type=file]').setInputFiles({name:'field.txt',mimeType:'text/plain',buffer:Buffer.from('trail')});
const geo={...context,permissions:['geolocation'],geolocation:{latitude:42,longitude:12}};
const register='(await navigator.serviceWorker.register("/sw.js")).unregister().then(ok=>Number(ok))';
const pwa={files:{'public/sw.js':'self.addEventListener("install",()=>self.skipWaiting())'}};
export const cases=[
  r('Trail marker','Geolocation','Mark latitude','new Promise((ok,fail)=>navigator.geolocation.getCurrentPosition(p=>ok(p.coords.latitude),fail))',42,{
    context:geo,feature:'<p>Save simulated trail coordinates</p>'}),
  v('Taxi pickup','Capacitor web runtime','Find driver','Capacitor.getPlatform()==="web"?rows[0]:0',2,{
    imports:"import {Capacitor} from '@capacitor/core';",feature:'<p>Pickup via {{Capacitor.getPlatform()}}</p>'}),
  r('Transit pass','React Native Web','Validate rides','Number(document.querySelector("[data-testid=pass]").textContent)',6,{
    imports:"import {View, Text} from 'react-native-web';",feature:'<View><Text testID="pass">{rows[2]}</Text></View>'}),
  v('Drink tracker','Touch events','Log glasses','glasses.value',2,{
    setup:'const glasses=ref(0);',feature:'<button data-tap @touchstart.prevent="glasses++">Drink {{glasses}}</button>',
    interact:async s=>{const button=s.locator('[data-tap]');if(await button.innerText()==='Drink 0'){await tap(s);await tap(s)}}}),
  r('Parcel scanner','File upload + Blob','Record label','(await file.text()).length',5,{
    setup:'const [file,setFile]=useState(null)',feature:'<input type="file" capture="environment" onChange={e=>setFile(e.target.files[0])}/>',interact:choose}),
  v('Route import','FileReader','Import segments','new Promise(ok=>{const reader=new FileReader();reader.onload=()=>ok(reader.result.length);reader.readAsText(upload.value.files[0])})',5,{
    setup:'const upload=ref()',feature:'<input type="file" ref="upload">',interact:choose}),
  r('Grocery basket','IndexedDB via Dexie','Store total','db.items.put({id:1,n:rows.reduce((a,b)=>a+b)}).then(()=>db.items.get(1)).then(item=>item.n)',12,{
    imports:"import Dexie from 'dexie';",script:"const db=new Dexie('grocery');db.version(1).stores({items:'id'});",
    feature:'<ol>{rows.map(n=><li key={n}>{n} units</li>)}</ol>'}),
  v('Saved locations','idb-keyval','Pin stop','set("station",rows[1]).then(()=>get("station"))',4,{
    imports:"import {set,get} from 'idb-keyval';",feature:'<p>Station {{ rows[1] }}</p>'}),
  r('Field inspection','Service worker registration','Check offline support',register,1,{
    ...pwa,feature:'<p>Check worker lifecycle</p>'}),
  v('Emergency contacts','Cache Storage','Back up contacts','caches.open("contacts").then(async c=>{await c.put("/contacts",new Response(JSON.stringify(rows)));return (await (await c.match("/contacts")).json()).length})',3,{
    feature:'<aside v-for="n in rows">Contact {{n}}</aside>'}),
  r('Room controls','Pointer input','Set temperature','degrees',23,{
    setup:'const [degrees,set]=useState(18)',feature:'<button data-tap onPointerDown={e=>set(e.pointerType==="touch"?23:0)}>Warm room</button>',interact:tap}),
  v('Weather tile','Media queries','Save layout width','document.documentElement.clientWidth',390,{
    imports:"import './theme.css';",css:'@media (max-width:420px){h1{color:#0c2238}}',color:'rgb(12, 34, 56)',feature:'<b>Compact forecast</b>'}),
  r('Guided breathing','CSS animation + reduced motion','Check motion preference','matchMedia("(prefers-reduced-motion: reduce)").matches?1:0',1,{
    context:{...context,reducedMotion:'reduce'},imports:"import './theme.css';",css:'@keyframes breath{to{opacity:0.4}}@media (prefers-reduced-motion:no-preference){h1{animation:breath 2s infinite}}',feature:'<p>Breathe in</p>'}),
  v('Language selector','Mobile locale','Select language','navigator.language.startsWith("fr")?33:0',33,{
    context:{...context,locale:'fr-FR'},setup:'const language=navigator.language;',feature:'<p>{{ language }}</p>'}),
  r('Night reader','Dark mode','Record theme','matchMedia("(prefers-color-scheme:dark)").matches?1:0',1,{
    context:{...context,colorScheme:'dark'},feature:'<article>Night mode</article>'}),
  v('Travel cash','Numeric keypad','Convert amount','Number(amount.value)*rows[1]',100,{
    setup:'const amount=ref("")',feature:'<input inputmode="decimal" v-model="amount">',interact:s=>s.locator('input').fill('25')}),
  r('Boarding reminder','Session storage','Keep boarding time','Number(sessionStorage.getItem("time"))',1230,{
    feature:'<button data-tap onClick={()=>sessionStorage.setItem("time","1230")}>12:30</button>',interact:tap}),
  v('Gym laps','Device touch capability','Start lap','navigator.maxTouchPoints>0?rows.length:0',3,{
    feature:'<progress max="10" :value="rows.length"/>'}),
  r('Audio memo','Web Audio offline rendering','Measure frames','new OfflineAudioContext(1,256,8000).startRendering().then(b=>b.length)',256,{
    feature:'<p>Render a silent test buffer</p>'}),
  v('Pharmacy pickup','Vue Teleport + touch','Confirm pickup','code.value',6,{
    setup:'const code=ref(0);',feature:'<Teleport to="body"><button data-tap @click="code=6">Locker 6</button></Teleport>',interact:tap})
].map(spec=>({context,...spec}));
