function attachEditor(preview, entry) {
  let session, compileVue, busy = false;
  const state = {revision:0, displayed:0, error:null};

  async function start() {
    const {default:init, Session} = await import('./livepage.js');
    const [, manifest] = await Promise.all([init(), fetch('./sources.json').then(r => r.text())]);
    if (manifest.includes('.vue"')) ({compileVue} = await import('./sfc.js'));
    session = new Session(entry, manifest);
  }

  function sfc(path, source) { return JSON.stringify(compileVue(path, source)); }

  async function edit(edit) {
    if (busy) throw Error('Edit in progress');
    busy = true;
    try {
      if (!session) await start();
      const patch = JSON.parse(session.edit(JSON.stringify(edit), sfc));
      state.revision = patch.revision;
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
        } catch (err) {
          state.error = String(err);
        }
      }
      return {...state};
    } finally { busy = false; }
  }
  globalThis.livepage = {edit, state: () => ({...state})};
}
