// This function runs in the renderer. Only a verdict leaves the page.
function checkPage({origin,previous,root='body',selector,expected='',exceptions,localFailures}){
  const fail=reason=>({ok:false,reason});
  if(exceptions)return fail('runtime-exception');
  if(localFailures)return fail('local-request');
  if((origin&&location.origin!==origin)||performance.timeOrigin===previous)return fail('navigation');
  const frame=document.querySelector('iframe[data-livepage]');
  const doc=frame?frame.contentDocument:document;
  const view=doc?.defaultView;
  if(!view||!doc.body)return fail('empty');
  const shown=el=>el?.checkVisibility({checkOpacity:true,checkVisibilityCSS:true});
  const intersects=(rect,win)=>rect.bottom>0&&rect.top<win.innerHeight&&rect.right>0&&
    rect.left<win.innerWidth&&rect.width>0&&rect.height>0;
  if(frame&&(!shown(frame)||!intersects(frame.getBoundingClientRect(),window)))return fail('empty');
  const overlay=doc.querySelector('vite-error-overlay,#webpack-dev-server-client-overlay,[data-nextjs-dialog-overlay]');
  if(shown(overlay))return fail('overlay');
  const app=doc.querySelector(root);
  const text=app?.innerText?.trim();
  if(!text)return fail('empty');
  // Error boundaries can handle the exception and still return HTTP 200.
  // Match failure messages, not arbitrary mentions of errors in app content.
  const failure=/^(?:unexpected application error\b|application error:|unhandled runtime error\b|internal server error\b|failed to (?:compile|load module script)\b|cannot GET \/)/i;
  const config=/(?:\b(?:missing|invalid|undefined)\b.{0,60}(?:environment variables?\b|\bVITE_\w+)|(?:environment variables?\b|\bVITE_\w+).{0,80}\b(?:missing|not (?:configured|set|defined)|required)\b|\b\w+(?:Url|Key|Token|Endpoint) is required\b|(?:缺少|缺失|未配置).{0,20}环境变量|环境变量.{0,60}(?:缺失|未配置))/i;
  if(failure.test(text)||(text.length<600&&config.test(text)))return fail('error-screen');
  function visible(el,needle){
    if(!el||(needle&&!el.innerText?.includes(needle)))return false;
    const walker=doc.createTreeWalker(el,NodeFilter.SHOW_TEXT);
    const range=doc.createRange();
    let rendered='';
    while(walker.nextNode()){
      const node=walker.currentNode;
      if((!needle&&!node.data.trim())||!shown(node.parentElement))continue;
      range.selectNodeContents(node);
      if(!Array.from(range.getClientRects()).some(rect=>intersects(rect,view)))continue;
      if(!needle)return true;
      rendered+=node.data;
      if(rendered.includes(needle))return true;
      // Retain only a possible match split across inline elements.
      rendered=rendered.slice(-needle.length);
    }
    return false;
  }
  if(!visible(app,''))return fail('empty');
  if((expected||selector)&&!visible(selector?doc.querySelector(selector):doc.body,expected))
    return fail('expectation');
  return {ok:true,reason:null};
}

export function pageProbe(options={}){
  return '('+checkPage+')('+JSON.stringify(options)+')';
}
