use super::*;
use crate::interface::{Build, Lint, Preview, Read};
use axum::{http::Method, routing::put};
use tokio::{task::spawn_blocking, time::Instant};

pub(super) fn routes() -> Router {
    Router::new()
        .route("/v2/preview", post(preview))
        .route("/v2/lint", post(lint))
        .route("/v2/build", post(build))
        .route("/v2/source", get(read).patch(replace))
        .route(
            "/v2/viewers",
            post(
                |Extension(app): Extension<Shared>, Json(_): Json<Value>| async move {
                    access::pair(&app)
                },
            ),
        )
        .route("/v2/viewers/{id}", delete(access::unpair))
        .route(
            "/v2/editor/draft",
            post(editor).put(editor).delete(editor).get(diff),
        )
        .route("/v2/editor/targets", post(editor))
        .route("/v2/editor/actions", post(editor))
        .route("/v2/editor/files", put(editor))
        .route("/v2/editor/comments", post(editor))
        .route("/v2/editor/source.zip", get(source_archive))
}

fn bad(msg: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({"error":msg}))).into_response()
}
fn conflict(msg: &str) -> Response {
    (StatusCode::CONFLICT, Json(json!({"error":msg}))).into_response()
}
fn stale(app: &App, base: u64) -> Response {
    stale_receipt(app, base, None)
}

fn stale_receipt(app: &App, base: u64, actions: Option<&Value>) -> Response {
    let s = app.status();
    let mut value = json!({"code":"stale_revision","error":format!("Expected r{base}, found r{}. Run livepage preview.",s.revision),
        "base":base,"revision":s.revision,"savedRevision":s.saved,"started":false,"completed":0});
    if let Some(receipt) = actions {
        value["started"] = receipt["started"].clone();
        value["completed"] = receipt["completed"].clone();
        value["error"] = json!(format!(
            "Preview changed from r{base} to r{}. Inspect state before repeating actions.",
            s.revision
        ));
    }
    (StatusCode::CONFLICT, Json(value)).into_response()
}

async fn read(Extension(app): Extension<Shared>, uri: Uri) -> Response {
    let mut input = json!({});
    for (key, value) in form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes()) {
        if input.get(key.as_ref()).is_some() {
            return bad("duplicate source parameter");
        }
        input[key.as_ref()] = if key == "offset" {
            let Ok(offset) = value.parse::<usize>() else {
                return bad("invalid offset");
            };
            json!(offset)
        } else {
            json!(value)
        };
    }
    let Ok(q) = serde_json::from_value::<Read>(input) else {
        return bad("expected path and optional offset");
    };
    answer(
        spawn_blocking(move || {
            app.project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?
                .project
                .inspect(q.path.as_deref(), q.offset.unwrap_or_default())
        })
        .await,
    )
}

async fn replace(Extension(app): Extension<Shared>, Json(input): Json<Value>) -> Response {
    if input.get("draft").is_some() || input.get("dryRun").is_some() {
        return bad("use the editor for drafts");
    }
    let (req, _) = match edit::Request::parse(input) {
        Ok(v) => v,
        Err(e) => return bad(&e.to_string()),
    };
    answer(spawn_blocking(move || app.edit_file(req, edit::Mode::Source)).await)
}

async fn preview(Extension(app): Extension<Shared>, Json(input): Json<Value>) -> Response {
    let Ok(q) = Preview::deserialize(&input) else {
        return bad("invalid preview parameters");
    };
    // A pending read must not retain a deleted workspace for its full
    // wait budget. Actions need their completion receipt even on close.
    if app.template.is_some() && q.steps.is_none() {
        tokio::select! {
            biased;
            () = app.shutdown() => return StatusCode::GONE.into_response(),
            result = preview_open(Arc::clone(&app), input, q) => return result,
        }
    }
    preview_open(app, input, q).await
}

