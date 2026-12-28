// Generate from exactly the specifications used by run.mjs. No installers,
// generated output, external repository files or test results go into the ZIP.
import {readFile,writeFile,mkdir,mkdtemp,rm} from 'node:fs/promises';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {join,dirname} from 'node:path';
import {tmpdir} from 'node:os';
import {generate} from './generate.mjs';
import {backend} from './backend.mjs';

const out=fileURLToPath(new URL('../../dataset/',import.meta.url));
const src=name=>readFile(new URL(name,import.meta.url),'utf8');
const root=await mkdtemp(join(tmpdir(),'lp-dataset-'));
const prompt=[
  '# Generate 100 React and Vue applications',
  '',
  'Build one independently runnable Vite application per row below. Use Node 24 for the backend, React 18 with TSX or Vue 3 with TypeScript and single-file components. Use JSX where the row requests it. Use the exact library or file format in each row. Pin the versions from the dataset manifest.',
  '',
  'Give the page its title as an h1. Fetch [2, 4, 6] from a local Node service using the transport in the row. Use that data and the named technology to implement the action. Add the controls the action needs. Disable the action until the data is ready. Save the computed number through the server and show its receipt in an output element. The receipt must read “Saved N!” where N is the number the server received. Do not hardcode that number.',
  '',
  'Test in Chrome. Run the action, then change the component to add one to the result and change its data-version from 0 to 1. Verify the updated receipt without manually reloading. Build the application and verify the new behavior in a clean context. Use touch and a 390 × 844 viewport for mobile apps. Test the desktop builds in Electron as well.',
  '',
  'The examples in the archive are the reference implementations. For an exact reproduction, run the generator in the repository.',
  '',
  '| ID | App | UI | Required feature | Service | Action | Expected number |',
  '|---|---|---|---|---|---|---:|'
];
const put=async(path,data)=>{
  const file=join(root,path);
  await mkdir(dirname(file),{recursive:true});
  await writeFile(file,data);
};
const json=value=>JSON.stringify(value,null,2)+'\n';
try{
  const pkg=JSON.parse(await src('package.json'));
  await put('package.json',json(pkg));
  await put('package-lock.json',await src('package-lock.json'));
  const service=await src('backend.mjs');
  const clients=new Map();
  for(let round=1;round<=5;round++){
    const {cases}=await import('./round'+round+'.mjs');
    if(cases.length!==20)throw Error('Expected 20 apps');
    for(const [i,spec] of cases.entries()){
      const n=(round-1)*20+i+1;
      const id=String(n).padStart(3,'0');
      const name=id+'-'+spec.title.toLowerCase().replace(/[^a-z0-9]+/g,'-');
      const protocol=spec.protocol??'http';
      if(!clients.has(protocol)){
        const api=await backend(protocol);
        clients.set(protocol,api.source);
        await api.close();
      }
      const port=47000+n;
      const source=clients.get(protocol).replace(/127\.0\.0\.1:\d+/,'127.0.0.1:'+port);
      const app=generate(spec,{source});
      const files={...app.files,
        'backend.mjs':service,
        'package.json':json({...pkg,name,scripts:{dev:'node dev.mjs',api:'node dev.mjs --api',build:'vite build',preview:'vite preview'}}),
        'dev.mjs':`import {backend} from './backend.mjs';
const api=await backend('${protocol}',${port});
console.log('API http://127.0.0.1:${port}');
if(!process.argv.includes('--api')){
  const {createServer}=await import('vite');
  const server=await createServer({server:{host:'127.0.0.1'}});
  await server.listen();
  server.printUrls();
}
`
      };
      for(const [file,data] of Object.entries(files))await put(join(name,file),data);
      prompt.push('| '+[id,spec.title,spec.framework,spec.tech,protocol,spec.action,spec.expected].join(' | ')+' |');
    }
  }
  await mkdir(out,{recursive:true});
  await writeFile(join(out,'PROMPT.md'),prompt.join('\n')+'\n');
  execFileSync('python3',['-B','-c',`from pathlib import Path
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], 'w') as out:
    for file in sorted(Path('.').rglob('*')):
        if file.is_file():
            info = zipfile.ZipInfo(file.as_posix())
            info.external_attr = 0o100644 << 16
            out.writestr(info, file.read_bytes(), zipfile.ZIP_DEFLATED, 9)
`,join(out,'apps.zip')],{cwd:root});
}finally{
  await rm(root,{recursive:true,force:true});
}
