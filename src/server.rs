use crate::store::{Origin, Session, Storage};
mod access;
pub mod dev;
mod downloads;
mod edit;
mod files;
use downloads::{asset, download, review, site_file};
pub mod site;
mod viewer;
use crate::project::{CLIENT, Frame, HTML, Project, RUNTIME, environment, source_root};
use crate::release::Release;
use crate::store::{self, Database, Workspace};
use anyhow::{Result, anyhow};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, Uri, header},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
};
use livepage_rs::{Change, Edit, MAX_BYTES, valid_name};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{Notify, watch};
use tower_layer::Layer;
use viewer::{actions, mapped, verify};

#[derive(Default, Serialize)]
struct Status {
    #[serde(rename = "savedRevision")]
    saved: u64,
    waiting: bool,
    revision: u64,
    displayed: Option<u64>,
    error: Option<String>,
    clients: usize,
    #[serde(skip)]
    heading: Option<String>,
}

type Probe = (Value, tokio::sync::oneshot::Sender<Value>);
struct Template {
    wire: Bytes,
    script: std::sync::OnceLock<Bytes>,
    files: once_cell::sync::OnceCell<files::Hub>,
}

const SOCKET: &str = include_str!("../web/socket.js");

fn client() -> String {
    format!("{RUNTIME}\n{CLIENT}\nlet first;\n{SOCKET}")
}

// Emit the initial factories as normal JavaScript once. Chrome can parse them lazily.
// The existing JSON snapshot remains available to protocol clients.
fn bootstrap(frame: &Frame) -> Result<Bytes> {
    use std::fmt::Write;
    let mut js = format!("{RUNTIME}\n{CLIENT}\n");
    let metadata = json!({"entry":frame.entry,"revision":frame.revision,"incomplete":frame.incomplete,
            "env":environment(),"css":frame.css});
    writeln!(js, "let first={metadata}; first.changes={{}};")?;
    for (path, patch) in frame.view.delta(None) {
        if let Some(unit) = patch {
            writeln!(
                js,
                "first.changes[{}]={{shape:{},links:{},factory(require,exports,__env){{\n{}\n}}}};",
                serde_json::to_string(path)?,
                serde_json::to_string(unit.shape)?,
                serde_json::to_string(&unit.links)?,
                unit.code
            )?;
        }
    }
    js.push_str(SOCKET);
    Ok(Bytes::from(js))
}

fn client_script(app: &App) -> Bytes {
    let frame = app.latest.borrow().clone();
    let Some(frame) = frame.filter(|f| f.site.is_none()) else {
        return Bytes::from(client());
    };
    let build = || match bootstrap(&frame) {
        Ok(script) => script,
        Err(e) => {
            eprintln!("initial script: {e}");
            Bytes::from(client())
        }
    };
    if let Some(template) = &app.template
        && frame.revision == 0
    {
        return template.script.get_or_init(build).clone();
    }
    build()
}

struct App {
    access: access::Access,
    viewers: Mutex<BTreeMap<String, tokio::sync::mpsc::Sender<Probe>>>,
    project: Mutex<Workspace>,
    latest: watch::Sender<Option<Arc<Frame>>>,
    status: Mutex<Status>,
    assets: Arc<crate::project::Site>,
    entry: String,
    bearer: String,
    viewer: String,
    host: String,
    template: Option<Arc<Template>>,
    closed: watch::Sender<bool>,
    changed: Notify,
}

type Shared = Arc<App>;

impl App {
    fn new(
        workspace: Workspace,
        host: String,
        secret: &str,
        template: Option<Arc<Template>>,
        error: Option<String>,
    ) -> Result<Shared> {
        let project = &workspace.project;
        let saved = workspace.saved;
        let waiting = project.waiting;
        let revision = project.graph.draft.revision;
        Ok(Arc::new(Self {
            access: access::Access::new(&host)?,
            viewers: Mutex::default(),
            assets: Arc::clone(&project.assets),
            entry: project.graph.entry.to_owned(),
            latest: watch::channel(project.frame.clone()).0,
            project: Mutex::new(workspace),
            status: Mutex::new(Status {
                error,
                saved,
                waiting,
                revision,
                ..Status::default()
            }),
            bearer: format!("Bearer {secret}"),
            viewer: token()?,
            host,
            template,
            closed: watch::channel(false).0,
            changed: Notify::new(),
        }))
    }

    async fn shutdown(&self) {
        let mut rx = self.closed.subscribe();
        if let Err(err) = rx.wait_for(|closed| *closed).await {
            eprintln!("shutdown: {err}");
        }
    }

