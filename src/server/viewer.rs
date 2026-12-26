use super::*;
pub(super) async fn actions(
    Extension(app): Extension<Shared>,
    Path((key, id)): Path<(String, String)>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if key != app.viewer
        || id.len() > 48
        || headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
            != Some(&format!("http://{}", app.host))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.on_upgrade(move |mut socket| async move{
        let(tx,mut rx)=tokio::sync::mpsc::channel::<Probe>(4);
        if let Ok(mut viewers)=app.viewers.lock(){viewers.insert(id.clone(),tx);}
        loop{
            tokio::select!{
                ()=app.shutdown()=>break,
                _message=socket.recv()=>break,
                Some((query,reply))=rx.recv()=>{
                    if socket.send(Message::Text(query.to_string().into())).await.is_err(){break;}
                    let Ok(Some(Ok(Message::Text(text))))=tokio::time::timeout(Duration::from_secs(20),socket.recv()).await else{break};
                    let Ok(result)=serde_json::from_str(&text) else{break};
                    if reply.send(result).is_err(){break;}
                }
            }
        }
        if let Ok(mut viewers)=app.viewers.lock(){viewers.remove(&id);}
    })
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
            viewers.get(name).cloned()
        } else if viewers.len() == 1 {
            viewers.values().next().cloned()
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
        let located = tokio::task::spawn_blocking(move || {
            handle.change("/locate", json!({"base":revision,"target":anchor}))
        })
        .await??;
        result["target"] = located["target"].clone();
        result["target"]["instances"] = result["anchor"]["instances"].clone();
        result["excerpt"] = located["excerpt"].clone();
    }
    Ok(result)
}

// Only the selected viewer pays for source markers. Never mutate cached production units.
pub(super) async fn mapped(
    Extension(app): Extension<Shared>,
    Path((key, rev)): Path<(String, u64)>,
    uri: Uri,
) -> Response {
    if key != app.viewer {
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
            .filter(|name| name.ends_with('x') || name.ends_with(".vue") || name.ends_with(".html"))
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
