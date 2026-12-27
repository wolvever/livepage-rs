// Capture the protocol writer before loading project code. Progress bars
// and other direct writes must never be parsed as JSON replies.
const write=process.stdout.write.bind(process.stdout);
if(process.argv[2]==='--worker'){
  process.stdout.write=process.stderr.write.bind(process.stderr);
}
export const respond=(value,done)=>write(JSON.stringify(value)+'\n',done);
