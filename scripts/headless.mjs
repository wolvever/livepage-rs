import {chromium} from 'playwright-core';

// Use the smaller Chromium shell for one-shot inspections when it is installed.
export async function openBrowser(mode=process.env.LIVEPAGE_BROWSER) {
  if(mode!=='chrome'){
    try{return await chromium.launch()}
    catch(e){if(mode==='shell'||!e.message.includes("doesn't exist"))throw e}
  }
  return chromium.launch({channel:'chrome'});
}
