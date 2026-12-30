import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtemp,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join,resolve} from 'node:path';
import {openChrome} from '../bench/sandbox/sandbox-browser.mjs';
import {inspectExport} from '../bench/sandbox/export.mjs';
import {pageProbe} from '../bench/sandbox/page-check.mjs';

const bin=resolve(process.env.CARGO_TARGET_DIR??'target','release/livepage');
process.env.CHROME??=process.platform==='darwin'?'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome':'google-chrome';
const scratch=()=>mkdtemp(join(tmpdir(),'lp-export-test-'));
const clean=dir=>rm(dir,{recursive:true,force:true,maxRetries:3});

test('an exported app can replace valid UI with a configuration failure after hydration',async t=>{
  const dir=await scratch();
  t.after(()=>clean(dir));
  await writeFile(join(dir,'index.html'),`<main>Inbox</main>
    <script>setTimeout(()=>document.querySelector('main').textContent=
      'Missing public environment variables: VITE_EXAMPLE_URL or VITE_EXAMPLE_KEY',180)</script>`);
  const {result}=await inspectExport(bin,dir);
  assert.equal(result.ok,false);
  assert.equal(result.desktopReason,'error-screen');
  assert.equal(result.mobileReason,'error-screen');
  assert(!JSON.stringify(result).includes('VITE_EXAMPLE'));
});

test('dev and export checks require the real app and visible expected content',async t=>{
  const dir=await scratch();
  let b;
  t.after(async()=>{await b?.close();await clean(dir)});
  b=await openChrome(dir,'body');
  const doc=html=>b.evaluate('document.body.innerHTML='+JSON.stringify(html));
  const check=async(options,reason)=>{
    const verdict=await b.evaluate(pageProbe(options));
    assert.deepEqual(verdict,{ok:!reason,reason});
  };
  const marker={root:'#root',selector:'#proof',expected:'v2'};
  await doc('<div id="root"></div><small id="proof">v2</small>');
  await check(marker,'empty');
  await doc('<div id="root">Error log</div><small id="proof">v2</small>');
  await check(marker,null);
  await check({...marker,localFailures:1},'local-request');
  await check({...marker,exceptions:1},'runtime-exception');
  await check({...marker,expected:'v3'},'expectation');
  await check({...marker,previous:await b.evaluate('performance.timeOrigin')},'navigation');
  await b.evaluate('document.querySelector("small").style.opacity=0');
  await check(marker,'expectation');
  await doc('<main>Ready</main><vite-error-overlay style="display:block">Compile failure</vite-error-overlay>');
  await check({},'overlay');
  await doc('<main>Unexpected Application Error!<pre>missing data</pre></main>');
  await check({},'error-screen');
  await doc('<main>配置错误：缺少环境变量</main>');
  await check({},'error-screen');
  await doc('<main>How to configure environment variables</main>');
  await check({},null);
  await doc('<main>News <strong>and</strong> events</main>');
  await check({expected:'News and events'},null);
  await doc('<iframe data-livepage></iframe>');
  await b.evaluate('document.querySelector("iframe").contentDocument.body.innerHTML="<main>Ready</main>"');
  await check({selector:'main',expected:'Ready'},null);
});