    fn status(&self) -> std::sync::MutexGuard<'_, Status> {
        self.status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn publish(&self, w: &mut Workspace, save: Option<Origin>) -> Result<Value> {
        let result = w.render_checked();
        if let Ok(frame) = &result {
            // A local watcher has already read the new bytes from disk. Show
            // them while checkpointing. API and pool saves still commit first.
            if save == Some(Origin::Watcher) && !w.pool && !frame.incomplete {
                {
                    let mut status = self.status();
                    status.waiting = false;
                    status.revision = frame.revision;
                    status.error = None;
                }
                self.latest.send_replace(Some(Arc::clone(frame)));
                let saved = w.save(Origin::Watcher);
                let mut status = self.status();
                status.saved = w.saved;
                if let Err(e) = saved {
                    status.error = Some(format!("checkpoint failed: {e}"));
                }
                self.changed.notify_waiters();
                return Ok(json!(*status));
            }
            if let Some(origin) = save
                && !frame.incomplete
            {
                w.save(origin)?;
            }
            self.latest.send_replace(Some(Arc::clone(frame)));
        }
        let mut status = self.status();
        status.waiting = w.project.waiting;
        status.saved = w.saved;
        status.revision = w.project.graph.draft.revision;
        status.error = result.err().map(|e| e.to_string());
        self.changed.notify_waiters();
        Ok(json!(*status))
    }

    fn preview_url(&self) -> String {
        format!("http://{}/?preview={}", self.host, self.viewer)
    }

