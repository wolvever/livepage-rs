import {test} from 'node:test';
import assert from 'node:assert/strict';
import {chromium} from 'playwright-core';
import {readFile} from 'node:fs/promises';

test('one speculative frame activates in place and releases the old document',async t=>{
  const browser=await chromium.launch({channel:'chrome'});
  t.after(()=>browser.close());
  const page=await browser.newPage();
  await page.route('http://example.test/**',route=>route.fulfill({contentType:'text/html',body:'<input value="mounted">'}));
  await page.goto('http://example.test/host');
  await page.addScriptTag({type:'module',content:(await readFile('web/preview.js','utf8')).replace('export function','window.previewSlot = function')});
  await page.evaluate(async()=>{
    window.slot=window.previewSlot(document.body,'/first');
    if(!slot.pending)throw Error('expected early navigation');
    await slot.warm('/first');
    slot.pending.contentDocument.querySelector('input').value='warm';
  });
  assert.equal(await page.locator('iframe').evaluate(el=>el.inert),true);
  assert.equal(await page.evaluate(()=>slot.open().contentDocument.querySelector('input').value),'warm');
  await page.evaluate(async()=>{
    await slot.warm('/first');
    if(slot.pending)throw Error('duplicate preview');
    await slot.warm('/abandoned');
    slot.open('/first');
    if(slot.pending)throw Error('old selection retained');
    await slot.warm('/unused');
    window.dispatchEvent(new PageTransitionEvent('pagehide'));
    if(slot.pending||slot.open('/first').contentDocument.querySelector('input').value!=='warm')
      throw Error('page hide must release only the unused frame');
    await slot.warm('/next');
    slot.open('/next');
  });
  assert.equal(await page.locator('iframe').count(),1);
  assert.equal(await page.locator('iframe').evaluate(el=>el.inert),false);
  await page.evaluate(()=>slot.close());
  assert.equal(await page.locator('iframe').count(),0);
  await assert.rejects(page.evaluate(()=>slot.open()),/preview URL/);
  assert.equal(await page.evaluate(async()=>{
    const pending=slot.warm('/cancel');
    slot.close();
    return pending;
  }),false);
  await assert.rejects(page.evaluate(()=>slot.open('javascript:void 0')),/HTTP/);
});