async fn preview_open(app: Shared, input: Value, q: Preview) -> Response {
    let sandbox = q.sandbox == Some(true) || q.viewport.is_some() || q.reload == Some(true);
    if let Some([w, h]) = q.viewport
        && (w == 0 || h == 0 || w > 4096 || h > 4096 || w * h > 8_000_000)
    {
        return bad("viewport requires 1-4096 pixels per side and at most 8 MP");
    }
    if let Some(steps) = &q.steps
        && (!sandbox || steps.is_empty() || steps.len() > 16 || steps.iter().any(|s| !s.valid()))
    {
        return bad("use sandbox:true with 1-16 click or fill steps");
    }
    if sandbox && q.viewer.is_some() {
        return bad("choose sandbox or viewer");
    }
    let shot = q.screenshot == Some(true);
    if shot && q.viewer.is_some() {
        return bad("screenshots use the sandbox. Omit viewer");
    }
    let inspect = sandbox
        || shot
        || q.selector.is_some()
        || q.viewer.is_some()
        || q.expect.is_some()
        || q.route.is_some();
    let wait = q
        .wait_ms
        .unwrap_or(if q.after.is_some() || q.expect.is_some() {
            2000
        } else {
            0
        });
    if wait > 5000 {
        return bad("waitMs exceeds 5000");
    }
    let deadline = Instant::now() + Duration::from_millis(wait);
    let mut base = q.base;
    if let Some(after) = &q.after {
        if !valid_name(&after.path)
            || after.sha256.len() != 64
            || !after.sha256.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return bad("after requires a source path and SHA-256");
        }
        // Subscribe before reading. Recheck only on a new revision, even with many viewers.
        let mut seen = None;
        loop {
            let changed = app.changed.notified();
            tokio::pin!(changed);
            let (rev, pending) = {
                let status = app.status();
                let bytes = status
                    .committing
                    .as_ref()
                    .and_then(|files| files.get(&after.path))
                    .and_then(Clone::clone);
                (status.revision, bytes)
            };
            if seen != Some(rev) {
                let handle = Arc::clone(&app);
                let path = after.path.clone();
                let reconcile =
                    (seen.is_none() && app.flush.get().is_some()).then(|| after.sha256.clone());
                // A dispatch can be holding the project lock for rendering
                // when the query arrives. Wake on publication, before FULL sync.
                let early = sandbox
                    && q.steps.is_none()
                    && !shot
                    && q.reload != Some(true)
                    && q.route.is_none();
                let snapshot = spawn_blocking(move || {
                    if early && let Some(text) = pending {
                        return Some((rev, crate::project::sha256(&text)));
                    }
                    let w = handle.project.lock().ok()?;
                    let d = &w.project.graph.draft;
                    // A watcher can lag or lose events. Route a hash-pinned
                    // hint through the same batch as any pending helpers.
                    if let Some(hash) = reconcile
                        && (w.latest() || w.disk_pending)
                        && !d
                            .sha256(&path)
                            .is_some_and(|h| h.eq_ignore_ascii_case(&hash))
                        && let Some(tx) = handle.flush.get()
                    {
                        let root = w
                            .checkout
                            .as_ref()
                            .map_or(w.project.root.as_path(), |dir| dir.path());
                        drop(tx.send(files::Notice::After(root.join(&path), hash)));
                    }
                    Some((d.revision, d.sha256(&path)?.to_owned()))
                });
                let result = tokio::select! {
                    result=snapshot=>result,
                    ()=&mut changed, if early && Instant::now()<deadline=>continue,
                };
                if let Ok(Some((revision, hash))) = result
                    && hash.eq_ignore_ascii_case(&after.sha256)
                {
                    if let Some(expected) = base
                        && revision != expected
                    {
                        return stale(&app, expected);
                    }
                    base = Some(revision);
                    break;
                }
                seen = Some(rev);
            }
            if tokio::time::timeout_at(deadline, changed).await.is_err() {
                return conflict("file hash did not reach the preview before the deadline");
            }
        }
    }
    // An empty project can receive its first file while the assertion is pending.
    if q.expect.is_some() && base.is_none() {
        loop {
            let changed = app.changed.notified();
            if !app.status().waiting || tokio::time::timeout_at(deadline, changed).await.is_err() {
                break;
            }
        }
    }
    let mut query = input;
    if sandbox {
        query["sandbox"] = json!(true);
    }
    loop {
        let live = !sandbox && app.status().clients > 0;
        let receipt = if (!inspect && q.after.is_none())
            || (live && !shot && (q.after.is_some() || q.expect.is_some()))
        {
            deadline.saturating_duration_since(Instant::now())
        } else {
            Duration::ZERO
        };
        let fields = if inspect {
            PreviewFields::Inspection
        } else {
            PreviewFields::Status
        };
        let summary = app.preview(receipt, fields).await;
        if let Some(base) = base
            && summary["revision"] != base
        {
            return stale(&app, base);
        }
        if !inspect {
            return Json(summary).into_response();
        }
        let revision = summary["revision"].as_u64().unwrap_or_default();
        query["base"] = json!(revision);
        if q.expect.is_some() {
            query["waitMs"] = json!(
                deadline
                    .saturating_duration_since(Instant::now())
                    .as_millis()
            );
        }
        if base.is_some() || q.expect.is_none() || q.steps.is_some() {
            return examine(app, query, Some(summary)).await;
        }
        // An unpinned assertion follows edits that arrived while the tab was waiting.
        let result = examine(Arc::clone(&app), query, Some(summary)).await;
        if app.status().revision == revision || Instant::now() >= deadline {
            return result;
        }
        query = json!(q);
        if sandbox {
            query["sandbox"] = json!(true);
        }
    }
}

