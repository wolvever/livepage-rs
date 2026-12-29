// Capture the protocol writer before loading project code. Progress bars
// and other direct writes must never be parsed as JSON replies.
const stdout=process.stdout, write=stdout.write.bind(stdout);
const siteBytes=process.argv[2]==='--worker'&&process.argv[3]==='--site-bytes';
if(process.argv[2]==='--worker'){
  stdout.write=process.stderr.write.bind(process.stderr);
}
export function respond(value,done){
  // For large sites JSON would escape, copy and decode the entire bundle.
  // Send only names and UTF-8 byte counts in JSON, then the files in order.
  if(siteBytes&&value.site){
    const files=Object.entries(value.site);
    if(files.reduce((n,[,text])=>n+text.length,0)>=65536&&
       files.every(([,text])=>text.isWellFormed?.())){
      const sizes=files.map(([name,text])=>[name,Buffer.byteLength(text)]);
      const header=JSON.stringify({...value,site:undefined,siteBytes:sizes});
      stdout.cork();
      try{
        write(header+'\n','utf8');
        for(let i=0;i<files.length;i++)write(files[i][1],'utf8',i===files.length-1?done:undefined);
      }finally{stdout.uncork()}
      return;
    }
  }
  write(JSON.stringify(value)+'\n','utf8',done);
}
