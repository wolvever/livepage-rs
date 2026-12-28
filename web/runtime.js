function createPreview(entry, env, live = true) {
  const packages = globalThis.__packages;
  const factories = new Map();
  const cache = new Map();
  const parents = new Map();
  const components = new Map();
  let dispose;

  function invalidate(path) {
    components.delete(path);
    if (!cache.delete(path)) return;
    for (const parent of parents.get(path) ?? []) invalidate(parent);
  }

  function update(path, unit) {
    invalidate(path);
    for (const target of Object.values(factories.get(path)?.links ?? {})) parents.get(target)?.delete(path);
    if (!unit) {
      factories.delete(path);
      parents.delete(path);
      return;
    }
    factories.set(path, unit);
    for (const target of Object.values(unit.links ?? {})) {
      if (!parents.has(target)) parents.set(target, new Set());
      parents.get(target).add(path);
    }
  }

  const client = packages['react-dom/client'];
  function load(path, capture) {
    if (cache.has(path)) return cache.get(path);
    const {factory, links} = factories.get(path);
    const exports = {};
    cache.set(path, exports);
    try {
      factory(spec => {
        if (links?.[spec]) return load(links[spec]);
        if (spec === 'vue' && path === entry && capture?.vue)
          return {...packages.vue, createApp: capture.vue};
        if (spec === 'react-dom/client' && path === entry) {
          const createRoot = () => ({render(value) { capture(value); }});
          return {...client, createRoot, default: {...client.default, createRoot}};
        }
        if (!Object.hasOwn(packages, spec)) throw Error('Missing package ' + spec);
        return packages[spec];
      }, exports, env);
      if (live && factories.get(path).shape && Object.keys(exports).length === 1 &&
          typeof exports.default === 'function' && !exports.default.prototype?.isReactComponent &&
          /^[A-Z]/.test(exports.default.name) && packages.react?.useSyncExternalStore) {
        // Keep hook state only when Rust verified an identical non-text syntax shape.
        const listeners = new Set();
        const record = {render:exports.default, listeners};
        const subscribe = fn => { listeners.add(fn); return () => listeners.delete(fn); };
        const read = () => record.render;
        const initial = () => exports.default;
        const Live = props => packages.react.useSyncExternalStore(subscribe, read, initial)(props);
        components.set(path, record);
        const wrapped = {__esModule:true, default:Live};
        cache.set(path, wrapped);
        return wrapped;
      }
      return exports;
    } catch (err) {
      cache.delete(path);
      throw err;
    }
  }

  function refresh(path, unit) {
    const record = components.get(path);
    if (!record || !unit?.shape || factories.get(path)?.shape !== unit.shape) return false;
    const exports = {};
    unit.factory(spec => unit.links?.[spec] ? load(unit.links[spec]) : packages[spec], exports, env);
    const previous = record.render;
    record.render = exports.default;
    try {
      packages['react-dom'].flushSync(() => record.listeners.forEach(fn => fn()));
      factories.set(path, unit);
      return true;
    } catch (err) {
      record.render = previous;
      mount();
      throw err;
    }
  }

  function mount(hydrate = false) {
    const old = document.getElementById('root');
    const next = hydrate ? old : document.createElement('div');
    next.id = 'root';
    let cleanup, element;
    if (!hydrate) old.replaceWith(next);
    try {
      cache.delete(entry);
      let pending;
      const capture = value => {
        if (pending) pending(value);
        else element = value;
      };
      if (packages.vue && !entry.endsWith('.vue')) {
        capture.vue = (...args) => {
          const app = packages.vue.createApp(...args);
          const mount = app.mount;
          app.mount = (target, ...rest) => {
            if (target === '#app') {
              target = document.createElement('div');
              target.id = 'app';
              next.appendChild(target);
            }
            const vm = mount.call(app, target, ...rest);
            cleanup = () => app.unmount();
            return vm;
          };
          return app;
        };
      }
      const component = load(entry, capture).default;
      if (entry.endsWith('.vue')) {
        const app = hydrate ? packages.vue.createSSRApp(component) : packages.vue.createApp(component);
        app.config.errorHandler = e => { throw e; };
        cleanup = () => app.unmount();
        app.mount(next);
      } else if (client && element === undefined && !component && !cleanup) {
        // A lazy entry can call createRoot only after its import resolves.
        let root, active = true;
        pending = value => {
          if (!active) return;
          root ??= client.createRoot(next);
          root.render(value);
        };
        cleanup = () => { active = false; root?.unmount(); };
      } else if (element !== undefined || (!cleanup && entry.endsWith('x'))) {
        const tree = element ?? packages.react.createElement(component);
        const root = hydrate ? client.hydrateRoot(next, tree) : client.createRoot(next);
        cleanup = () => root.unmount();
        if (!hydrate) packages['react-dom'].flushSync(() => root.render(tree));
      } else if (!component && !cleanup && packages['react-dom']?.default?.unmountComponentAtNode) {
        // A React 16/17 entry can mount itself with ReactDOM.render().
        cleanup = () => packages['react-dom'].default.unmountComponentAtNode(next);
      } else if (!cleanup) {
        cleanup = component(next);
      }
    } catch (err) {
      next.replaceWith(old);
      if (typeof cleanup === 'function') cleanup();
      throw err;
    }
    if (typeof dispose === 'function') dispose();
    dispose = cleanup;
  }
  return {update, mount, refresh};
}
