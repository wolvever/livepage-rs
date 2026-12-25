const socket = new WebSocket('ws://' + location.host + '/events');
let preview;
socket.onmessage = ({data}) => {
  const frame = JSON.parse(data);
  if (frame.reload || !globalThis.__packages) return location.reload();
  preview ??= createPreview(frame.entry, frame.env);
  let error;
  try {
    applyPatch(preview, frame);
  } catch (err) {
    error = String(err);
    console.error(err);
  }
  socket.send(JSON.stringify({revision:frame.revision, error}));
};
