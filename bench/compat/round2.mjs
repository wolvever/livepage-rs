import {react as r,vue as v} from './generate.mjs';
export const cases=[
  r('Warehouse pick list','Zustand','Reserve stock','stock.getState().reserve(rows)',11,{
    imports:"import {createStore} from 'zustand/vanilla';",
    script:'const stock=createStore(()=>({reserve:lines=>lines.reduce((a,b)=>a+b)-1}))',
    feature:'<ol>{rows.map(n=><li key={n}>Bin {n} · available</li>)}</ol>'}),
  v('Rent ledger','Pinia','Post rent','ledger.charge(rows)',240,{
    init:"import {createPinia} from 'pinia';",wrap:'.use(createPinia())',
    imports:"import {defineStore} from 'pinia';",
    setup:"const ledger=defineStore('rent',{state:()=>({rate:20}),actions:{charge(lines){return this.rate*lines.reduce((a,b)=>a+b)}}})()",
    feature:'<p>Unit rent {{ ledger.rate }}</p>'}),
  r('Credit wallet','Redux Toolkit + React Redux','Deposit','balance+rows[0]',42,{
    init:"import {configureStore} from '@reduxjs/toolkit';import {Provider} from 'react-redux';const bank=configureStore({reducer:()=>40});",
    wrap:'<Provider store={bank}><App/></Provider>',imports:"import {useSelector} from 'react-redux';",
    setup:'const balance=useSelector(n=>n);',feature:'<strong>Balance {balance}</strong>'}),
  v('Album explorer','Vue Router','Bookmark track','Number(route.params.track)+rows[0]',9,{
    init:"import {createRouter,createMemoryHistory} from 'vue-router';const router=createRouter({history:createMemoryHistory(),routes:[{path:'/:track?',component:App}]});",
    wrap:'.use(router)',imports:"import {useRoute,useRouter} from 'vue-router';",setup:"const route=useRoute();const router=useRouter();onMounted(()=>router.replace('/7'));",
    feature:'<h2>Track {{route.params.track}}</h2>'}),
  r('Hotel search','React Router','Save stay','Number(params.get("nights"))*rows[1]',12,{
    init:"import {MemoryRouter} from 'react-router-dom';",wrap:'<MemoryRouter initialEntries={["/?nights=3"]}><App/></MemoryRouter>',
    imports:"import {useSearchParams} from 'react-router-dom';",setup:'const [params]=useSearchParams()',
    feature:'<p>Stay {params.get("nights")} nights</p>'}),
  v('Transit departures','TanStack Vue Query','Cache departure','(await query.fetchQuery({queryKey:["bus"],queryFn:load}))[2]',6,{
    init:"import {VueQueryPlugin} from '@tanstack/vue-query';",wrap:'.use(VueQueryPlugin)',
    imports:"import {useQueryClient} from '@tanstack/vue-query';",setup:'const query=useQueryClient()',
    feature:'<ol><li v-for="n in rows">Bus in {{n}} minutes</li></ol>'}),
  r('Stock alerts','TanStack React Query','Check price','(await client.fetchQuery({queryKey:["price"],queryFn:load}))[1]*10',40,{
    init:"import {QueryClient,QueryClientProvider} from '@tanstack/react-query';const client=new QueryClient();",
    wrap:'<QueryClientProvider client={client}><App/></QueryClientProvider>',
    imports:"import {useQueryClient} from '@tanstack/react-query';",setup:'const client=useQueryClient()',
    feature:'<label>Alert threshold <input defaultValue="40" type="number"/></label>'}),
  v('Bilingual flashcards','Vue I18n','Score translation','t("word").length',5,{
    init:"import {createI18n} from 'vue-i18n';const i18n=createI18n({legacy:false,locale:'fr',messages:{fr:{word:'livre'}}});",wrap:'.use(i18n)',
    imports:"import {useI18n} from 'vue-i18n';",setup:'const {t}=useI18n()',feature:'<article>Book · {{ t("word") }}</article>'}),
  r('Event registration','React Hook Form + Zod','Validate group','z.coerce.number().int().positive().parse(getValues("people"))',9,{
    imports:"import {useForm} from 'react-hook-form';import {z} from 'zod';",setup:'const {register,getValues}=useForm()',
    feature:'<label>People <input {...register("people")}/></label>',
    interact:scope=>scope.locator('input').fill('9')}),
  v('Project planner','VueUse storage','Save sprint','days.value*rows[0]',14,{
    imports:"import {useStorage} from '@vueuse/core';",setup:'const days=useStorage("sprint",7)',
    feature:'<input type="number" v-model.number="days">'}),
  r('Time sheet','date-fns','Bill days','differenceInCalendarDays(new Date(2025,0,12),new Date(2025,0,2))',10,{
    imports:"import {differenceInCalendarDays} from 'date-fns';",feature:'<time>Jan 2 – Jan 12</time>'}),
  v('Countdown board','Day.js','Count weekends','dayjs("2025-01-29").diff(dayjs("2025-01-01"),"week")',4,{
    imports:"import dayjs from 'dayjs';",feature:'<time>{{dayjs("2025-01-29").format("YYYY-MM-DD")}}</time>'}),
  r('Draft composer','React Markdown','Publish headings','document.querySelectorAll("article h2").length',2,{
    imports:"import Markdown from 'react-markdown';",feature:'<article><Markdown>{"## News\\n\\n## Releases"}</Markdown></article>'}),
  v('Article preview','Marked','Record paragraphs','document.querySelectorAll("article p").length',2,{
    imports:"import {marked} from 'marked';",setup:'const html=marked.parse("One\\\\n\\\\nTwo".replaceAll("\\\\n","\\n"));',feature:'<article v-html="html"/>'}),
  r('Color palette','styled-components','Save swatches','rows.filter(x=>x>3).length',2,{
    imports:"import styled from 'styled-components';",script:'const Bar=styled.div({backgroundColor:"rebeccapurple",height:24});',
    feature:'<Bar aria-label="Purple"/>'}),
  v('Sales pipeline','Emotion CSS','Count deals','rows.length',3,{
    imports:"import {css} from '@emotion/css';",setup:"const tone=css({color:'#0c2238'})",head:':class="tone"',color:'rgb(12, 34, 56)'}),
  r('Approval inbox','XState','Approve','getNextSnapshot(workflow,getInitialSnapshot(workflow),{type:"OK"}).matches("done")?rows.length:0',3,{
    imports:"import {createMachine,getInitialSnapshot,getNextSnapshot} from 'xstate';",script:'const workflow=createMachine({initial:"open",states:{open:{on:{OK:"done"}},done:{}}});',
    feature:'<p>Pending approval</p>'}),
  v('Altitude readings','RxJS','Sum high readings','await lastValueFrom(from(rows).pipe(filter(x=>x>2),reduce((a,b)=>a+b,0)))',10,{
    imports:"import {from,filter,reduce,lastValueFrom} from 'rxjs';",feature:'<meter v-for="n in rows" max="8" :value="n"/>'}),
  r('Budget copy','Immer','Duplicate with buffer','produce(rows,draft=>{draft.push(10)}).reduce((a,b)=>a+b)',22,{
    imports:"import {produce} from 'immer';",feature:'<p>Budget {rows.join(" + ")} plus 10</p>'}),
  v('Parcel sorter','Lodash ES','Pack boxes','chunk(rows,2).length',2,{
    imports:"import {chunk} from 'lodash-es';",feature:'<div v-for="parcel in chunk(rows,2)">Box {{parcel.join(", ")}}</div>'})
];
