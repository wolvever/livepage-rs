// Create one slot per editor. Give it only preview URLs, never owner tokens.
// The frame must stay mounted in its final container or Chrome navigates again.
export function previewSlot(container, initialUrl) {
  let current, spare;
  const view = container.ownerDocument.defaultView;
  function cancelPending() {
    view.removeEventListener('pagehide', cancelPending);
    discard(spare);
    spare = null;
  }
  function url(value) {
    const target = new URL(value, container.ownerDocument.baseURI);
    if (!['http:', 'https:'].includes(target.protocol)) throw Error('Expected an HTTP preview URL');
    return target.href;
  }
  function discard(handle) {
    handle?.cancel();
    handle?.frame.remove();
    handle?.cover.remove();
  }
  function warm(value) {
    const src = url(value);
    if (current?.src === src) {
      cancelPending();
      return current.loaded;
    }
    if (spare?.src === src) return spare.loaded;
    discard(spare);
    const frame = container.ownerDocument.createElement('iframe');
    frame.inert = true;
    frame.fetchPriority = 'high';
    frame.title = 'Live preview';
    frame.referrerPolicy = 'no-referrer';
    // A transparent cross-site frame may receive only one animation frame
    // per second. Keep a normal viewport behind the editor's loading surface.
    frame.style.cssText = 'display:block;width:100%;height:100%;border:0;position:absolute;inset:0;pointer-events:none';
    const cover = container.ownerDocument.createElement('div');
    cover.style.cssText = 'position:absolute;inset:0;background:Canvas;pointer-events:none';

    let cancel;
    const loaded = new Promise(resolve => {
      const origin = new URL(src).origin;
      const finish = ok => {
        view.removeEventListener('message', ready);
        frame.onload = null;
        resolve(ok);
      };
      function ready(event) {
        if (event.origin === origin && event.source === frame.contentWindow && event.data === 'livepage:ready') finish(true);
      }
      view.addEventListener('message', ready);
      cancel = () => finish(false);
      frame.onload = () => finish(true);
    });
    spare = {src, frame, cover, loaded, cancel};
    view.addEventListener('pagehide', cancelPending);
    frame.src = src;
    container.insertBefore(frame, current?.frame ?? null);
    container.insertBefore(cover, current?.frame ?? null);
    return loaded;
  }
  if (initialUrl != null) warm(initialUrl);
  return {
    warm,
    // Start the real app on intent. The editor still owns selection and focus.
    bind(control, value) {
      const src = url(value);
      const prepare = () => warm(src);
      const release = () => {
        if (spare?.src === src && !control.matches(':focus, :hover')) cancelPending();
      };
      control.addEventListener('pointerenter', prepare);
      control.addEventListener('pointerleave', release);
      control.addEventListener('blur', release);
      control.addEventListener('focus', prepare);
      return () => {
        control.removeEventListener('pointerenter', prepare);
        control.removeEventListener('pointerleave', release);
        control.removeEventListener('blur', release);
        control.removeEventListener('focus', prepare);
        if (spare?.src === src) cancelPending();
      };
    },
    get pending() { return spare?.frame; },
    open(value = spare?.src ?? current?.src) {
      if (value == null) throw Error('Expected a preview URL');
      const src = url(value);
      warm(src);
      if (current?.src === src) return current.frame;
      view.removeEventListener('pagehide', cancelPending);
      discard(current);
      current = spare;
      spare = null;
      current.frame.inert = false;
      current.cover.remove();
      current.frame.style.pointerEvents = 'auto';
      return current.frame;
    },
    close() {
      cancelPending();
      discard(current);
      current = null;
    }
  };
}
