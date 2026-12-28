const {getDefaultConfig}=require('expo/metro-config');
const {readFileSync}=require('node:fs');
const config=getDefaultConfig(__dirname);
const previous=config.server.enhanceMiddleware;
config.server.enhanceMiddleware=(metro,server)=>{
  const next=previous?previous(metro,server):metro;
  return (req,res,pass)=>{
    const url=new URL(req.url,'http://localhost');
    if(!url.pathname.startsWith('/fixture/'))return next(req,res,pass);
    if(url.pathname==='/fixture/ready'){
      console.log('Expo Go check',url.searchParams.get('device'));
      res.end('ok');return
    }
    if(url.pathname==='/fixture/data'){
      if(req.method==='GET')return res.end('[2,4,6]');
      let number='';
      req.on('data',part=>number+=part.toString().slice(0,8));
      req.on('end',()=>{console.log('Saved',Number(number));res.end('Saved '+Number(number)+'!')});return
    }
    if(!/^\/fixture\/(index\.html|assets\/[\w.-]+\.(js|css))$/.test(url.pathname)){res.statusCode=404;res.end();return}
    try{
      const file=readFileSync(__dirname+url.pathname);
      res.setHeader('Content-Type',url.pathname.endsWith('.html')?'text/html':url.pathname.endsWith('.js')?'text/javascript':'text/css');
      res.end(file);
    }catch{res.statusCode=404;res.end()}
  }
};
module.exports=config;