async fn lint(Extension(app): Extension<Shared>, Json(input): Json<Value>) -> Response {
    let Ok(q) = Lint::deserialize(&input) else {
        return bad("invalid lint parameters");
    };
    if q.severity
        .as_deref()
        .is_some_and(|s| !matches!(s, "all" | "warning" | "error"))
    {
        return bad("invalid lint severity");
    }
    examine(app, json!(q), None).await
}
// Local files can reach the sandbox before SQLite completes its FULL sync.
// Only a successful commit may advance the saved revision in the receipt.
async fn checkpoint(app: &App, revision: u64) -> (u64, Option<String>) {
    loop {
        let changed = app.changed.notified();
        {
            let status = app.status();
            if status.revision != revision || status.committing.is_none() {
                return (status.saved, status.error.clone());
            }
        }
        changed.await;
    }
}

async fn examine(app: Shared, mut query: Value, summary: Option<Value>) -> Response {
    let (mut revision, mut saved, error) = {
        let status = app.status();
        if status.waiting {
            return Json(json!({"ok":false,"error":"waiting for index.html, App.tsx or App.vue","revision":status.revision})).into_response();
        }
        (status.revision, status.saved, status.error.clone())
    };
    let pinned = query["base"].as_u64();
    if let Some(base) = pinned
        && base != revision
    {
        return stale(&app, base);
    }
    if let Some(error) = error {
        return Json(json!({"ok":false,"error":error,"revision":revision,"savedRevision":saved}))
            .into_response();
    }
    query["base"] = json!(revision);
    let confirm = query.get("after").is_some() && saved != revision;
    let steps = query.get("steps").is_some();
    let result = if summary.is_some() {
        let live = app.viewers.lock().is_ok_and(|v| !v.is_empty());
        if query["sandbox"] != true
            && query["screenshot"] != true
            && (live || query.get("viewer").is_some())
        {
            query["action"] = json!("page");
            verify(&app, query).await
        } else {
            #[cfg(unix)]
            {
                let Some(page) = app.page() else {
                    return stale(&app, revision);
                };
                crate::inspector::inspect(page, query).await
            }
            #[cfg(not(unix))]
            {
                Err(anyhow!("sandbox Chrome requires Unix"))
            }
        }
    } else {
        let handle = Arc::clone(&app);
        let checked = tokio::task::spawn_blocking(move || {
            let (root, overlay, current) = {
                let w = handle
                    .project
                    .lock()
                    .map_err(|_| anyhow!("project unavailable"))?;
                anyhow::ensure!(
                    w.latest() && pinned.is_none_or(|base| w.saved == base),
                    "save a complete revision before linting"
                );
                (
                    w.project.root.to_owned(),
                    (w.pool && w.saved != 0).then(|| w.project.clone()),
                    w.saved,
                )
            };
            // A file watcher can finish saving between the status read and
            // the lock. Bind an unpinned lint to the saved input it checks.
            query["base"] = json!(current);
            crate::diagnostics::check(&root, overlay.as_ref(), &query).map(|value| (current, value))
        })
        .await
        .map_err(anyhow::Error::from)
        .and_then(|r| r);
        checked.map(|(current, value)| {
            revision = current;
            saved = current;
            value
        })
    };
    if confirm {
        let (committed, failure) = checkpoint(&app, revision).await;
        if let Some(error) = failure
            && app.status().revision == revision
        {
            return Json(
                json!({"ok":false,"error":error,"revision":revision,"savedRevision":committed}),
            )
            .into_response();
        }
        saved = committed;
    }
    match result {
        Ok(mut value)
            if app.status().revision == revision
                && value.get("revision").is_none_or(|v| v == revision) =>
        {
            value["revision"] = json!(revision);
            value["savedRevision"] = json!(saved);
            if let Some(mut summary) = summary {
                if value["ok"] == true {
                    super::builds::schedule(&app, revision);
                }
                if summary["buildReady"] == true {
                    value["buildReady"] = Value::Bool(true);
                }
                for key in ["url", "ready", "clients", "viewers", "heading", "engine"] {
                    value[key] = summary[key].take();
                }
                if value["viewer"].is_null() {
                    value["browserSession"] = json!("sandbox");
                }
            }
            Json(value).into_response()
        }
        Ok(value) => stale_receipt(&app, revision, steps.then_some(&value)),
        Err(e) if steps => {
            let message = format!("{e}. Inspect before repeating actions.");
            let body = json!({"error":message, "started":null, "completed":null});
            (StatusCode::CONFLICT, Json(body)).into_response()
        }
        Err(e) => conflict(&e.to_string()),
    }
}

