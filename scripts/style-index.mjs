// Ask the installed Tailwind compiler for common rules and their actual cascade positions.
// Extra selectors live only in the cache. Page CSS gets just the requested rules.
export async function prepareStyles(postcss,tailwind,config,source,content) {
  const compile=async options=>postcss([tailwind(options)]).process(source,{from:undefined});
  const plain=async()=>JSON.stringify({css:(await compile(config)).css,rules:[]});
  const keep=config.safelist ?? [];
  if(config.prefix || config.important || keep.some(x=>typeof x!=='string') ||
     !source.includes('@tailwind utilities'))return plain();

  const probes=new Set();
  const add=name=>{if(!content.includes(name)&&!keep.includes(name))probes.add(name)};
  for(const name of 'flex grid block inline-block inline-flex hidden items-center justify-center flex-col flex-row flex-wrap w-full h-full w-auto h-auto mx-auto font-bold font-normal font-medium font-semibold text-center text-left text-right rounded rounded-lg rounded-md rounded-full text-white text-black bg-white bg-black bg-transparent'.split(' '))add(name);
  for(const size of 'xs sm base lg xl 2xl 3xl 4xl 5xl 6xl 7xl 8xl 9xl'.split(' '))add('text-'+size);
  for(const name of 'gap gap-x gap-y p px py pt pb pl pr m mx my mt mb ml mr w h'.split(' ')){
    for(const value of [0,1,2,3,4,5,6,7,8,9,10,12,14,16,20,24,32,40,48,64])add(name+'-'+value);
  }
  for(const name of 'text leading gap gap-x gap-y w h min-w min-h max-w max-h p px py pt pb pl pr m mx my mt mb ml mr rounded'.split(' ')){
    for(const value of [987654,987655])add(name+'-['+value+'px]');
  }
  const result=await compile({...config,safelist:[...keep,...probes]});
  let css='',offset=0;
  const rules=[];
  for(const node of result.root.nodes){
    const name=node.raws.tailwind?.candidate;
    const text=node.toString()+'\n';
    if(probes.has(name)){
      if(node.type!=='rule'||node.selector.replaceAll('\\','')!=='.'+name)return plain();
      rules.push([name,offset,text]);
    }else{
      css+=text;
      offset+=Buffer.byteLength(text);
    }
  }
  // Arbitrary lengths are eligible only if the compiler varied the literal and selector together.
  const lookup=new Map(rules.map(([name,,text])=>[name,text]));
  const supported=rules.filter(([name,,text])=>{
    if(!name.endsWith('px]'))return true;
    return name.includes('987654')&&text.split('987654').length>=3&&
      lookup.get(name.replace('987654','987655'))===text.replaceAll('987654','987655');
  });
  // Stock utilities always have a name. Custom rules or extractors can
  // give a bare number a meaning, so only skip it on the standard path.
  const numbers=!config.plugins?.length&&!config.presets?.length&&!config.content?.extract&&
    !config.content?.transform&&!config.separator&&!config.corePlugins;
  return JSON.stringify({css,rules:supported,numbers});
}