    async fn preview(&self, wait: Duration) -> Value {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            let changed = self.changed.notified();
            {
                let status = self.status();
                let ready = status.clients > 0
                    && status.error.is_none()
                    && status.displayed == Some(status.revision)
                    && status.heading.is_some();
                if ready || status.error.is_some() || tokio::time::Instant::now() >= deadline {
                    let viewers: Vec<_> = self
                        .viewers
                        .lock()
                        .map(|v| v.keys().cloned().collect())
                        .unwrap_or_default();
                    return json!({"url":self.preview_url(),"viewers":viewers,
                        "ready":ready,"revision":status.revision,"displayed":status.displayed,
                        "clients":status.clients,"heading":status.heading,"error":status.error});
                }
            }
            tokio::select! {
                () = changed => {},
                () = tokio::time::sleep_until(deadline) => {},
            }
        }
    }

    fn change(&self, route: &str, mut body: Value) -> Result<Value> {
        let mut w = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        let base = body["base"]
            .as_u64()
            .ok_or_else(|| anyhow!("missing base"))?;
        anyhow::ensure!(base == w.project.graph.draft.revision, "revision conflict");
        match route {
            "/save" => {
                w.save(Origin::Agent)?;
                let mut status = self.status();
                status.saved = w.saved;
                return Ok(json!(*status));
            }
            "/diff" => return w.changes(base),
            _ => {}
        }
        let mode = edit::Mode::take(&mut body)?;
        let edit = if route == "/locate" || body.get("target").is_some() {
            let path = body["target"]["path"]
                .as_str()
                .or_else(|| body["path"].as_str())
                .ok_or_else(|| anyhow!("missing path"))?;
            let source = w
                .project
                .graph
                .draft
                .text(path)
                .ok_or_else(|| anyhow!("unknown source file"))?;
            let result = w
                .project
                .tools
                .run(json!({"select":{"query":body,"path":path,"source":source}}))?;
            let result: Value = serde_json::from_str(&result)?;
            if route == "/locate" {
                return Ok(result);
            }
            let text = result["updated"]
                .as_str()
                .ok_or_else(|| anyhow!("missing field and value"))?;
            Edit {
                base,
                changes: BTreeMap::from([(path.to_owned(), Some(Change::Set(text.to_owned())))]),
            }
        } else if route == "/restore" {
            w.restore(body["revision"].as_u64().unwrap_or(w.saved))?
        } else {
            serde_json::from_value(body)?
        };
        if edit.changes.is_empty() && route == "/restore" {
            return Ok(json!(*self.status()));
        }
        self.apply_edit(&mut w, edit, mode)
    }

    fn edit_file(&self, request: edit::Request, mode: edit::Mode) -> Result<Value> {
        let mut w = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        let (edit, meta) = request.prepare(&w.project.graph.draft)?;
        let mut result = self.apply_edit(&mut w, edit, mode)?;
        if let (Value::Object(status), Value::Object(fields)) = (&mut result, meta) {
            status.extend(fields);
        }
        Ok(result)
    }

    fn apply_edit(&self, w: &mut Workspace, edit: Edit, mode: edit::Mode) -> Result<Value> {
        let base = edit.base;
        let mut candidate = w.clone();
        candidate.apply(&edit)?;
        if mode == edit::Mode::DryRun {
            let mut result = candidate.changes(base + 1)?;
            result["revision"] = json!(base);
            return Ok(result);
        }
        if w.latest()
            && !candidate.project.graph.draft.is_open()
            && edit.changes.keys().all(|name| {
                candidate.project.graph.draft.text(name) == w.project.graph.draft.text(name)
            })
        {
            let mut status = json!(*self.status());
            status["applied"] = json!(false);
            return Ok(status);
        }
        let result = self.publish(
            &mut candidate,
            (mode == edit::Mode::Save).then_some(Origin::Agent),
        )?;
        *w = candidate;
        Ok(result)
    }

    fn files(self: &Shared, paths: &[String]) -> Result<Value> {
        let mut w = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        if w.pool && w.checkout.is_none() {
            let template = self
                .template
                .as_ref()
                .ok_or_else(|| anyhow!("missing template"))?;
            // Only watcher startup is shared. Create directories concurrently.
            let hub = template.files.get_or_try_init(|| {
                let db = store::lock(&w.db)?;
                let path = db.path().ok_or_else(|| anyhow!("missing store"))?;
                files::Hub::new(
                    std::path::Path::new(path)
                        .parent()
                        .ok_or_else(|| anyhow!("missing storage directory"))?,
                )
            })?;
            w.checkout = Some(hub.attach(self)?);
        }
        w.materialize(paths)
    }

    fn refresh(&self, paths: BTreeSet<std::path::PathBuf>) -> Result<()> {
        let mut workspace = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        let project = &workspace.project;
        let draft = &project.graph.draft;
        let root = workspace
            .checkout
            .as_ref()
            .map_or(project.root.as_path(), |c| c.path());
        let mut changes = BTreeMap::new();
        for path in paths {
            let Some(name) = path.strip_prefix(root).ok().and_then(|p| p.to_str()) else {
                continue;
            };
            if !valid_name(name)
                || name.ends_with(".d.ts")
                || name
                    .split('/')
                    .any(|s| matches!(s, "node_modules" | "dist" | "target" | "public"))
            {
                continue;
            }
            if !workspace.pool
                && path
                    .ancestors()
                    .skip(1)
                    .take_while(|dir| *dir != root)
                    .any(|dir| crate::bundle::is_output(root, dir))
            {
                continue;
            }
            if path.is_file() && path.canonicalize()? == path {
                if path.metadata()?.len() > u64::try_from(MAX_BYTES)? {
                    continue;
                }
                let text = fs::read_to_string(&path)?;
                // A slow editor can yield between creating its first entry
                // and writing the bytes. Wait for the write notification.
                if project.waiting
                    && text.is_empty()
                    && crate::project::detect(|entry| entry == name).is_some()
                {
                    continue;
                }
                if !workspace.watch_echo(name, Some(&text))
                    && draft.text(name).as_deref() != Some(&text)
                {
                    changes.insert(name.to_owned(), Some(Change::Set(text)));
                }
            } else if !path.is_symlink()
                && draft.contains(name)
                && (!workspace.pool || workspace.tracked.contains(name))
                && !workspace.watch_echo(name, None)
            {
                changes.insert(name.to_owned(), None);
            }
        }
        if !changes.is_empty() {
            let edit = Edit {
                base: draft.revision,
                changes,
            };
            let mut candidate = workspace.clone();
            let from_disk = candidate.latest() || candidate.disk_pending;
            if candidate.pool {
                Arc::make_mut(&mut candidate.tracked).extend(edit.changes.keys().cloned());
            }
            candidate.apply(&edit)?;
            candidate.disk_pending = from_disk;
            self.publish(&mut candidate, from_disk.then_some(Origin::Watcher))?;
            *workspace = candidate;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Receipt {
    revision: u64,
    heading: Option<String>,
    error: Option<String>,
}

fn update(entry: &str, frame: &Frame, prev: Option<&Frame>, runtime: Option<&str>) -> String {
    if let Some(site) = &frame.site {
        let scripts = prev.and_then(|f| f.site.as_ref()).is_some_and(|old| {
            old.iter().chain(site.iter()).any(|(p, _)| {
                (p.ends_with(".js") || p.ends_with(".mjs")) && old.get(p) != site.get(p)
            })
        });
        let entry = if site.contains_key(entry) {
            entry
        } else {
            "index.html"
        };
        // Small standalone documents can render in srcdoc. Keep ordinary
        // navigation for scripts, links, assets and full documents.
        let inline = site.get(entry).filter(|html| {
            if prev.is_some() || site.len() != 1 || html.len() > 65536 || html.contains('=') {
                return false;
            }
            let lower = html.to_ascii_lowercase();
            !["<script", "<base", "<link", "<form", "<style", "<!doctype"]
                .iter()
                .any(|tag| lower.contains(tag))
        });
        return json!({"revision":frame.revision,"incomplete":frame.incomplete,"site":entry,"scripts":scripts,"document":inline}).to_string();
    }
    let css = prev
        .is_none_or(|last| !Arc::ptr_eq(&frame.css, &last.css))
        .then_some(frame.css.as_str());
    json!({"revision":frame.revision,"incomplete":frame.incomplete,"entry":entry,"env":prev.is_none().then(environment),
        "changes":frame.view.delta(prev.map(|f|&f.view)), "css":css,"runtime":runtime})
    .to_string()
}

const INLINE_LIMIT: usize = 256 * 1024;

async fn stream(
    app: &App,
    mut socket: WebSocket,
    runtime_limit: usize,
    seen: Option<u64>,
) -> Result<()> {
    let mut rx = app.latest.subscribe();
    let mut previous: Option<Arc<Frame>> = None;
    rx.mark_changed();
    loop {
        tokio::select! {
            result = rx.changed() => if result.is_err() {break;},
            _message = socket.recv() => break,
        }
        let Some(frame) = rx.borrow_and_update().as_ref().map(Arc::clone) else {
            continue;
        };
        let prev = previous.as_deref();
        if prev.is_some_and(|last| !Arc::ptr_eq(&frame.vendor, &last.vendor)) {
            socket
                .send(Message::Text(r#"{"reload":true}"#.into()))
                .await?;
            break;
        }
        // The socket retains its largest output buffer. Serve the common
        // initial payload as shared HTTP bytes and keep only deltas here.
        let msg = if prev.is_none() && seen == Some(frame.revision) {
            Message::Text(json!({"received":frame.revision}).to_string().into())
        } else if app.template.is_some() && frame.revision == 0 {
            Message::Text(r#"{"template":true}"#.into())
        } else {
            let runtime = (prev.is_none() && frame.vendor.len() <= runtime_limit)
                .then_some(frame.vendor.as_str());
            Message::Text(update(&frame.entry, &frame, prev, runtime).into())
        };
        socket.send(msg).await?;
        let Some(Ok(Message::Text(reply))) = socket.recv().await else {
            break;
        };
        let receipt: Receipt = serde_json::from_str(&reply)?;
        if receipt.revision != frame.revision {
            break;
        }
        let mut status = app.status();
        if receipt.error.is_none() {
            if status.displayed.is_none_or(|last| last < frame.revision) {
                status.heading = None;
            }
            if status.displayed.is_none_or(|last| last <= frame.revision)
                && let Some(heading) = receipt.heading
            {
                status.heading = Some(heading.chars().take(240).collect());
            }
            status.displayed = Some(
                status
                    .displayed
                    .map_or(frame.revision, |r| r.max(frame.revision)),
            );
        }
        if receipt.revision == status.revision
            && (status.saved == status.revision || status.error.is_none())
        {
            status.error = receipt.error;
        }
        app.changed.notify_waiters();
        previous = Some(frame);
    }
    Ok(())
}

async fn events(
    Extension(app): Extension<Shared>,
    headers: HeaderMap,
    uri: Uri,
    session: Option<Extension<access::SessionKey>>,
    ws: WebSocketUpgrade,
) -> Response {
    if !headers.contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    // Keep the request URI and its backing HTTP buffer out of the socket task.
    let runtime_limit = if uri
        .query()
        .is_some_and(|q| q.split('&').any(|s| s == "runtime"))
    {
        INLINE_LIMIT
    } else {
        0
    };
    let seen = uri.query().and_then(|q| {
        q.split('&')
            .find_map(|s| s.strip_prefix("seen=")?.parse::<u64>().ok())
    });
    ws.max_message_size(8192)
        .max_frame_size(8192)
        .read_buffer_size(1024)
        .write_buffer_size(0)
        .on_upgrade(move |socket| async move {
            app.status().clients += 1;
            tokio::select! {
                result = stream(&app, socket, runtime_limit,seen) => if let Err(err) = result {
                    eprintln!("viewer: {err}");
                },
                () = access::revoked(session) => {},
                () = app.shutdown() => {}
            }
            let mut status = app.status();
            status.clients -= 1;
            if status.clients == 0 {
                status.heading = None;
            }
            app.changed.notify_waiters();
        })
}

#[derive(Deserialize)]
struct Preview {
    #[serde(default, rename = "waitMs")]
    wait_ms: u64,
}

#[derive(Deserialize)]
struct Inspect {
    path: Option<String>,
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
struct Build {
    mode: Option<String>,
    base: u64,
    #[serde(default)]
    known: BTreeMap<String, String>,
}

fn authorized(headers: &HeaderMap, bearer: &str) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        == Some(bearer)
}

async fn api(
    Extension(app): Extension<Shared>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path().strip_prefix("/v1/").unwrap_or_default();
    if path == "state" {
        return Json(&*app.status()).into_response();
    }
    if !headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.split(';').next() == Some("application/json"))
    {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    if path == "pair" {
        if body.len() > 1024 || !serde_json::from_slice::<Value>(&body).is_ok_and(|v| v.is_object())
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        return access::pair(&app).into_response();
    }
    if path == "unpair" {
        return access::unpair(&app, &body).into_response();
    }
    let operation = match path {
        "build" => "/release",
        "bundle" => "/bundle",
        "edit" => "/edit",
        "inspect" => "/inspect",
        "page" => "/page",
        "check" => "/check",
        "preview" => "/preview",
        "locate" => "/locate",
        "verify" => "/verify",
        "save" => "/save",
        "restore" => "/restore",
        "diff" => "/diff",
        "source" => "/source",
        "files" => "/files",
        "comments" => "/comments",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let bad =
        |message: &str| (StatusCode::BAD_REQUEST, Json(json!({"error":message}))).into_response();
    if matches!(
        path,
        "verify"
            | "locate"
            | "save"
            | "restore"
            | "diff"
            | "source"
            | "comments"
            | "bundle"
            | "build"
    ) && !serde_json::from_slice::<Value>(&body).is_ok_and(|v| v["base"].is_u64())
    {
        return bad("missing base revision");
    }
    agent(Extension(app), Uri::from_static(operation), headers, body).await
}

async fn agent(
    Extension(app): Extension<Shared>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&headers, &app.bearer) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if uri.path() == "/bundle" {
        let Ok(options) = serde_json::from_slice::<Value>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let result = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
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
                        && options.get("base").is_none_or(|v| v == w.saved),
                    "save a complete entry before building"
                );
                w.project.clone()
            };
            crate::bundle::archive(&mut project, &options)
        })
        .await;
        return match result {
            Ok(Ok(bytes)) => ([(header::CONTENT_TYPE, "application/zip")], bytes).into_response(),
            Ok(Err(e)) => (StatusCode::CONFLICT, e.to_string()).into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        };
    }
    if uri.path() == "/source.zip" {
        let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
            let w = app
                .project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?;
            anyhow::ensure!(w.saved == w.project.graph.draft.revision, "unsaved draft");
            Release::new(w.project.sources(), None).archive()
        })
        .await;
        return match bytes {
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
        };
    }
    if uri.path() == "/state" {
        return Json(json!(*app.status())).into_response();
    }
    if matches!(uri.path(), "/check" | "/page") {
        let Ok(mut query) = serde_json::from_slice::<Value>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        if !query.is_object() {
            return StatusCode::BAD_REQUEST.into_response();
        }
        let (revision, saved, error) = {
            let status = app.status();
            if status.waiting {
                return Json(json!({"ok":false,"error":"waiting for index.html, App.tsx or App.vue","revision":status.revision})).into_response();
            }
            (status.revision, status.saved, status.error.clone())
        };
        if query.get("base").is_some_and(|base| base != revision) {
            return StatusCode::CONFLICT.into_response();
        }
        if let Some(error) = error {
            return Json(
                json!({"ok":false,"error":error,"revision":revision,"savedRevision":saved}),
            )
            .into_response();
        }
        query["base"] = json!(revision);
        let result = if uri.path() == "/page" {
            let live = app.viewers.lock().is_ok_and(|v| !v.is_empty());
            if query["screenshot"] != true && (live || query.get("viewer").is_some()) {
                query["action"] = json!("page");
                verify(&app, query).await
            } else {
                let url = app.preview_url();
                tokio::task::spawn_blocking(move || {
                    crate::diagnostics::page(&json!({"url":url,"query":query}))
                })
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r)
            }
        } else {
            let handle = Arc::clone(&app);
            tokio::task::spawn_blocking(move || {
                let (root, overlay) = {
                    let w = handle
                        .project
                        .lock()
                        .map_err(|_| anyhow!("project unavailable"))?;
                    anyhow::ensure!(
                        w.latest() && w.saved == revision,
                        "save a complete revision before linting"
                    );
                    (
                        w.project.root.to_owned(),
                        (w.pool && w.saved != 0).then(|| w.project.clone()),
                    )
                };
                crate::diagnostics::check(&root, overlay.as_ref(), &query)
            })
            .await
            .map_err(anyhow::Error::from)
            .and_then(|r| r)
        };
        return match result {
            Ok(mut value)
                if app.status().revision == revision
                    && value.get("revision").is_none_or(|v| v == revision) =>
            {
                value["revision"] = json!(revision);
                value["savedRevision"] = json!(saved);
                Json(value).into_response()
            }
            Ok(_) => (StatusCode::CONFLICT, "revision changed during inspection").into_response(),
            Err(e) => (StatusCode::CONFLICT, e.to_string()).into_response(),
        };
    }
    if uri.path() == "/verify" {
        let Ok(query) = serde_json::from_slice::<Value>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        return match verify(&app, query).await {
            Ok(result) => Json(result).into_response(),
            Err(e) => (StatusCode::CONFLICT, Json(json!({"error":e.to_string()}))).into_response(),
        };
    }
    if uri.path() == "/preview" {
        let Ok(request) = serde_json::from_slice::<Preview>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        return Json(
            app.preview(Duration::from_millis(request.wait_ms.min(5000)))
                .await,
        )
        .into_response();
    }
    let work = if uri.path() == "/files" {
        #[derive(Deserialize)]
        struct Files {
            paths: Vec<String>,
        }
        tokio::task::spawn_blocking(move || {
            app.files(&serde_json::from_slice::<Files>(&body)?.paths)
        })
    } else if uri.path() == "/comments" || uri.path() == "/source" {
        tokio::task::spawn_blocking(move || {
            let input: Value = serde_json::from_slice(&body)?;
            let workspace = app
                .project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?;
            let rev = input["base"]
                .as_u64()
                .ok_or_else(|| anyhow!("missing base"))?;
            if uri.path() == "/source" {
                anyhow::ensure!(
                    workspace.saved == rev && workspace.project.graph.draft.revision == rev,
                    "save a complete revision first"
                );
                return Ok(json!({"revision":rev,"files":workspace.project.sources()}));
            }
            let conn = store::lock(&workspace.db)?;
            let id = &workspace.id;
            anyhow::ensure!(
                conn.prepare("SELECT 1 FROM pins WHERE id=? AND rev=?")?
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
                conn.prepare("SELECT body FROM notes WHERE id=? AND rev=? ORDER BY rowid")?;
            let mut notes = Vec::new();
            for row in stmt.query_map(rusqlite::params![id, rev], |r| r.get::<_, String>(0))? {
                notes.push(serde_json::from_str::<Value>(&row?)?);
            }
            Ok(json!({"revision":rev,"comments":notes}))
        })
    } else if uri.path() == "/inspect" {
        let Ok(query) = serde_json::from_slice::<Inspect>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        tokio::task::spawn_blocking(move || {
            app.project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?
                .project
                .inspect(query.path.as_deref(), query.offset)
        })
    } else if matches!(uri.path(), "/build" | "/release") {
        let Ok(build) = serde_json::from_slice::<Build>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        tokio::task::spawn_blocking(move || {
            let mode = build.mode.as_deref().unwrap_or("client");
            let (mut project, db, id) = {
                let w = app
                    .project
                    .lock()
                    .map_err(|_| anyhow!("project unavailable"))?;
                anyhow::ensure!(
                    build.base == w.project.graph.draft.revision,
                    "revision conflict"
                );
                anyhow::ensure!(w.latest(), "save the draft before releasing it");
                (w.project.clone(), Arc::clone(&w.db), w.id.clone())
            };
            let release = project.output(build.base, mode)?;
            let changed = release.delta(&build.known);
            if uri.path() == "/build" {
                return Ok(json!(changed));
            }
            release.pin(&db, &id, build.base, mode)?;
            let rev = build.base;
            let host = &app.host;
            let key = &app.viewer;
            let suffix = if mode == "client" {
                String::new()
            } else {
                format!("?mode={mode}")
            };
            let manifest = release.manifest();
            let removed: Vec<_> = build
                .known
                .keys()
                .filter(|k| manifest.get(k.as_str()).is_none())
                .collect();
            Ok(
                json!({"revision":rev,"mode":mode,"files":manifest,"changed":changed.keys().collect::<Vec<_>>(),"removed":removed,
                "previewUrl":app.preview_url(),"reviewUrl":format!("http://{host}/review/{key}/{rev}/{mode}/index.html"),
                "downloadUrl":format!("http://{host}/download/{key}/{rev}{suffix}")}),
            )
        })
    } else {
        let bad = |message: &str| {
            (StatusCode::BAD_REQUEST, Json(json!({"error":message}))).into_response()
        };
        let Ok(edit) = serde_json::from_slice::<Value>(&body) else {
            return bad("invalid JSON");
        };
        if uri.path() == "/edit" {
            let visual = edit.get("target").is_some();
            if !visual && edit.get("path").is_some() {
                let (request, mode) = match edit::Request::parse(edit) {
                    Ok(req) => req,
                    Err(err) => return bad(&err.to_string()),
                };
                return answer(
                    tokio::task::spawn_blocking(move || app.edit_file(request, mode)).await,
                );
            }
            let allowed = |key: &str| {
                matches!(key, "base" | "draft" | "dryRun" | "changes")
                    || (visual && matches!(key, "target" | "path" | "field" | "value" | "scope"))
            };
            if !edit["base"].is_u64()
                || visual == edit.get("changes").is_some()
                || edit
                    .as_object()
                    .is_some_and(|fields| fields.keys().any(|key| !allowed(key)))
            {
                return bad("expected path with old/new or edits, or base with changes or target");
            }
        }
        tokio::task::spawn_blocking(move || app.change(uri.path(), edit))
    };
    answer(work.await)
}

