// Use an editor-owned page on a third origin. No owner tokens enter the page.
import {createServer} from 'node:http';
import {once} from 'node:events';
import {readFileSync} from 'node:fs';

export async function editor(page){
  const source=readFileSync(new URL('../web/preview.js',import.meta.url),'utf8');
  const server=createServer((req,res)=>{
    res.setHeader('Content-Type','text/html');
    res.end(`<!doctype html><style>body{position:fixed;inset:0;margin:0}</style><body>
      <script type="module">${source}
      window.loadPreview=url=>{window.slot=previewSlot(document.body,url);return slot.warm(url)}</script>`);
  });
  server.listen(0,'::1');
  try{
    await once(server,'listening');
    await page.goto('http://[::1]:'+server.address().port);
    await page.waitForFunction(()=>window.loadPreview!=null);
  }finally{server.close()}
  return {
    async warm(url){
      await page.evaluate(url=>loadPreview(url),url);
      const frame=page.mainFrame().childFrames()[0];
      if(!frame)throw Error('preview failed to load');
      return frame;
    },
    async open(url){
      await page.evaluate(url=>{
        const el=slot.open();
        if(el.src!==url)throw Error('unexpected preview URL');
        if(el.inert||el.getBoundingClientRect().width===0||getComputedStyle(el).opacity!=='1')
          throw Error('preview is not visible');
      },url);
    },
    close:()=>page.evaluate(()=>slot.close())
  };
}
