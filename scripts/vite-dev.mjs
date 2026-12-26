// One Vite instance per explicit local dev session. The worker owns a private
// revision tree so incomplete edits cannot overwrite the user's files.
import {createServer as http} from 'node:http';
import {createRequire} from 'node:module';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {createInterface} from 'node:readline';
import {once} from 'node:events';
import {snapshot} from './snapshot.mjs';

let closed=false;
process.stdin.once('end',()=>{closed=true});
const reply=data=>!closed&&process.stdout.write(JSON.stringify(data)+'\n');
console.log=console.error;
const project=createRequire(resolve('package.json'));
const lines=createInterface({input:process.stdin})[Symbol.asyncIterator]();
async function main(){
  const first=await lines.next();
  if(first.done)return;
  const {files,binary}=JSON.parse(first.value);
  const {createServer,version}=await import(pathToFileURL(project.resolve('vite')));
  await snapshot(files,binary,async (root,sync)=>{
    const server=http();
    server.listen(0,'127.0.0.1');
    await once(server,'listening');
    const {port}=server.address();
    const socket={server,clientPort:port,host:'127.0.0.1'};
    let vite;
    try{
      vite=await createServer({root,base:'/site/',logLevel:'error',clearScreen:false,
        cacheDir:resolve(root,'.livepage-vite'),
        server:{middlewareMode:true,host:'127.0.0.1',open:false,cors:false,
          ...(parseInt(version)>=8?{ws:socket}:{hmr:socket})}});
      server.on('request',vite.middlewares);
      reply({output:String(port)});
      for await(const line of lines){
        const update=JSON.parse(line);
        sync(update.changes,binary);
        reply({output:String(port)});
      }
    }finally{
      server.close();
      await vite?.close();
    }
  });
}
main().catch(e=>{if(!closed){reply({error:e.message});process.exitCode=1;process.stdin.destroy()}});