fn answer(work: std::result::Result<Result<Value>, tokio::task::JoinError>) -> Response {
    match work {
        Ok(Ok(result)) => Json(result).into_response(),
        Ok(Err(err)) => {
            let mut body = json!({"error":err.to_string()});
            if let Some(edit::Conflict(code, _, details)) = err.downcast_ref() {
                body["code"] = json!(code);
                body["details"] = json!(details);
            }
            (StatusCode::CONFLICT, Json(body)).into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn token() -> Result<String> {
    let mut random = [0u8; 24];
    getrandom::fill(&mut random).map_err(|e| anyhow!("{e}"))?;
    Ok(random.iter().map(|b| format!("{b:02x}")).collect())
}

async fn document(app: &App) -> Html<Bytes> {
    const TAGS: &str = r#"<script src="./vendor.js"></script><script src="./app.js"></script>"#;
    static SHELL: std::sync::OnceLock<Bytes> = std::sync::OnceLock::new();
    if app.template.is_some() {
        return Html(Bytes::from_static(HTML.as_bytes()));
    }
    let mut latest = app.latest.subscribe();
    // The first edit and navigation can arrive together. A short wait can
    // save an entire socket handshake before the first module runs.
    if latest.borrow().is_none() {
        tokio::select! {
            _=latest.changed()=>{},
            ()=tokio::time::sleep(Duration::from_millis(8))=>{}
        }
    }
    if let Some(frame) = latest.borrow().as_ref() {
        if frame.vendor.len() > INLINE_LIMIT {
            return Html(Bytes::from_static(HTML.as_bytes()));
        }
        if frame.site.is_some() || frame.view.modules.len() <= 8 {
            let payload = update(&frame.entry, frame, None, Some(&frame.vendor));
            if payload.len() <= INLINE_LIMIT {
                // JSON lives in a data element. Even literal script end tags
                // in the user's module cannot terminate this element.
                let data = payload.replace('<', "\\u003c");
                let scripts = format!(
                    r#"<script id="lp-first" type="application/json">{data}</script><script>{}</script>"#,
                    client()
                );
                return Html(Bytes::from(HTML.replace(TAGS, &scripts)));
            }
        }
    }
    Html(
        SHELL
            .get_or_init(|| {
                Bytes::from(HTML.replace(TAGS, &format!("<script>{}</script>", client())))
            })
            .clone(),
    )
}

fn preview() -> Router {
    const JS: [(header::HeaderName, &str); 2] = [
        (header::CONTENT_TYPE, "text/javascript"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    Router::new()
        .route(
            "/connect",
            get(|| async { Html(include_str!("../web/connect.html")) }),
        )
        .route(
            "/v1/connect",
            post(access::connect)
                .delete(access::disconnect)
                .layer(DefaultBodyLimit::max(128)),
        )
        .route("/v1/state", get(api))
        .route("/v1/{operation}", post(api))
        .route(
            "/",
            get(|Extension(app): Extension<Shared>| async move {
                (
                    [
                        (header::REFERRER_POLICY, "no-referrer"),
                        (header::CACHE_CONTROL, "no-store"),
                    ],
                    document(&app).await,
                )
            }),
        )
        .route(
            "/app.js",
            get(move |Extension(app): Extension<Shared>| async move { (JS, client_script(&app)) }),
        )
        .route(
            "/vendor.js",
            get(move |Extension(app): Extension<Shared>| async move {
                let vendor = app
                    .latest
                    .borrow()
                    .as_ref()
                    .map_or_else(String::new, |f| f.vendor.as_ref().to_owned());
                (JS, vendor)
            }),
        )
        .route(
            "/template.json",
            get(|Extension(app): Extension<Shared>| async move {
                app.template
                    .as_ref()
                    .map(|template| {
                        (
                            [
                                (header::CONTENT_TYPE, "application/json"),
                                (header::CACHE_CONTROL, "no-store"),
                            ],
                            template.wire.clone(),
                        )
                    })
                    .ok_or(StatusCode::NOT_FOUND)
            }),
        )
        .route("/events", get(events))
        .route("/site/{*name}", get(site_file))
        .route("/actions/{key}/{id}", get(actions))
        .route("/mapped/{key}/{rev}", get(mapped))
        .route("/check", post(agent))
        .route("/page", post(agent))
        .route("/verify", post(agent))
        .route("/locate", post(agent))
        .route("/preview", post(agent))
        .route("/inspect", post(agent))
        .route("/files", post(agent))
        .route("/edit", post(agent))
        .route("/save", post(agent))
        .route("/restore", post(agent))
        .route("/diff", post(agent))
        .route("/release", post(agent))
        .route("/comments", post(agent))
        .route("/source", post(agent))
        .route("/source.zip", get(agent))
        .route("/review/{key}/{rev}/{mode}/{*name}", get(review))
        .route("/download/{key}/{base}", get(download))
        .route("/bundle", post(agent))
        .route("/build", post(agent))
        .route("/state", get(agent))
        .fallback(get(
            |Extension(app): Extension<Shared>, uri: Uri| async move {
                asset(&app, uri.path().trim_start_matches('/'))
            },
        ))
        .layer(DefaultBodyLimit::max(MAX_BYTES * 2))
        .layer(axum::middleware::from_fn(access::guard))
}

fn listen(start: impl FnOnce(String, String) -> Result<(Router, Option<Shared>)>) -> Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let host = listener.local_addr()?.to_string();
    let token = token()?;
    let (router, app) = start(host.to_owned(), token.to_owned())?;
    let _watcher = app
        .as_ref()
        .map(|a| {
            let w = a
                .project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?;
            files::local(a, &source_root(&w.project.root, &a.entry))
        })
        .transpose()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(8)
        .enable_all()
        .build()?;
    println!(
        "{}",
        json!({"url":format!("http://{host}/"),"token":token,
        "previewUrl":app.as_ref().map(|a|a.preview_url()),"error":app.as_ref().and_then(|a|a.status().error.clone())})
    );
    runtime.block_on(async move {
        axum::serve(tokio::net::TcpListener::from_std(listener)?, router).await
    })?;
    Ok(())
}

fn local(mut project: Project, storage: Storage) -> Result<(Workspace, Option<String>)> {
    let db = store::open(&project, storage)?;
    if store::recover(&db, &project.root)? {
        project = Project::open(project.root, project.graph.entry)?;
    }
    let mut workspace = Workspace::new(project, db, "local".into(), Session::Local)?;
    let error = if workspace.project.waiting {
        None
    } else {
        workspace.project.render().err().map(|err| err.to_string())
    };
    Ok((workspace, error))
}

pub fn serve(project: Project, storage: Storage) -> Result<()> {
    let (workspace, error) = local(project, storage)?;
    listen(|host, token| {
        let app = App::new(workspace, host, &token, None, error)?;
        Ok((preview().layer(Extension(Arc::clone(&app))), Some(app)))
    })
}

struct Pool {
    db: Database,
    bearer: String,
    template: Project,
    payload: Arc<Template>,
    router: Router,
    sessions: Mutex<BTreeMap<String, Shared>>,
}

async fn create(
    State(pool): State<Arc<Pool>>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, StatusCode> {
    if !authorized(&headers, &pool.bearer) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| unavailable)?;
    let host = listener.local_addr().map_err(|_| unavailable)?.to_string();
    let secret = token().map_err(|_| unavailable)?;
    #[derive(Deserialize, Default)]
    struct Create {
        id: Option<String>,
        files: Option<Vec<String>>,
    }
    let request: Create = if body.is_empty() {
        Create::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?
    };
    let resume = request.id.is_some();
    let id = match request.id {
        Some(name)
            if !name.is_empty()
                && name.len() <= 96
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) =>
        {
            name
        }
        Some(_) => return Err(StatusCode::BAD_REQUEST),
        None => token().map_err(|_| unavailable)?,
    };
    let db = Arc::clone(&pool.db);
    let project = pool.template.clone();
    let key = id.clone();
    let open = move || {
        Workspace::new(
            project,
            db,
            key,
            if resume {
                Session::Reopen
            } else {
                Session::New
            },
        )
    };
    let workspace = if resume {
        tokio::task::spawn_blocking(open)
            .await
            .map_err(|_| unavailable)?
    } else {
        open()
    }
    .map_err(|e| {
        eprintln!("workspace: {e}");
        unavailable
    })?;
    let app = App::new(
        workspace,
        host.to_owned(),
        &secret,
        Some(Arc::clone(&pool.payload)),
        None,
    )
    .map_err(|_| unavailable)?;
    let directory = if let Some(paths) = request.files {
        let handle = Arc::clone(&app);
        let value = tokio::task::spawn_blocking(move || handle.files(&paths))
            .await
            .map_err(|_| unavailable)?
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        value["directory"].clone()
    } else {
        Value::Null
    };
    let preview_url = app.preview_url();
    {
        let mut sessions = pool.sessions.lock().map_err(|_| unavailable)?;
        if sessions.contains_key(&id) {
            return Err(StatusCode::CONFLICT);
        }
        sessions.insert(id.to_owned(), Arc::clone(&app));
    }
    // Layer the workspace handle around the single shared route table.
    let service = Extension(Arc::clone(&app)).layer(pool.router.clone());
    let router = axum::ServiceExt::<axum::extract::Request>::into_make_service(service);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                app.shutdown().await;
            })
            .await
        {
            eprintln!("workspace: {err}");
        }
    });
    Ok(Json(
        json!({"id":id,"directory":directory,"url":format!("http://{host}/"),"token":secret,"previewUrl":preview_url}),
    ))
}