async fn recover(mut pressure: impl FnMut() -> bool, interval: Duration) -> bool {
    for _ in 0..8 {
        if !pressure() {
            return true;
        }
        tokio::time::sleep(interval).await;
    }
    !pressure()
}

#[cfg(test)]
#[tokio::test]
async fn retry_only_after_memory_recovers() {
    let mut samples = 0;
    assert!(
        recover(
            || {
                samples += 1;
                samples < 3
            },
            Duration::ZERO
        )
        .await
    );
    assert_eq!(samples, 3);
    assert!(!recover(|| true, Duration::ZERO).await);
}

async fn build(
    Extension(app): Extension<Shared>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Response {
    let zip = headers
        .get(header::ACCEPT)
        .is_some_and(|s| s == "application/zip");
    if zip {
        if !input.as_object().is_some_and(|o| {
            o.keys()
                .all(|k| matches!(k.as_str(), "base" | "baseUrl" | "vite" | "web"))
        }) || input.get("base").is_some_and(|b| !b.is_u64())
            || input
                .get("baseUrl")
                .is_some_and(|v| !(v.is_null() || v.is_string()))
            || ["web", "vite"]
                .iter()
                .any(|k| input.get(*k).is_some_and(|v| !v.is_boolean()))
        {
            return bad("invalid archive options");
        }
        let revision = app.status().revision;
        let export = move || -> Result<Option<Bytes>> {
            let mut project = {
                let w = app
                    .project
                    .lock()
                    .map_err(|_| anyhow!("project unavailable"))?;
                if let Some(error) = &app.status().error {
                    anyhow::bail!("{error}")
                }
                anyhow::ensure!(
                    w.latest()
                        && !w.project.waiting
                        && w.saved == revision
                        && input.get("base").is_none_or(|v| v == w.saved),
                    "save a complete entry before building"
                );
                if crate::limits::pressure() {
                    let release = crate::bundle::existing(&w.project, &input)?;
                    drop(w);
                    let Some(release) = release else {
                        return Ok(None);
                    };
                    return release.bounded_archive(crate::limits::available_mib());
                }
                w.project.clone()
            };
            crate::bundle::archive(&mut project, &input).map(Some)
        };
        let work = if crate::limits::pressure() {
            let first = spawn_blocking(export.clone()).await;
            if matches!(first, Ok(Ok(None))) {
                // A previous compiler may still be retiring. Park at most
                // one request, without a workspace lock or blocking thread.
                // Recheck the budget and the same revision before building.
                static WAIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
                let Ok(_permit) = WAIT.try_acquire() else {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                };
                if !recover(crate::limits::pressure, Duration::from_millis(250)).await {
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                spawn_blocking(export).await
            } else {
                first
            }
        } else {
            spawn_blocking(export).await
        };
        return match work {
            Ok(Ok(Some(bytes))) => {
                ([(header::CONTENT_TYPE, "application/zip")], bytes).into_response()
            }
            Ok(Ok(None)) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
            Ok(Err(e)) => conflict(&e.to_string()),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
    }
    let Ok(q) = Build::deserialize(&input) else {
        return bad("expected optional base, mode and since");
    };
    let rev = app.status().revision;
    if let Some(base) = q.base
        && base != rev
    {
        return stale(&app, base);
    }
    answer(spawn_blocking(move || build_manifest(&app, q, rev)).await)
}

fn build_manifest(app: &App, q: Build, rev: u64) -> Result<Value> {
    let mode = q.mode.as_deref().unwrap_or("client");
    anyhow::ensure!(
        matches!(
            mode,
            "client" | "static" | "hydrate" | "chunks" | "web" | "vite"
        ),
        "unknown build mode"
    );
    let cached = app.cached_pin(rev, mode);
    let (project, db, id) = {
        let w = app
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        anyhow::ensure!(rev == w.project.graph.draft.revision, "revision conflict");
        anyhow::ensure!(
            w.latest() && !w.project.waiting,
            "save a complete entry before building"
        );
        (
            cached.is_none().then(|| w.project.clone()),
            Arc::clone(&w.db),
            w.id.clone(),
        )
    };
    // A receipt belongs to one workspace session and output mode. Read only its hashes.
    let key = &app.viewer;
    let prefix = format!("{}-{mode}-", &blake3::hash(key.as_bytes()).to_hex()[..16]);
    let receipt = format!("{prefix}{rev}");
    let unchanged = cached.is_some() && q.since.as_ref() == Some(&receipt);
    let known = if let Some(since) = q.since.filter(|_| !unchanged) {
        let previous = since
            .strip_prefix(&prefix)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| anyhow!("unknown build ID for this session and mode"))?;
        Release::index(&db, &id, previous, mode)?
    } else {
        BTreeMap::new()
    };
    let release = if let Some(mut project) = project {
        let output = project.output(rev, mode)?;
        app.pin_release(&db, &id, rev, mode, &output)?;
        output
    } else {
        cached.ok_or_else(|| anyhow!("missing build output"))?
    };
    let changed = if unchanged {
        BTreeMap::new()
    } else {
        release.delta(&known)
    };
    let removed: Vec<_> = known.keys().filter(|k| release.hash(k).is_err()).collect();
    let host = &app.host;
    let suffix = if mode == "client" {
        String::new()
    } else {
        format!("?mode={mode}")
    };
    let mut value = json!({"revision":rev,"mode":mode,"id":receipt,
            "changed":changed.keys().collect::<Vec<_>>(),"removed":removed,
            "previewUrl":app.preview_url(),"reviewUrl":format!("http://{host}/review/{key}/{rev}/{mode}/index.html"),
            "downloadUrl":format!("http://{host}/download/{key}/{rev}{suffix}")});
    if q.manifest == Some(true) {
        value["files"] = release.manifest();
    }
    Ok(value)
}

async fn diff(Extension(app): Extension<Shared>) -> Response {
    answer(
        spawn_blocking(move || {
            let w = app
                .project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?;
            w.changes(w.project.graph.draft.revision)
        })
        .await,
    )
}

async fn editor(
    Extension(app): Extension<Shared>,
    method: Method,
    uri: Uri,
    Json(input): Json<Value>,
) -> Response {
    let route = uri.path();
    if route == "/v2/editor/files" {
        #[derive(Deserialize)]
        struct Files {
            paths: Vec<String>,
        }
        let Ok(files) = serde_json::from_value::<Files>(input) else {
            return bad("expected paths");
        };
        return answer(spawn_blocking(move || app.files(&files.paths)).await);
    }
    if route == "/v2/editor/draft"
        && method == Method::POST
        && input.get("target").is_none()
        && input.get("path").is_some()
    {
        let (req, mode) = match edit::Request::parse(input) {
            Ok(v) => v,
            Err(e) => return bad(&e.to_string()),
        };
        return answer(spawn_blocking(move || app.edit_file(req, mode)).await);
    }
    if !input["base"].is_u64() {
        return bad("missing base revision");
    }
    if route == "/v2/editor/actions" {
        return match verify(&app, input).await {
            Ok(value) => Json(value).into_response(),
            Err(e) => conflict(&e.to_string()),
        };
    }
    if route == "/v2/editor/comments" {
        return answer(spawn_blocking(move || comments(&app, input)).await);
    }
    let op = match (route, method) {
        ("/v2/editor/targets", _) => EditorOp::Locate,
        (_, Method::PUT) => EditorOp::Save,
        (_, Method::DELETE) => EditorOp::Restore,
        _ => {
            let visual = input.get("target").is_some();
            let allowed = |key: &str| {
                matches!(key, "base" | "draft" | "dryRun" | "changes")
                    || (visual && matches!(key, "target" | "path" | "field" | "value" | "scope"))
            };
            if visual == input.get("changes").is_some()
                || input
                    .as_object()
                    .is_some_and(|o| o.keys().any(|k| !allowed(k)))
            {
                return bad("expected base with changes or target");
            }
            EditorOp::Apply
        }
    };
    let response = answer(spawn_blocking(move || app.change(op, input)).await);
    #[cfg(feature = "bench-nfs")]
    crate::nfs::report("edit");
    response
}
fn comments(app: &App, input: Value) -> Result<Value> {
    let rev = input["base"]
        .as_u64()
        .ok_or_else(|| anyhow!("missing base"))?;
    let workspace = app
        .project
        .lock()
        .map_err(|_| anyhow!("project unavailable"))?;
    let db = Arc::clone(&workspace.db);
    let id = workspace.id.to_owned();
    drop(workspace);
    let conn = store::lock(&db)?;
    anyhow::ensure!(
        conn.prepare_cached("SELECT 1 FROM pins WHERE id=? AND rev=?")?
            .exists(rusqlite::params![id, rev])?,
        "build a review first"
    );
    if let Some(comment) = input.get("comment") {
        anyhow::ensure!(
            comment["text"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty())
                && comment.to_string().len() <= 1 << 20,
            "invalid comment"
        );
        conn.execute(
            "INSERT INTO notes VALUES(?,?,?)",
            rusqlite::params![id, rev, comment.to_string()],
        )?;
    }
    let mut stmt =
        conn.prepare_cached("SELECT body FROM notes WHERE id=? AND rev=? ORDER BY rowid")?;
    let mut notes = Vec::new();
    for row in stmt.query_map(rusqlite::params![id, rev], |r| r.get::<_, String>(0))? {
        notes.push(serde_json::from_str::<Value>(&row?)?);
    }
    Ok(json!({"revision":rev,"comments":notes}))
}
async fn source_archive(Extension(app): Extension<Shared>) -> Response {
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let w = app
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        anyhow::ensure!(w.saved == w.project.graph.draft.revision, "unsaved draft");
        let mut sources = w.project.checkout();
        drop(w);
        sources.retain(|name, _| !name.starts_with('.'));
        app.objects.include(&mut sources, "public/")?;
        Release::zip(&sources)
    })
    .await;
    match bytes {
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, "application/zip"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=source.zip",
                ),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::CONFLICT.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(flavor = "current_thread")]
    async fn missed_event_requires_matching_disk_bytes() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().canonicalize()?;
        let path = dir.join("index.html");
        fs::write(&path, "<h1>Before</h1>")?;
        let project = Project::open(dir, "index.html".into())?;
        let (workspace, error) = local(project, Storage::Local, None)?;
        let app = App::new(workspace, "127.0.0.1:1234".into(), "test", None, error)?;
        files::without_notifications(&app);
        let next = "<h1>After</h1>";
        fs::write(&path, next)?;
        let read = |text: &str, wait: u64| {
            preview(
                Extension(Arc::clone(&app)),
                Json(
                    json!({"after":{"path":"index.html","sha256":crate::project::sha256(text)},"waitMs":wait}),
                ),
            )
        };
        assert_eq!(read("stale", 10).await.status(), StatusCode::CONFLICT);
        assert_eq!(app.status().revision, 0);
        assert_eq!(read(next, 1000).await.status(), StatusCode::OK);
        assert_eq!(app.status().saved, 1);
        app.refresh(
            &files::Batch {
                paths: BTreeSet::from([path]),
                ..Default::default()
            },
            None,
        )?;
        assert_eq!(app.status().revision, 1);

        let (request, mode) = edit::Request::parse(json!({
            "path":"index.html", "old":"After", "new":"Draft", "draft":true
        }))?;
        app.edit_file(request, mode)?;
        assert_eq!(read(next, 10).await.status(), StatusCode::CONFLICT);
        assert_eq!(app.status().revision, 2);
        assert_eq!(app.status().saved, 1);
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn watcher_receipts_wait_for_sqlite_and_report_commit_failure() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().canonicalize()?;
        let path = dir.join("index.html");
        fs::write(&path, "<h1>Before</h1>")?;
        let project = Project::open(dir, "index.html".into())?;
        let (workspace, error) = local(project, Storage::Local, None)?;
        let db = Arc::clone(&workspace.db);
        let app = App::new(workspace, "127.0.0.1:1234".into(), "test", None, error)?;
        let (ready, locked) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let hold = spawn_blocking(move || -> Result<()> {
            let conn = store::lock(&db)?;
            assert_eq!(
                conn.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0))?,
                2
            );
            conn.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON versions BEGIN SELECT RAISE(ABORT,'test failure'); END;")?;
            let _ = ready.send(());
            wait.recv_timeout(Duration::from_secs(5))?;
            Ok(())
        });
        locked.await?;
        fs::write(&path, "<h1>Updated</h1>")?;
        let writer = Arc::clone(&app);
        let mut frame = app.latest.subscribe();
        let commit = spawn_blocking(move || {
            writer.refresh(
                &files::Batch {
                    paths: BTreeSet::from([path]),
                    ..Default::default()
                },
                None,
            )
        });
        tokio::time::timeout(Duration::from_secs(3), frame.changed()).await??;
        assert_eq!(app.status().revision, 1);
        assert_eq!(app.status().saved, 0);
        assert!(
            tokio::time::timeout(Duration::from_millis(10), checkpoint(&app, 1))
                .await
                .is_err()
        );
        release.send(())?;
        hold.await??;
        commit.await??;
        let (saved, error) = checkpoint(&app, 1).await;
        assert_eq!(saved, 0);
        assert!(error.is_some_and(|msg| msg.contains("test failure")));

        // An editor can take over a failed disk save. A hash hint for the
        // previous bytes must not replace or commit the new draft.
        files::without_notifications(&app);
        let (request, mode) = edit::Request::parse(json!({
            "path":"index.html","old":"Updated","new":"Draft","draft":true
        }))?;
        app.edit_file(request, mode)?;
        let response=preview(Extension(Arc::clone(&app)),Json(json!({
            "after":{"path":"index.html","sha256":crate::project::sha256("<h1>Updated</h1>")},"waitMs":50
        }))).await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert_eq!(app.status().revision, 2);
        assert_eq!(app.status().saved, 0);
        Ok(())
    }
}
