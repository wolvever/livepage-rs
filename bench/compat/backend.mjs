import {createServer} from 'node:http';
import {once} from 'node:events';
import {text} from 'node:stream/consumers';

// The UI must get data from the case's loopback service and produce a
// matching write there. A stale client-side confirmation cannot pass.
export async function backend(protocol='http',port=0){
  const state={writes:0};
  const records=[2,4,6];
  const json=JSON.stringify(records);
  let dispose,db;
  function save(value){
    state.value=String(value);
    state.writes++;
    return 'Saved '+value+'!';
  }
  let client=`export const load=()=>fetch(url).then(r=>r.json());
    export const save=value=>fetch(url,{method:'POST',body:String(value)}).then(r=>r.text());`;
  let route=async(req,res)=>{
    if(req.method==='GET')return res.end(json);
    res.end(save(await text(req)));
  };
  if(protocol==='express'){
    const {default:express}=await import('express');
    const {createElement}=await import('react');
    const {renderToString}=await import('react-dom/server');
    const {h}=await import('vue');
    const {renderToString:renderVue}=await import('vue/server-renderer');
    client+=`export const fragment=ui=>fetch(url+'/'+ui).then(r=>r.text());`;
    route=express()
      .get('/react',(_,res)=>res.send(renderToString(createElement('button',null,'Confirm price'))))
      .get('/vue',async(_,res)=>res.send(await renderVue(h('button','Confirm names'))))
      .use(express.text()).get('/',(_,res)=>res.json(records))
      .post('/',(req,res)=>res.send(save(req.body)));
  }else if(protocol==='fastify'){
    const {default:fastify}=await import('fastify');
    const api=fastify().get('/',()=>records).post('/',req=>save(req.body));
    await api.ready();
    route=api.routing;
    dispose=()=>api.close();
  }else if(protocol==='hono'){
    const {Hono}=await import('hono');
    const app=new Hono().get('/',c=>c.json(records)).post('/',async c=>c.text(save(await c.req.text())));
    route=async(req,res)=>{
      const body=req.method==='POST'?await text(req):undefined;
      const response=await app.request('/',{method:req.method,body});
      res.end(await response.text());
    };
  }else if(protocol==='sqlite'){
    const {DatabaseSync}=await import('node:sqlite');
    db=new DatabaseSync(':memory:');
    db.exec('CREATE TABLE prices(n INTEGER); INSERT INTO prices VALUES (2),(4),(6); CREATE TABLE orders(n INTEGER)');
    route=async(req,res)=>{
      if(req.method==='GET')return res.end(JSON.stringify(db.prepare('SELECT n FROM prices').all().map(r=>r.n)));
      const {n}=db.prepare('INSERT INTO orders VALUES (?) RETURNING n').get(await text(req));
      res.end(save(n));
    };
    dispose=()=>db.close();
  }else if(protocol==='graphql'){
    const {graphql,buildSchema}=await import('graphql');
    const schema=buildSchema('type Query{records:[Int]} type Mutation{write(value:Int!):String}');
    route=async(req,res)=>{
      const result=await graphql({schema,source:await text(req),rootValue:{records,write:({value})=>save(value)}});
      res.end(JSON.stringify(result.data));
    };
    client=`const post=body=>fetch(url,{method:"POST",body}).then(r=>r.json());
      export const load=()=>post("{records}").then(d=>d.records);
      export const save=n=>post("mutation{write(value:"+n+")}").then(d=>d.write);`;
  }else if(protocol==='socket'){
    client=`function call(msg){return new Promise((resolve,reject)=>{
      const ws=new WebSocket(url.replace("http","ws"));
      ws.onopen=()=>ws.send(msg);
      ws.onerror=reject;
      ws.onmessage=e=>{ws.close();resolve(e.data)};
    })}
    export const load=()=>call("read").then(JSON.parse);
    export const save=n=>call(String(n));`;
  }else if(protocol==='sse'){
    route=async(req,res)=>{
      if(req.method==='POST')return res.end(save(await text(req)));
      res.setHeader('Content-Type','text/event-stream');
      res.end('data: '+json+'\n\n');
    };
    client=client.replace('fetch(url).then(r=>r.json())',`new Promise(resolve=>{
      const source=new EventSource(url);
      source.onmessage=e=>{source.close();resolve(JSON.parse(e.data))};
    })`);
  }else if(protocol==='binary'){
    route=async(req,res)=>{
      if(req.method==='GET')return res.end(Buffer.from(records));
      res.end(save(await text(req)));
    };
    client=client.replace('r.json()','r.arrayBuffer().then(b=>Array.from(new Uint8Array(b)))');
  }else if(protocol==='form'){
    client=client.replace('body:String(value)','body:new URLSearchParams({value})');
    route=async(req,res)=>{
      if(req.method==='GET')return res.end(json);
      res.end(save(new URLSearchParams(await text(req)).get('value')));
    };
  }else if(protocol==='axios'){
    client=`import axios from 'axios';
      export const load=()=>axios.get(url).then(r=>r.data);
      export const save=n=>axios.post(url,String(n),{headers:{'Content-Type':'text/plain'}}).then(r=>r.data);`;
  }else if(protocol!=='http')throw Error('unknown backend '+protocol);
  const server=createServer((req,res)=>{
    res.setHeader('Access-Control-Allow-Origin','*');
    route(req,res);
  });
  if(protocol==='socket'){
    const {WebSocketServer}=await import('ws');
    const ws=new WebSocketServer({server});
    ws.on('connection',socket=>socket.on('message',msg=>socket.send(String(msg)==='read'?json:save(msg))));
    dispose=()=>ws.close();
  }
  server.listen(port,'127.0.0.1');
  await once(server,'listening');
  return Object.assign(state,{
    source:`const url='http://127.0.0.1:${server.address().port}';\n${client}`,
    async close(){
      await dispose?.();
      await new Promise(resolve=>server.close(resolve));
    }
  });
}
