const socket = new WebSocket('ws://' + location.host + '/events');
const viewer = new URLSearchParams(location.search).get('preview');
let bar, download;
if (viewer) {
  const host = document.createElement('div');
  document.body.append(host);
  const shadow = host.attachShadow({mode:'open'});
  shadow.innerHTML = `<style>
    aside{position:fixed;right:16px;bottom:16px;z-index:2147483647;display:flex;align-items:center;
      gap:14px;background:#16222c;color:white;border-radius:10px;box-shadow:0 4px 18px #0003;padding:10px 14px;font:500 13px/20px system-ui}
    span:before{content:"";display:inline-block;width:7px;height:7px;border-radius:50%;background:#5be4ac;margin:0 8px 1px 0}
    a{padding:5px 10px;border-radius:6px;text-decoration:none;background:#c9f5e6;color:#10392f;font-weight:650}
    a:hover{background:white}
  </style><aside><span role="status">Connecting</span><a download hidden>Download ZIP</a></aside>`;
  bar = shadow.querySelector('span');
  download = shadow.querySelector('a');
  socket.onclose = () => { bar.textContent = 'Disconnected'; download.hidden = true; };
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
  if (bar) {
    bar.textContent = error ? 'Render failed' : (frame.incomplete ? 'Draft' : 'Live') + ' · revision ' + frame.revision;
    download.hidden = Boolean(error || frame.incomplete);
    download.href = '/download/' + encodeURIComponent(viewer) + '/' + frame.revision;
  }
  socket.send(JSON.stringify({revision:frame.revision, error, heading}));
};
