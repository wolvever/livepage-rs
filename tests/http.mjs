export function request({url,token},operation,data={},headers={}) {
  const [method,path]=operation.includes(' ')?operation.split(' '):['POST',operation];
  const read=method==='GET';
  const query=read?'?'+new URLSearchParams(data):'';
  return fetch(url+'v2/'+path+query,{
    method,headers:{authorization:'Bearer '+token,'content-type':'application/json',...headers},
    body:read?undefined:JSON.stringify(data)
  });
}

export async function rpc(session,op,input){
  const res=await request(session,op,input);
  if(!res.ok)throw Error(res.status+' '+await res.text());
  return res.json();
}

export async function asset(build,path){
  const result=await fetch(new URL(path,build.reviewUrl));
  if(!result.ok)throw Error(result.status+' '+path);
  return result.text();
}
