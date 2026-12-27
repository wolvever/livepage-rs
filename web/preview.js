// Create one slot per editor. Give it only preview URLs, never owner tokens.
// The frame must stay mounted in its final container or Chrome navigates again.
export function previewSlot(container) {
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
    frame.title = 'Live preview';
    frame.referrerPolicy = 'no-referrer';
    // A transparent cross-site frame may receive only one animation frame
    // per second. Keep a normal viewport behind the editor's loading surface.
    frame.style.cssText = 'display:block;width:100%;height:100%;border:0;position:absolute;inset:0;pointer-events:none';
    const cover = container.ownerDocument.createElement('div');
    cover.style.cssText = 'position:absolute;inset:0;background:Canvas;pointer-events:none';

    let cancel;
    const loaded = new Promise(resolve => {
      cancel = () => { frame.onload = null; resolve(false); };
      frame.onload = () => { frame.onload = null; resolve(true); };
    });
    spare = {src, frame, cover, loaded, cancel};
    view.addEventListener('pagehide', cancelPending);
    frame.src = src;
    container.insertBefore(frame, current?.frame ?? null);
    container.insertBefore(cover, current?.frame ?? null);
    return loaded;
  }
  return {
    warm,
    get pending() { return spare?.frame; },
    open(value) {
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
