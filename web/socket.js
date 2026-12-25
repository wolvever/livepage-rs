const socket = new WebSocket('ws://' + location.host + '/events');
const viewer = new URLSearchParams(location.search).has('preview');
let bar;
if (viewer) {
  const host = document.createElement('div');
  document.body.append(host);
  const shadow = host.attachShadow({mode:'open'});
  shadow.innerHTML = `<style>
    aside{position:fixed;right:16px;bottom:16px;z-index:2147483647;display:flex;align-items:center;
      gap:14px;background:#16222c;color:white;border-radius:10px;box-shadow:0 4px 18px #0003;padding:10px 14px;font:500 13px/20px system-ui}
    span:before{content:"";display:inline-block;width:7px;height:7px;border-radius:50%;background:#5be4ac;margin:0 8px 1px 0}
  </style><aside><span role="status">Connecting</span></aside>`;
  bar = shadow.querySelector('span');
  socket.onclose = () => { bar.textContent = 'Disconnected'; };
}
let preview;
socket.onmessage = async ({data}) => {
  const message = JSON.parse(data);
  const frame = message.template ? await (await fetch('/template.json')).json() : message;
  if (frame.reload || !globalThis.__packages) return location.reload();
  preview ??= createPreview(frame.entry, frame.env);
  let error;
  try {
    applyPatch(preview, frame);
  } catch (err) {
    error = String(err);
    console.error(err);
  }
  const heading = document.querySelector('#root h1')?.textContent.trim().slice(0,240) ?? '';
  if (bar) bar.textContent = error ? 'Render failed' : 'Live · revision ' + frame.revision;
  socket.send(JSON.stringify({revision:frame.revision, error, heading}));
};
