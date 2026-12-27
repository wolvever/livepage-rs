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
      window.slot=previewSlot(document.body)</script>`);
  });
  server.listen(0,'::1');
  try{
    await once(server,'listening');
    await page.goto('http://[::1]:'+server.address().port);
    await page.waitForFunction(()=>window.slot!=null);
  }finally{server.close()}
  return {
    async warm(url){
      await page.evaluate(url=>slot.warm(url),url);
      const frame=page.mainFrame().childFrames()[0];
      if(!frame)throw Error('preview failed to load');
      return frame;
    },
    async open(url){
      await page.evaluate(url=>{
        const el=slot.open(url);
        if(el.inert||el.getBoundingClientRect().width===0||getComputedStyle(el).opacity!=='1')
          throw Error('preview is not visible');
      },url);
    },
    close:()=>page.evaluate(()=>slot.close())
  };
}
