import {createInterface} from 'node:readline';
import {once} from 'node:events';

// The Rust owner closes stdin after an idle burst. Only one job runs at a time.
export async function jobs(run){
  for await(const line of createInterface({input:process.stdin})){
    let reply;
    try{
      reply={output:JSON.stringify(await run(JSON.parse(line)))};
    }catch(error){
      reply={error:String(error.message??error).slice(0,1200)};
    }
    if(!process.stdout.write(JSON.stringify(reply)+'\n'))await once(process.stdout,'drain');
  }
}
