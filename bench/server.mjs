// One development server per trial. The parent owns the disposable project.
import {projectVite} from '../scripts/vite-api.mjs';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';

const [engine,stack]=process.argv.slice(2);
const host='127.0.0.1';
const ready=(port,version)=>process.stdout.write(JSON.stringify({url:'http://'+host+':'+port+'/',version})+'\n');
console.log=console.error;
if(engine==='bun') {
  const html=await import(pathToFileURL(resolve('index.html')).href);
  const server=Bun.serve({hostname:host,port:0,development:true,routes:{'/':html.default}});
  ready(server.port,Bun.version);
} else {
  const project=createRequire(resolve('package.json'));
  const vite=stack==='HTML'?await import('vite'):await projectVite(project);
  const server=await vite.createServer({logLevel:'error',cacheDir:resolve('.bench-vite'),
    server:{host,port:0,open:false}});
  await server.listen();
  ready(server.httpServer.address().port,vite.version);
}