async fn remove(
    State(pool): State<Arc<Pool>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> StatusCode {
    if !authorized(&headers, &pool.bearer) {
        return StatusCode::UNAUTHORIZED;
    }
    let Ok(mut sessions) = pool.sessions.lock() else {
        return StatusCode::INTERNAL_SERVER_ERROR;
    };
    let Some(app) = sessions.remove(&id) else {
        return StatusCode::NOT_FOUND;
    };
    app.closed.send_replace(true);
    StatusCode::NO_CONTENT
}

pub fn pool(template: Project) -> Result<()> {
    let frame = template
        .frame
        .as_ref()
        .ok_or_else(|| anyhow!("missing template"))?;
    let payload = Arc::new(Template {
        wire: Bytes::from(update(&template.graph.entry, frame, None, None)),
        script: std::sync::OnceLock::new(),
        files: Default::default(),
    });
    listen(|_, token| {
        let pool = Arc::new(Pool {
            db: store::open(&template, Storage::Pool)?,
            bearer: format!("Bearer {token}"),
            template,
            payload,
            router: preview(),
            sessions: Mutex::default(),
        });
        let router = Router::new()
            .route("/v1/workspaces", post(create))
            .route("/v1/workspaces/{id}", delete(remove))
            .route("/workspaces", post(create))
            .route("/workspaces/{id}", delete(remove))
            .with_state(pool);
        Ok((router, None))
    })
}
