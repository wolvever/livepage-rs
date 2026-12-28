import {createServer} from 'vite';

const server=await createServer({logLevel:'error',server:{host:'127.0.0.1',port:0}});
await server.listen();
process.send(server.resolvedUrls.local[0]);
process.on('disconnect',async()=>{
  await server.close();
  process.exit(0);
});
