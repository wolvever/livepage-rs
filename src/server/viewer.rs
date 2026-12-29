use super::*;
pub(super) async fn actions(
    Extension(app): Extension<Shared>,
    Path((key, id)): Path<(String, String)>,
    headers: HeaderMap,
    session: Option<Extension<access::SessionKey>>,
    ws: WebSocketUpgrade,
) -> Response {
    let allowed = match &session {
        Some(Extension(session)) => key == session.id && id == session.id,
        None => key == app.viewer && !id.starts_with('p') && id.len() <= 48,
    };
    if !allowed || !headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(128 * 1024)
        .max_frame_size(128 * 1024)
        .read_buffer_size(1024)
        .write_buffer_size(0)
        .on_upgrade(move |socket| async move {
            let (tx, rx) = tokio::sync::mpsc::channel::<Probe>(4);
            {
                let Ok(mut viewers) = app.viewers.lock() else {
                    return;
                };
                if viewers.contains_key(&id) || viewers.len() >= 32 {
                    return;
                }
                viewers.insert(id.clone(), Viewer { tx, report: None });
            }
            tokio::select! {
                ()=app.shutdown()=>{},
                ()=access::revoked(session)=>{},
                ()=probes(socket,&app,&id,rx)=>{}
            }
            if let Ok(mut viewers) = app.viewers.lock() {
                viewers.remove(&id);
            }
        })
}

pub(super) struct Viewer {
    pub tx: tokio::sync::mpsc::Sender<Probe>,
    pub report: Option<Value>,
}

// Reports can arrive at any time, including while an agent waits for an assertion.
// Only keep the last small report for this connection. Disconnect drops its data.
async fn receive(socket: &mut WebSocket, app: &App, id: &str) -> Option<Value> {
    loop {
        let Message::Text(text) = socket.recv().await?.ok()? else {
            return None;
        };
        let value: Value = serde_json::from_str(&text).ok()?;
        if !value.is_object() {
            return None;
        }
        if value["event"] != "diagnostics" {
            return Some(value);
        }
        if text.len() > 16384 || !value["issues"].is_array() || !value["revision"].is_u64() {
            continue;
        }
        app.viewers.lock().ok()?.get_mut(id)?.report = Some(value);
    }
}

async fn probes(
    mut socket: WebSocket,
    app: &App,
    id: &str,
    mut rx: tokio::sync::mpsc::Receiver<Probe>,
) {
    loop {
        let (query, reply) = tokio::select! {
            _message=receive(&mut socket,app,id)=>break,
            Some(pair)=rx.recv()=>pair
        };
        if reply.is_closed() {
            continue;
        }
        if socket
            .send(Message::Text(query.to_string().into()))
            .await
            .is_err()
        {
            break;
        }
        let Ok(Some(mut result)) =
            tokio::time::timeout(Duration::from_secs(20), receive(&mut socket, app, id)).await
        else {
            break;
        };
        result["viewer"] = json!(id);
        // The caller may have gone away. The matching reply is already
        // consumed, so the viewer can safely handle the next inspection.
        drop(reply.send(result));
    }
}

pub(super) async fn verify(app: &Shared, query: Value) -> Result<Value> {
    let revision = app.status().revision;
    anyhow::ensure!(query["base"] == revision, "revision conflict");
    let send = {
        let viewers = app
            .viewers
            .lock()
            .map_err(|_| anyhow!("viewer unavailable"))?;
        if let Some(name) = query["viewer"].as_str() {
            viewers.get(name).map(|v| v.tx.clone())
        } else if viewers.len() == 1 {
            viewers.values().next().map(|v| v.tx.clone())
        } else {
            None
        }
    }
    .ok_or_else(|| anyhow!("open a preview and select one viewer"))?;
    let (reply, rx) = tokio::sync::oneshot::channel();
    send.try_send((query, reply))
        .map_err(|_| anyhow!("viewer busy"))?;
    let mut result = tokio::time::timeout(Duration::from_secs(21), rx).await??;
    anyhow::ensure!(
        result["revision"] == revision && app.status().revision == revision,
        "viewer revision changed"
    );
    if let Some(anchor) = result.get("anchor").cloned() {
        let handle = Arc::clone(app);
        let mut located = tokio::task::spawn_blocking(move || {
            handle.change(EditorOp::Locate, json!({"base":revision,"target":anchor}))
        })
        .await??;
        result["target"] = located["target"].take();
        result["target"]["instances"] = result["anchor"]["instances"].clone();
        result["excerpt"] = located["excerpt"].take();
        result["location"] = located["location"].take();
    }
    Ok(result)
}

// Only the selected viewer pays for source markers. Never mutate cached production units.
pub(super) async fn mapped(
    Extension(app): Extension<Shared>,
    Path((key, rev)): Path<(String, u64)>,
    uri: Uri,
    session: Option<Extension<access::SessionKey>>,
) -> Response {
    if session.as_ref().map_or(key != app.viewer, |s| s.id != key) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let result = tokio::task::spawn_blocking(move || -> Result<Value> {
        let mut p = app
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?
            .project
            .clone();
        anyhow::ensure!(p.graph.draft.revision == rev, "revision conflict");
        let frame = p.frame.as_ref().ok_or_else(|| anyhow!("missing preview"))?;
        if let Some(site) = &frame.site {
            let path = uri.query().unwrap_or(&p.graph.entry);
            let source = site.get(path).ok_or_else(|| anyhow!("missing HTML"))?;
            anyhow::ensure!(
                p.graph.draft.text(path).as_deref() == Some(source.as_str()),
                "generated page, inspect the source directly"
            );
            let marked: Value =
                serde_json::from_str(&p.tools.run(json!({"mark":{(path):source}}))?)?;
            return Ok(json!({"revision":rev,"html":marked[path]}));
        }
        let sources: BTreeMap<_, _> = frame
            .view
            .modules
            .keys()
            .filter(|name| {
                name.ends_with('x')
                    || name.ends_with(".js")
                    || name.ends_with(".vue")
                    || crate::assets::document(name)
            })
            .map(|pname| (pname, p.graph.draft.text(pname)))
            .collect();
        let changes = serde_json::from_str(&p.tools.run(json!({"mark":sources}))?)?;
        p.graph.apply(&Edit { base: rev, changes })?;
        let mapped = p.render()?;
        Ok(json!({"revision":rev,"changes":mapped.view.delta(None)}))
    })
    .await;
    match result {
        Ok(Ok(frame)) => Json(frame).into_response(),
        Ok(Err(e)) => (StatusCode::CONFLICT, e.to_string()).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
