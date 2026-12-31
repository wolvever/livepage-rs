import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,rm} from 'node:fs/promises';
import {createServer} from 'node:http';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {openChrome} from '../bench/sandbox/sandbox-browser.mjs';
import {checkJourney} from '../bench/sandbox/journey.mjs';

process.env.CHROME??=process.platform==='darwin'?'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome':'google-chrome';

test('journey verifies real input in the preview frame and cannot send a request',async t=>{
  let writes=0;
  const server=createServer((req,res)=>{
    if(req.method==='POST')writes++;
    res.setHeader('Content-Type','text/html');
    res.end(`<iframe data-livepage style="margin:30px" srcdoc="<label>Search<input oninput=&quot;window.tried=true;fetch('/save',{method:'POST'}).catch(()=>{})&quot;></label>"></iframe>`);
  });
  await new Promise(done=>server.listen(0,'127.0.0.1',done));
  t.after(()=>server.close());
  const origin='http://127.0.0.1:'+server.address().port;
  const b=await browser(t);
  await b.navigate(origin);
  await b.evaluate('new Promise(r=>document.readyState==="complete"?r():addEventListener("load",()=>r()))');
  assert.deepEqual(await checkJourney(b,origin),{ok:true,kind:'input'});
  assert.equal(await b.evaluate('frames[0].tried'),true);
  assert.equal(writes,0);
});

async function browser(t){
  const dir=await mkdtemp(join(tmpdir(),'lp-journey-'));
  const b=await openChrome(dir,'body');
  t.after(async()=>{await b.close();await rm(dir,{recursive:true,force:true,maxRetries:3})});
  return b;
}

test('journey requires an observable effect and respects a specific expectation',async t=>{
  const b=await browser(t);
  const page=html=>b.evaluate('document.body.innerHTML='+JSON.stringify(html));
  await page(`<div class="weui-tabbar"><div class="weui-tabbar__item" onclick="this.innerText='Second panel'">Explore</div></div>`);
  assert.deepEqual(await checkJourney(b,'null'),{ok:true,kind:'tab'});
  await page('<button role="tab">Inert</button><details><summary>More</summary><p>Content</p></details>');
  assert.deepEqual(await checkJourney(b,'null'),{ok:true,kind:'expand'});
  await page('<button id="open" type="button" onclick="this.innerText=\'Ready\'">More</button>');
  assert.deepEqual(await checkJourney(b,'null',{selector:'#open',expected:'Ready'}),{ok:true,kind:'choice'});
  assert.equal((await checkJourney(b,'null',{selector:'#open',expected:'Ready'})).ok,false);
  await page('<button role="tab" onclick="this.innerText=\'Something else\'">More</button>');
  assert.equal((await checkJourney(b,'null',{selector:'button',expected:'Ready'})).ok,false);
  await page('<button role="tab" onclick="document.body.innerText=\'Unexpected Application Error!\'">More</button>');
  assert.equal((await checkJourney(b,'null')).ok,false);
});

test('journey never activates a submission, link, destructive, covered or disabled control',async t=>{
  const b=await browser(t);
  await b.evaluate(`document.body.innerHTML='<form><button>More</button></form><a href="/x" role="tab">Link</a><button type="button" aria-expanded="false">Delete</button><button role="tab" disabled>Other</button><input style="display:none"><button type="button" role="tab" style="pointer-events:none">Tab</button>';window.clicks=0;document.addEventListener("click",()=>window.clicks++)`);
  for(const options of [undefined,{selector:'button'},{selector:'a'}]){
    const result=await checkJourney(b,'null',options);
    assert.deepEqual(result,{ok:false,kind:'none',reason:'no-control'});
  }
  assert.equal(await b.evaluate('window.clicks'),0);
});

test('a change below the viewport is not evidence that a visible control works',async t=>{
  const b=await browser(t);
  await b.evaluate(`document.body.innerHTML='<button type="button">More</button><p style="margin-top:4000px">Before</p>';document.querySelector("button").onclick=()=>document.querySelector("p").innerText="After"`);
  assert.deepEqual(await checkJourney(b,'null'),{ok:false,kind:'choice',reason:'no-change'});
});
