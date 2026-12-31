import {randomUUID} from 'node:crypto';
import {setTimeout as wait} from 'node:timers/promises';
import {pageProbe} from './page-check.mjs';

// Runs in Chrome. Keep labels, values and before/after comparisons in the page.
function prepare(key,selector){
  const frame=document.querySelector('iframe[data-livepage]');
  const doc=frame?frame.contentDocument:document;
  if(!doc?.body)return false;
  const visible=el=>el?.checkVisibility({checkOpacity:true,checkVisibilityCSS:true});
  const tried=new Set();
  const controls=[
    ['tab','[role=tab]:not([aria-selected=true]),.weui-tabbar__item:not(.weui-bar__item_on),.taro-tabbar__item,.tab-bar .tab-item'],
    ['expand','button[aria-haspopup=menu]:not([aria-expanded=true])'],
    ['expand','details:not([open])>summary,[aria-expanded=false]'],
    ['input','input:not([type]),input[type=text],input[type=search],textarea'],
    ['choice','input[type=radio]:not(:checked),button,[role=button],taro-button-core,taro-view-core[class*=menu],taro-view-core[class*=tab]']
  ];
  const unsafe=/delete|remove|save|submit|upload|download|register|login|sign.?in|log.?out|password|reset|buy|pay|confirm|send|order|subscribe|publish|share|purchase|checkout|accept|删除|清空|移除|保存|提交|下载|上传|注册|登录|退出|密码|付款|支付|购买|下单|授权|确认|发送|发布|分享|重置|注销/i;
  const navigation=/menu|filter|next|more|expand|detail|view|explore|prev|toggle|菜单|切换|分类|更多|展开|下一|上一|详情|查看|筛选|主题|模式|返回|预览|介绍|目录/i;
  const target=selector?doc.querySelector(selector):null;
  const root=doc.querySelector('#root,#app')??doc.body;
  function point(el,r=el.getBoundingClientRect()){
    if(!visible(el))return;
    let x=r.left+r.width/2,y=r.top+r.height/2;
    if(!el.contains(doc.elementFromPoint(x,y)))return;
    if(frame){
      const box=frame.getBoundingClientRect();
      x=box.left+(x+frame.clientLeft)*box.width/frame.offsetWidth;
      y=box.top+(y+frame.clientTop)*box.height/frame.offsetHeight;
      if(document.elementFromPoint(x,y)!==frame)return;
    }
    return {x,y};
  }
  function visibleText(){
    const walker=doc.createTreeWalker(root,NodeFilter.SHOW_TEXT);
    const range=doc.createRange();
    const text=[];
    while(walker.nextNode()){
      const node=walker.currentNode;
      if(!node.data.trim())continue;
      range.selectNodeContents(node);
      if(Array.from(range.getClientRects()).some(r=>point(node.parentElement,r)))text.push(node.data);
    }
    return text.join(' ');
  }
  const state={
    next(){
      for(const [kind,query] of controls){
        for(const el of root.querySelectorAll(query)){
          if((selector&&el!==target)||tried.has(el)||el.matches(':disabled,[aria-selected=true],[aria-expanded=true]')||el.readOnly||
             el.closest('a,form,[inert],[aria-disabled=true],[contenteditable]')||
             el.form||el.matches('input[type=submit],input[type=image],[formaction],[download]'))continue;
          const coords=point(el);
          if(!coords)continue;
          const label=[el.innerText,el.ariaLabel,el.title,el.placeholder,el.name].join(' ');
          if(unsafe.test(label)||kind==='input'&&el.value)continue;
          if(kind==='choice'&&el.type!=='radio'&&!selector&&!navigation.test(label))continue;
          tried.add(el);
          const panel=el.hasAttribute('aria-controls')&&doc.getElementById(el.getAttribute('aria-controls'));
          const before=kind==='input'||panel?null:visibleText();
          const opened=panel&&visible(panel);
          state.focused=()=>doc.activeElement===el;
          state.changed=()=>{
            if(kind==='input')return visible(el)&&el.value==='sample';
            if(el.type==='radio')return visible(el)&&el.checked;
            if(panel)return !opened&&!!point(panel);
            if(el.tagName==='SUMMARY'&&!el.parentElement?.open)return false;
            return visibleText()!==before;
          };
          return {kind,...coords};
        }
      }
    }
  };
  window[key]=state;
  return true;
}

// Terminal probe for a disposable, isolated profile. Keep the target offline
// after input so delayed callbacks cannot issue a request when checks finish.
export async function checkJourney(browser,origin,{selector,expected}={}){
  const {cdp,evaluate}=browser;
  const key='__journey_'+randomUUID();
  const state='window['+JSON.stringify(key)+']';
  const probe=()=>evaluate(pageProbe({origin}));
  const match=()=>evaluate(pageProbe({origin,expected}));
  let kind='none';
  const fail=reason=>({ok:false,kind,reason});
  try{
    await cdp('Network.enable');
    await cdp('Network.emulateNetworkConditions',{offline:true,latency:0,downloadThroughput:0,uploadThroughput:0});
    await cdp('Page.setDownloadBehavior',{behavior:'deny'});
    const page=await probe();
    if(!page.ok)return fail(page.reason);
    if(expected&&(await match()).ok)return fail('already-visible');
    if(!await evaluate('('+prepare+')(...'+JSON.stringify([key,selector])+')'))return fail('empty');
    for(let i=0;i<(selector?1:2);i++){
      const target=await evaluate(state+'.next()');
      if(!target)break;
      kind=target.kind;
      const {x,y}=target;
      for(const type of ['mousePressed','mouseReleased'])
        await cdp('Input.dispatchMouseEvent',{type,x,y,button:'left',clickCount:1});
      if(kind==='input'&&await evaluate(state+'.focused()'))await cdp('Input.insertText',{text:'sample'});
      await wait(350);
      const check=await probe();
      if(!check.ok)return fail(check.reason);
      if(expected?(await match()).ok:await evaluate(state+'.changed()'))return {ok:true,kind};
    }
    return fail(kind==='none'?'no-control':'no-change');
  }catch{return fail('probe-failed')}
  finally{await evaluate('delete '+state).catch(()=>{})}
}
