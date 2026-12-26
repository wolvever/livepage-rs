// Direct task and directory links need only a revision signal. They never
// count as a mounted application and do not receive code or control messages.
use super::*;
use crate::{assets::document, project::Site};

pub(super) fn lookup<'a>(files: &'a Site, name: &str) -> Option<&'a Arc<String>> {
    if name.ends_with('/') {
        files
            .get(&format!("{name}index.html"))
            .or_else(|| files.get(&format!("{name}index.htm")))
    } else {
        files.get(name)
    }
}

pub(super) fn direct(app: &App, name: &str) -> Option<Response> {
    let latest = app.latest.borrow();
    let frame = latest.as_ref()?;
    let task = name.strip_prefix("tasks/").unwrap_or(name);
    let page = lookup(&frame.tasks, task).or_else(|| lookup(frame.site.as_ref()?, name))?;
    if !document(name) && !name.ends_with('/') {
        return Some(
            (
                [(header::CONTENT_TYPE, downloads::content(name))],
                downloads::site_bytes(name, page)?,
            )
                .into_response(),
        );
    }
    let html = format!(
        "{page}\n<script>(()=>{{const listen=()=>{{const ws=new WebSocket((location.protocol==='https:'?'wss://':'ws://')+location.host+'/events?document={}');ws.onmessage=()=>location.reload();ws.onclose=()=>setTimeout(listen,1000)}};listen()}})()</script>",
        frame.revision
    );
    Some(([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response())
}

pub(super) async fn notify(app: &App, mut socket: WebSocket, seen: u64) {
    let mut frames = app.latest.subscribe();
    loop {
        if frames
            .borrow_and_update()
            .as_ref()
            .is_some_and(|f| f.revision != seen)
        {
            drop(socket.send(Message::Text("reload".into())).await);
            break;
        }
        tokio::select! {
            next=frames.changed()=>if next.is_err(){break},
            _=socket.recv()=>break,
        }
    }
}
