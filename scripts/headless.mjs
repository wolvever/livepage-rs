import {chromium} from 'playwright-core';

// Use the smaller Chromium shell for one-shot inspections when it is installed.
export async function openBrowser(mode=process.env.LIVEPAGE_BROWSER) {
  if(mode!=='chrome'){
    try{return await chromium.launch()}
    catch(e){if(mode==='shell'||!e.message.includes("doesn't exist"))throw e}
  }
  // A one-tab inspection needs no persistent shader cache. Keep WebGL
  // available and use software compositing for the final page surface.
  // These profiles are thrown away. Bound their disk caches and use one
  // raster thread for the single viewport. Attached browsers are untouched.
  return chromium.launch({channel:'chrome',args:chromeArgs});
}

export const chromeArgs=[
  '--enable-low-end-device-mode','--disable-gpu-shader-disk-cache',
  '--disk-cache-size=1','--media-cache-size=1','--num-raster-threads=1',
  '--disable-gpu-compositing','--js-flags=--optimize-for-size',
];
