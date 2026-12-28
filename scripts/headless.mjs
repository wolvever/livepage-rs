import {availableParallelism} from 'node:os';
import {chromium} from 'playwright-core';

// Use the smaller Chromium shell for one-shot inspections when it is installed.
export async function openBrowser(mode=process.env.LIVEPAGE_BROWSER) {
  if(mode!=='chrome'){
    try{return await chromium.launch()}
    catch(e){if(mode==='shell'||!e.message.includes("doesn't exist"))throw e}
  }
  // A one-tab inspection needs no persistent shader cache. Keep WebGL
  // available and use software compositing for the final page surface.
  // These profiles are thrown away. Attached browsers are untouched.
  return chromium.launch({channel:'chrome',args:chromeArgs});
}

export const chromeArgs=[
  '--disable-gpu-shader-disk-cache','--disk-cache-size=1','--media-cache-size=1',
  '--disable-gpu-compositing',
  ...(Number(process.env.LIVEPAGE_WORKERS||availableParallelism())<2||process.availableMemory?.()<512*1024**2
    ?['--enable-low-end-device-mode','--num-raster-threads=1','--js-flags=--optimize-for-size']:[]),
];
