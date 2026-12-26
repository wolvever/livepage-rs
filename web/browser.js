function attachEditor(preview, entry, version) {
  let session, compileVue, busy = false;
  const key='livepage:'+location.pathname+':'+version;
  const overlay=Object.create(null);
  let offset=0;
  const state = {revision:0, savedRevision:0, displayed:0, error:null};

  async function start() {
    const {default:init, Session} = await import('./livepage.js');
    const [, manifest] = await Promise.all([init(), fetch('./sources.json').then(r => r.text())]);
    if (manifest.includes('.vue"')) ({compileVue} = await import('./sfc.js'));
    session = new Session(entry, manifest);
  }

  function sfc(path, source) { return JSON.stringify(compileVue(path, source)); }

  async function edit(edit, resume=0) {
    if (busy) throw Error('Edit in progress');
    busy = true;
    try {
      if (!session) await start();
      if (edit.base!==state.revision) throw Error('Revision conflict');
      const patch = JSON.parse(session.edit(JSON.stringify({...edit,base:resume?0:edit.base-offset}), sfc));
      if(resume)offset=resume-1;
      state.revision = patch.revision+offset;
      for(const name of Object.keys(edit.changes))overlay[name]=session.source(name)??null;
      state.error = patch.error ?? null;
      if (!state.error) {
        try {
          for (const [name, symbols] of Object.entries(patch.packages)) {
            const pkg = globalThis.__packages[name];
            if (!pkg || symbols.some(s => s !== '*' && !Object.hasOwn(pkg, s)))
              throw Error('Rebuild the dependency bundle for ' + name);
          }
          if (patch.css.includes('@tailwind')) patch.css = null;
          applyPatch(preview, patch);
          if (patch.css != null) document.querySelector('link[rel="stylesheet"]')?.remove();
          state.displayed = state.revision;
          if(resume)state.savedRevision=resume;
          else if(!patch.incomplete&&!edit.draft){
            const previous=JSON.parse(localStorage.getItem(key));
            if((previous?.revision??0)!==state.savedRevision)throw Error('Another tab saved this project. Reload before editing.');
            localStorage.setItem(key,JSON.stringify({revision:state.revision,changes:overlay}));
            state.savedRevision=state.revision;
          }
        } catch (err) {
          state.error = String(err);
        }
      }
      return {...state};
    } finally { busy = false; }
  }
  async function restore(){
    try {
      const saved=JSON.parse(localStorage.getItem(key));
      if(saved)await edit({base:0,changes:saved.changes},saved.revision);
    }catch(e){state.error=String(e);}
  }
  globalThis.livepage = {ready:restore(),edit:request=>edit(request), state: () => ({...state}),
    patch:()=>({base:0,changes:{...overlay}})};

}
