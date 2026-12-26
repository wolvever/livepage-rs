function applyPatch(preview, frame) {
  const entries = Object.entries(frame.changes);
  for (const [path, unit] of entries) {
    if (unit && !unit.factory) {
      unit.factory = new Function('require', 'exports', '__env', unit.code + '\n//# sourceURL=livepage/' + path);
      delete unit.code;
    }
    if (entries.length === 1 && preview.refresh(path, unit)) return;
    preview.update(path, unit);
  }
  if (entries.length) preview.mount();
  const style = document.getElementById('style');
  if (frame.css != null && style.textContent !== frame.css) style.textContent = frame.css;
}
