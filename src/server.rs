use crate::store::{Origin, Session, Storage};
mod access;
pub(crate) mod builds;
mod control;
pub mod dev;
mod downloads;
mod edit;
mod files;
mod pages;
use downloads::{asset, download, review, site_file};
pub mod site;
mod viewer;
mod vite;
use crate::project::{
    CLIENT, ClientMode, Frame, HTML, Project, RUNTIME, client_environment, source_root,
};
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
    serve::ListenerExt,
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
    #[serde(skip)]
    scheduled: Option<u64>,
    #[serde(skip)]
    previewed_draft: Option<u64>,
    error: Option<String>,
    clients: usize,
    #[serde(skip)]
    heading: Option<String>,
    #[serde(skip)]
    committing: Option<Arc<store::Files>>,
}

type Probe = (Value, tokio::sync::oneshot::Sender<Value>);
struct Template {
    index: Option<Arc<String>>,
    digest: Option<[u8; 32]>,
    document: Bytes,
    wire: std::sync::OnceLock<Bytes>,
    initial: Arc<Frame>,
    script: std::sync::OnceLock<Bytes>,
    files: once_cell::sync::OnceCell<files::Hub>,
}

const SOCKET: &str = concat!(
    include_str!("../web/actions.js"),
    "\n",
    include_str!("../web/socket.js")
);

fn client() -> String {
    format!("{RUNTIME}\n{CLIENT}\nlet first;\n{SOCKET}")
}

// Emit the initial factories as normal JavaScript once. Chrome can parse them lazily.
// The existing JSON snapshot remains available to protocol clients.
fn bootstrap(frame: &Frame) -> Result<Bytes> {
    use std::fmt::Write;
    let mut js = format!("{RUNTIME}\n{CLIENT}\n");
    let metadata = json!({"entry":frame.entry,"revision":frame.revision,"incomplete":frame.incomplete,
            "env":client_environment(ClientMode::Preview),"css":frame.css});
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
    let Some(frame) = frame else {
        return Bytes::from(client());
    };
    if frame.site.is_some() {
        let data = update(&frame.entry, &frame, None, None);
        return Bytes::from(format!("let first={data};\n{SOCKET}"));
    }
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

// Weak ownership lets the frame release its compiled output as soon as it expires.
struct Pin {
    revision: u64,
    mode: String,
    output: std::sync::Weak<Release>,
}

struct App {
    idle: vite::Idle,
    pin: Mutex<Option<Pin>>,
    access: access::Access,
    viewers: Mutex<BTreeMap<String, viewer::Viewer>>,
    project: Mutex<Workspace>,
    latest: watch::Sender<Option<Arc<Frame>>>,
    status: Mutex<Status>,
    assets: Arc<crate::project::Site>,
    objects: Arc<crate::project::objects::Objects>,
    entry: String,
    bearer: String,
    agent_token: String,
    source_token: String,
    viewer: String,
    host: String,
    template: Option<Arc<Template>>,
    closed: watch::Sender<bool>,
    changed: Notify,
    flush: std::sync::OnceLock<std::sync::mpsc::Sender<files::Notice>>,
}

type Shared = Arc<App>;

#[derive(PartialEq)]
enum EditorOp {
    Locate,
    Apply,
    Save,
    Restore,
}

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
            idle: vite::Idle::default(),
            pin: Mutex::default(),
            access: access::Access::new(&host)?,
            viewers: Mutex::default(),
            assets: Arc::clone(&project.assets),
            objects: Arc::clone(&project.objects),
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
            agent_token: token()?,
            source_token: token()?,
            viewer: token()?,
            host,
            template,
            closed: watch::channel(false).0,
            changed: Notify::new(),
            flush: Default::default(),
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

    fn publish(&self, w: &mut Workspace, mode: edit::Mode) -> Result<Value> {
        use edit::Mode;
        let mut timing = crate::profile::Startup::start();
        let result = w.render_checked();
        timing.mark("edit-render");
        let save = match mode {
            Mode::Source => {
                // A source-only caller has no way to discard or finish an editor draft.
                let frame = result.as_ref().map_err(|e| anyhow!("{e}"))?;
                anyhow::ensure!(!frame.incomplete, "incomplete edit");
                Some(Origin::Agent)
            }
            Mode::Save => Some(Origin::Agent),
            Mode::Watcher => Some(Origin::Watcher),
            Mode::DryRun | Mode::Draft => None,
        };
        if let Ok(frame) = &result {
            // A local watcher has already read the new bytes from disk. Show
            // them while checkpointing. API and pool saves still commit first.
            if save == Some(Origin::Watcher) && !w.pool && !frame.incomplete {
                let changes = Arc::new(w.diff());
                {
                    let mut status = self.status();
                    status.waiting = false;
                    status.revision = frame.revision;
                    status.error = None;
                    status.committing = Some(Arc::clone(&changes));
                    self.latest.send_replace(Some(Arc::clone(frame)));
                }
                // Let read-only sandbox queries start while the disk sync runs.
                self.changed.notify_waiters();
                let saved = w.commit(Origin::Watcher, &changes);
                let mut status = self.status();
                status.committing = None;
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
                timing.mark("edit-save");
            }
            self.idle.awake();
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

    fn cached_pin(&self, revision: u64, mode: &str) -> Option<Arc<Release>> {
        let slot = self.pin.lock().ok()?;
        let pin = slot
            .as_ref()
            .filter(|p| p.revision == revision && p.mode == mode)?;
        pin.output.upgrade()
    }

    fn pin_release(
        &self,
        db: &Database,
        id: &str,
        revision: u64,
        mode: &str,
        release: &Arc<Release>,
    ) -> Result<()> {
        release.pin(db, id, revision, mode)?;
        if let Ok(mut slot) = self.pin.lock() {
            *slot = Some(Pin {
                revision,
                mode: mode.to_owned(),
                output: Arc::downgrade(release),
            });
        }
        Ok(())
    }

    #[cfg(unix)]
    fn page(&self) -> Option<crate::inspector::Page> {
        Some(crate::inspector::Page {
            host: self.host.clone(),
            id: self.viewer.clone(),
            template: self.template.is_some(),
            closed: self.closed.subscribe(),
            frame: self.latest.borrow().clone()?,
        })
    }

    fn warm_journal(&self) {
        if self.template.is_none()
            && let Ok(w) = self.project.try_lock()
            && (w.project.dev.is_some() && w.project.prepared_page()
                || self.flush.get().is_some()
                    && w.project.frame.as_ref().is_some_and(|f| f.site.is_none()))
        {
            store::warm(&w.db);
        }
    }

    fn prime(&self) {
        #[cfg(unix)]
        crate::inspector::prime(|| self.page());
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
                    && !status.waiting
                    && status.displayed == Some(status.revision);
                if ready || status.error.is_some() || tokio::time::Instant::now() >= deadline {
                    let mut viewers = Vec::new();
                    let mut diagnostics = serde_json::Map::new();
                    if let Ok(tabs) = self.viewers.lock() {
                        for (id, tab) in tabs.iter() {
                            viewers.push(id.clone());
                            if let Some(report) = &tab.report {
                                diagnostics.insert(id.clone(), report.clone());
                            }
                        }
                    }
                    let frame = self.latest.borrow();
                    let entry = frame.as_ref().map_or(&self.entry, |f| &f.entry);
                    let mut result = json!({"url":self.preview_url(),"viewers":viewers,
                        "savedRevision":status.saved,"waiting":status.waiting,"entry":entry,"pid":std::process::id(),
                        "ready":ready,"revision":status.revision,"displayed":status.displayed,
                        "clients":status.clients,"heading":status.heading,"error":status.error});
                    if let Some(f) = frame.as_ref() {
                        if f.vite
                            && f.revision == status.saved
                            && status.revision == status.saved
                            && status.error.is_none()
                            && f.build_ready()
                        {
                            result["buildReady"] = Value::Bool(true);
                        }
                        result["engine"] = json!(if f.dev_port.is_some() {
                            "vite-dev"
                        } else if f.vite {
                            "vite"
                        } else if f.site.is_some() {
                            "html"
                        } else {
                            "rust"
                        });
                        let pages = f
                            .tasks
                            .keys()
                            .chain(
                                f.site
                                    .iter()
                                    .flat_map(|s| s.keys())
                                    .filter(|p| crate::assets::document(p)),
                            )
                            .map(|p| format!("/{p}"))
                            .take(100)
                            .collect::<BTreeSet<_>>();
                        if !pages.is_empty() {
                            result["pages"] = json!(pages)
                        }
                    }
                    if !diagnostics.is_empty() {
                        result["diagnostics"] = Value::Object(diagnostics)
                    }
                    #[cfg(unix)]
                    if crate::inspector::ready(&self.viewer) {
                        result["inspectorReady"] = Value::Bool(true);
                    }
                    return result;
                }
            }
            tokio::select! {
                () = changed => {},
                () = tokio::time::sleep_until(deadline) => {},
            }
        }
    }

    fn change(self: &Arc<Self>, op: EditorOp, mut body: Value) -> Result<Value> {
        let mut w = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        let base = body["base"]
            .as_u64()
            .ok_or_else(|| anyhow!("missing base"))?;
        anyhow::ensure!(base == w.project.graph.draft.revision, "revision conflict");
        if op == EditorOp::Save {
            w.save(Origin::Agent)?;
            let mut status = self.status();
            status.saved = w.saved;
            let schedule = status.previewed_draft.take() == Some(base);
            let response = json!(*status);
            drop(status);
            if schedule {
                builds::schedule(self, base);
            }
            return Ok(response);
        }
        let mode = edit::Mode::take(&mut body)?;
        let edit = if op == EditorOp::Locate || body.get("target").is_some() {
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
            if op == EditorOp::Locate {
                return Ok(result);
            }
            let text = result["updated"]
                .as_str()
                .ok_or_else(|| anyhow!("missing field and value"))?;
            Edit {
                base,
                changes: BTreeMap::from([(path.to_owned(), Some(Change::Set(text.to_owned())))]),
            }
        } else if op == EditorOp::Restore {
            w.restore(body["revision"].as_u64().unwrap_or(w.saved))?
        } else {
            serde_json::from_value(body)?
        };
        if edit.changes.is_empty() && op == EditorOp::Restore {
            return Ok(json!(*self.status()));
        }
        self.apply_edit(&mut w, edit, mode)
    }

    fn edit_file(&self, request: edit::Request, mode: edit::Mode) -> Result<Value> {
        let mut w = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        anyhow::ensure!(
            mode != edit::Mode::Source || w.latest(),
            "finish or discard the current draft first"
        );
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
        let result = self.publish(&mut candidate, mode)?;
        *w = candidate;
        Ok(result)
    }

    fn files(self: &Shared, paths: &[String]) -> Result<Value> {
        let mut timing = crate::profile::Startup::start();
        let mut w = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        if w.pool && w.checkout.is_none() {
            let template = self
                .template
                .as_ref()
                .ok_or_else(|| anyhow!("missing cached page"))?;
            // Only watcher startup is shared. Create directories concurrently.
            let hub = template.files.get_or_try_init(|| {
                // A checkout only needs the directory. Overlap the first
                // FULL schema sync with materialization and page load.
                let parent = w.db.directory()?;
                store::warm(&w.db);
                files::Hub::new(parent)
            })?;
            w.checkout = Some(hub.attach(self)?);
        }
        let result = w.materialize(paths);
        timing.mark("workspace-files");
        result
    }

    fn refresh(&self, batch: &files::Batch, settle: Option<Duration>) -> Result<()> {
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
        let mut outputs = crate::volume::Checkout::default();
        let mut sources = BTreeSet::new();
        let mut timing = crate::profile::Startup::start();
        for path in &batch.paths {
            let Some(name) = path.strip_prefix(root).ok().and_then(|p| p.to_str()) else {
                continue;
            };
            if !valid_name(name)
                || crate::inputs::project_file(name)
                || project.graph.entry.starts_with("src/")
                    && !name.starts_with("src/")
                    && !(name.starts_with("tasks/") && crate::assets::document(name))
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
                    .any(|dir| {
                        if sources.contains(dir) {
                            return false;
                        }
                        if outputs.is_output(root, dir) {
                            return true;
                        }
                        sources.insert(dir);
                        false
                    })
            {
                continue;
            }
            let expected = batch.expected.get(path);
            if expected.is_some() && (workspace.pool || !workspace.latest()) {
                continue;
            }
            let source = files::read(path)?;
            if let Some(hash) = expected
                && !matches!(&source, files::Source::Text(text) if crate::project::sha256(text).eq_ignore_ascii_case(hash))
            {
                continue;
            }
            if matches!(source, files::Source::Ignore) {
                continue;
            }
            if let files::Source::Text(text) = source {
                // Truncating an existing file and writing its replacement can
                // arrive as two events. Recheck this batch once without holding
                // the workspace lock. A deliberate empty save still commits.
                if text.is_empty()
                    && draft.contains(name)
                    && let Some(delay) = settle
                {
                    drop(workspace);
                    std::thread::sleep(delay);
                    return self.refresh(batch, None);
                }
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
            } else if draft.contains(name)
                && (!workspace.pool || workspace.tracked.contains(name))
                && !workspace.watch_echo(name, None)
            {
                changes.insert(name.to_owned(), None);
            }
        }
        if !changes.is_empty() {
            timing.mark("watch-read");
            if std::env::var_os("LIVEPAGE_PROFILE").as_deref() == Some("1".as_ref()) {
                eprintln!(
                    "livepage watch paths={} changes={}",
                    batch.paths.len(),
                    changes.len()
                );
            }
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
            self.publish(
                &mut candidate,
                if from_disk {
                    edit::Mode::Watcher
                } else {
                    edit::Mode::Draft
                },
            )?;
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

fn site_entry<'a>(entry: &'a str, site: &crate::project::Site) -> &'a str {
    if site.contains_key(entry) {
        entry
    } else {
        "index.html"
    }
}

pub(crate) fn update(
    entry: &str,
    frame: &Frame,
    prev: Option<&Frame>,
    runtime: Option<&str>,
) -> String {
    if let Some(site) = &frame.site {
        if prev
            .and_then(|f| f.site.as_ref())
            .is_some_and(|old| Arc::ptr_eq(old, site))
        {
            return json!({"revision":frame.revision,"site":entry,"unchanged":true}).to_string();
        }
        let scripts = prev.and_then(|f| f.site.as_ref()).is_some_and(|old| {
            old.iter().chain(site.iter()).any(|(p, _)| {
                (p.ends_with(".js") || p.ends_with(".mjs")) && old.get(p) != site.get(p)
            })
        });
        let entry = site_entry(entry, site);
        // Small standalone documents can render in srcdoc. Keep ordinary
        // navigation for scripts, links, assets and full documents.
        let inline = site.get(entry).filter(|html| {
            if frame.dev_port.is_some()
                || prev.is_some()
                || site.len() != 1
                || html.len() > 65536
                || html.contains('=')
            {
                return false;
            }
            let lower = html.to_ascii_lowercase();
            !["<script", "<base", "<link", "<form", "<style", "<!doctype"]
                .iter()
                .any(|tag| lower.contains(tag))
        });
        // Send small compiled changes with their revision. A later GET can
        // observe a newer save while the browser is still applying this one.
        let binding = prev.is_some() && crate::prepared::binding::active(site);
        let patch = site
            .get(crate::prepared::binding::SCRIPT)
            .filter(|code| binding && code.len() <= 128 * 1024);
        return json!({"revision":frame.revision,"incomplete":frame.incomplete,"site":entry,
            "root":frame.root_route,"hmr":frame.dev_port.is_some(),"vite":frame.vite,
            "scripts":scripts,"document":inline,"binding":binding,"patch":patch})
        .to_string();
    }
    let css = prev
        .is_none_or(|last| !Arc::ptr_eq(&frame.css, &last.css))
        .then_some(frame.css.as_str());
    json!({"revision":frame.revision,"incomplete":frame.incomplete,"entry":entry,"env":prev.is_none().then(||client_environment(ClientMode::Preview)),
        "changes":frame.view.delta(prev.map(|f|&f.view)), "css":css,"runtime":runtime})
    .to_string()
}

const INLINE_LIMIT: usize = 256 * 1024;

async fn stream(
    app: &Shared,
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
        if prev.is_some_and(|last| {
            last.site.is_some() != frame.site.is_some()
                || last.dev_port.is_some() && last.dev_port != frame.dev_port
                || last.root_route != frame.root_route
                || !Arc::ptr_eq(&frame.vendor, &last.vendor)
        }) {
            socket
                .send(Message::Text(r#"{"reload":true}"#.into()))
                .await?;
            break;
        }
        // The socket retains its largest output buffer. Serve the common
        // initial payload as shared HTTP bytes and keep only deltas here.
        let msg = if prev.is_none() && seen == Some(frame.revision) {
            Message::Text(json!({"received":frame.revision}).to_string().into())
        } else if app.template.is_some() && frame.revision == 0 && frame.dev_port.is_none() {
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
        if receipt.error.is_none() && frame.vite && !frame.incomplete {
            builds::schedule(app, frame.revision);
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
        // Runtime failures belong to one viewer. They must never block another
        // browser, a fresh sandbox check, or a build of valid source.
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
    let document = uri
        .query()
        .and_then(|s| s.strip_prefix("document=")?.parse::<u64>().ok());
    ws.max_message_size(8192)
        .max_frame_size(8192)
        .read_buffer_size(1024)
        .write_buffer_size(0)
        .on_upgrade(move |socket| async move {
            if let Some(seen) = document {
                tokio::select! {
                    ()=pages::notify(&app,socket,seen)=>{},
                    ()=access::revoked(session)=>{},
                    ()=app.shutdown()=>{}
                }
                return;
            }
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
                status.displayed = None;
                status.heading = None;
            }
            app.changed.notify_waiters();
        })
}

fn authorized(headers: &HeaderMap, bearer: &str) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        == Some(bearer)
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

async fn document(app: &App, query: Option<&str>) -> Html<Bytes> {
    let sandbox = query == Some("sandbox=1");
    if let Some(template) = &app.template {
        let latest = app.latest.borrow();
        // A fresh prepared Vite pool can load during inspector startup.
        // Defer native scripts and edited pages until the current revision arrives.
        if latest.as_ref().is_some_and(|frame| {
            frame.revision == 0 && frame.dev_port.is_none() && (!sandbox || frame.vite)
        }) {
            return Html(template.document.clone());
        }
        if !sandbox && let Some(bytes) = latest.as_deref().and_then(inline_document) {
            return Html(bytes);
        }
        return Html(Bytes::from_static(HTML.as_bytes()));
    }
    if sandbox {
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
    static SHELL: std::sync::OnceLock<Bytes> = std::sync::OnceLock::new();
    if let Some(frame) = latest.borrow().as_ref() {
        if let Some(bytes) = inline_document(frame) {
            return Html(bytes);
        }
        if frame.vendor.len() > INLINE_LIMIT {
            return Html(Bytes::from_static(HTML.as_bytes()));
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

// Reuse one inline first response across the entire pool. A private edit
// changes the revision and immediately stops using these shared bytes.
const TAGS: &str = r#"<script src="./vendor.js"></script><script src="./app.js"></script>"#;
// Let Chrome fetch the emitted entry while it starts the preview iframe.
// Only an existing same-origin Vite asset is eligible. The module executes
// in the inner document and keeps its URL, import base and script order.
fn entry_preload(site: &crate::project::Site, digest: Option<&[u8; 32]>) -> Option<String> {
    let html = site.get("index.html")?;
    if html.len() > 64 * 1024
        || html.contains("integrity=")
        || html
            .to_ascii_lowercase()
            .contains("content-security-policy")
    {
        return None;
    }
    let (_, tail) = html.split_once(r#"<script type="module" crossorigin src="/site/"#)?;
    let (path, _) = tail.split_once(r#""></script>"#)?;
    if !path.starts_with("assets/")
        || !path.ends_with(".js")
        || !livepage_rs::valid_path(path)
        || !site.contains_key(path)
    {
        return None;
    }
    let query = |name: &str| {
        digest
            .map(|key| downloads::version(key, name))
            .unwrap_or_default()
    };
    let version = query(path);
    let mut links = format!(
        r#"<link rel="preload" as="script" crossorigin href="/site/{path}{version}" fetchpriority="high">"#
    );
    // Start the critical Vite styles with the entry. Keep lazy route CSS
    // and links with media or integrity conditions in the application.
    for tail in html
        .split(r#"<link rel="stylesheet" crossorigin href="/site/"#)
        .skip(1)
        .take(3)
    {
        if let Some((css, _)) = tail.split_once(r#"">"#)
            && css.starts_with("assets/")
            && css.ends_with(".css")
            && livepage_rs::valid_path(css)
            && site.contains_key(css)
        {
            let version = query(css);
            links.push_str(&format!(
                r#"<link rel="preload" as="style" crossorigin href="/site/{css}{version}">"#
            ));
        }
    }
    Some(links)
}

// A literal closing tag ends an HTML script even inside a JS string.
// Also avoid the HTML parser's double-escaped script state and retain an
// external URL for code that locates its assets via currentScript.
fn inline_script(source: &str) -> bool {
    let has_comment = source.contains("<!--");
    !source.contains(['\0', '\r'])
        && !source.contains("currentScript")
        && !source.split('<').skip(1).any(|part| {
            (has_comment || part.starts_with('/'))
                && part
                    .strip_prefix('/')
                    .unwrap_or(part)
                    .get(..6)
                    .is_some_and(|tag| tag.eq_ignore_ascii_case("script"))
        })
}

#[test]
fn script_markup_requires_external_loading() {
    assert!(inline_script("a < b && c > 2"));
    assert!(inline_script(r#"el.innerHTML = "<script><\/script>""#));
    for code in [
        "'</sCriPt >'",
        "'<!--<SCRIPT>'",
        "document.currentScript.src",
        "a\0",
    ] {
        assert!(!inline_script(code));
    }
}

fn inline_document(frame: &Frame) -> Option<Bytes> {
    initial_document(frame, None)
}

fn initial_document(frame: &Frame, digest: Option<&[u8; 32]>) -> Option<Bytes> {
    // Skip serialization when the code alone exceeds the inline budget.
    let code: usize = frame.view.modules.values().map(|m| m.code.len()).sum();
    let app = code + frame.css.len();
    if app > INLINE_LIMIT {
        return None;
    }
    // Keep tiny runtimes in the frame. Larger bundles must not pass
    // through both JSON and an inline script allocation.
    let separate = frame.vendor.len() > 48 * 1024 || app + frame.vendor.len() > INLINE_LIMIT;
    let runtime = (!separate).then_some(frame.vendor.as_str());
    let payload = update(&frame.entry, frame, None, runtime);
    if payload.len() > INLINE_LIMIT {
        return None;
    }
    // A literal script end tag in a module cannot terminate the data element.
    let data = payload.replace('<', "\\u003c");
    let embed = separate
        && frame.site.is_none()
        && data.len() + frame.vendor.len() <= INLINE_LIMIT
        && inline_script(&frame.vendor);
    // Start the inner document while the browser is parsing the viewer.
    // The initial frame is selected by the server, never by a user path.
    let early = if frame.site.as_ref().is_some_and(|files| {
        site_entry(&frame.entry, files) == "index.html" && (frame.vite || files.len() > 1)
    }) {
        let src = if !frame.vite {
            "/site/index.html"
        } else if frame.root_route {
            "/"
        } else {
            "/site/"
        };
        let preload = frame
            .site
            .as_deref()
            .filter(|_| frame.vite && frame.dev_port.is_none())
            .and_then(|site| entry_preload(site, digest))
            .unwrap_or_default();
        format!(
            r#"{preload}<iframe data-livepage title="Page preview" fetchpriority="high" src="{src}" style="position:fixed;inset:0;border:0;height:100%;width:100%"></iframe>"#
        )
    } else {
        String::new()
    };
    let client = if frame.site.is_some() {
        format!("let first;\n{SOCKET}")
    } else {
        client()
    };
    let (start, end) = HTML.split_once(TAGS)?;
    let mut html = String::with_capacity(
        HTML.len()
            + early.len()
            + data.len()
            + client.len()
            + 192
            + if embed { frame.vendor.len() } else { 0 },
    );
    html.push_str(start);
    html.push_str(&early);
    if embed {
        html.push_str("<script data-livepage-vendor>");
        html.push_str(&frame.vendor);
        html.push_str("\n;document.currentScript?.remove()</script>");
    } else if separate {
        html.push_str(r#"<script src="./vendor.js"></script>"#);
    }
    html.push_str(r#"<script id="lp-first" type="application/json">"#);
    html.push_str(&data);
    html.push_str("</script><script>");
    html.push_str(&client);
    html.push_str("</script>");
    html.push_str(end);
    Some(Bytes::from(html))
}

fn inner_route(app: &App, headers: &HeaderMap) -> bool {
    headers.get("sec-fetch-dest").is_some_and(|v| v == "iframe")
        && headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "same-origin")
        && app.latest.borrow().as_ref().is_some_and(|f| f.root_route)
}

fn preview(router: Router) -> Router {
    const JS: [(header::HeaderName, &str); 2] = [
        (header::CONTENT_TYPE, "text/javascript"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    router
        .route(
            "/connect",
            get(|| async { Html(include_str!("../web/connect.html")) }),
        )
        .route(
            "/v2/connect",
            post(access::connect)
                .delete(access::disconnect)
                .layer(DefaultBodyLimit::max(128)),
        )
        .merge(control::routes())
        .route(
            "/",
            get(
                |Extension(app): Extension<Shared>, uri: Uri, headers: HeaderMap| async move {
                    if let Err(error) = vite::Idle::wake(&app).await {
                        return (StatusCode::SERVICE_UNAVAILABLE, error.to_string())
                            .into_response();
                    }
                    // A same-origin editor also uses an iframe. Keep explicit
                    // viewer URLs on the shell so they receive live edits.
                    let viewer = uri.query().is_some_and(|query| {
                        query.split('&').any(|field| {
                            field.starts_with("preview=") || field.starts_with("paired=")
                        })
                    });
                    if !viewer && inner_route(&app, &headers) {
                        return downloads::site_index(
                            Extension(app),
                            Uri::from_static("/site/"),
                            headers,
                        )
                        .await;
                    }
                    app.warm_journal();
                    let document = document(&app, uri.query()).await;
                    (
                        [
                            (header::REFERRER_POLICY, "no-referrer"),
                            (header::CACHE_CONTROL, "no-store"),
                        ],
                        document,
                    )
                        .into_response()
                },
            ),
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
                    .map_or_else(Bytes::new, |f| downloads::text_bytes(&f.vendor));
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
                            template
                                .wire
                                .get_or_init(|| {
                                    let frame = &template.initial;
                                    Bytes::from(update(&frame.entry, frame, None, None))
                                })
                                .clone(),
                        )
                    })
                    .ok_or(StatusCode::NOT_FOUND)
            }),
        )
        .route("/events", get(events))
        .route("/site/", get(downloads::site_index))
        .route("/site/{*name}", get(site_file))
        .route("/actions/{key}/{id}", get(actions))
        .route("/mapped/{key}/{rev}", get(mapped))
        .route("/review/{key}/{rev}/{mode}/{*name}", get(review))
        .route("/download/{key}/{base}", get(download))
        .fallback(get(
            |Extension(app): Extension<Shared>, uri: Uri, headers: HeaderMap| async move {
                let name = uri.path().trim_start_matches('/');
                // Bundled Vite 8.2 and 8.3 emit this one request at the origin
                // root even when the development base is /site/.
                if name == "@vite/lazy"
                    && let Some(query) = uri.query()
                    && app
                        .latest
                        .borrow()
                        .as_ref()
                        .is_some_and(|f| f.dev_port.is_some())
                    && let Ok(target) = format!("/site/@vite/lazy?{query}").parse()
                {
                    return site_file(Extension(app), Path(name.to_owned()), target, headers).await;
                }
                if let Some(response) = pages::direct(&app, name) {
                    return response;
                }
                if !name.starts_with("v2/")
                    && !name.starts_with("api/")
                    && !name.contains('.')
                    && !app.assets.contains_key(name)
                    && inner_route(&app, &headers)
                {
                    return downloads::site_index(
                        Extension(app),
                        Uri::from_static("/site/"),
                        headers,
                    )
                    .await;
                }
                asset(&app, name).await
            },
        ))
        .layer(DefaultBodyLimit::max(MAX_BYTES * 2))
        .layer(axum::middleware::from_fn(access::guard))
}

// A small frame can follow the WebSocket upgrade before Chrome acknowledges it.
fn preview_socket(socket: &mut tokio::net::TcpStream) {
    if let Err(error) = socket.set_nodelay(true) {
        eprintln!("preview TCP_NODELAY: {error}");
    }
}

fn listen(
    start: impl FnOnce(String, String, &mut Value) -> Result<(Router, Option<Shared>)>,
) -> Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let host = listener.local_addr()?.to_string();
    let token = token()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(crate::limits::workers())
        .enable_all()
        .build()?;
    let mut credentials = json!({"url":format!("http://{host}/"),"token":token});
    let (router, app) = {
        let _guard = runtime.enter();
        start(host, token, &mut credentials)?
    };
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
    let has_preview = app.is_some();
    if let Some(app) = app {
        app.prime();
        credentials["agentToken"] = json!(app.agent_token);
        credentials["sourceToken"] = json!(app.source_token);
        credentials["previewUrl"] = json!(app.preview_url());
        credentials["error"] = json!(app.status().error);
    }
    println!("{credentials}");
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::from_std(listener)?.tap_io(move |socket| {
            if has_preview {
                preview_socket(socket);
            }
        });
        axum::serve(listener, router).await
    })?;
    Ok(())
}

fn local(
    mut project: Project,
    storage: Storage,
    vite_host: Option<String>,
) -> Result<(Workspace, Option<String>)> {
    let mut profile = crate::profile::Startup::start();
    let db = store::open(&project, storage)?;
    if store::recover(&db, &project.root)? {
        project = Project::open(project.root, project.graph.entry)?;
    }
    if let Some(host) = vite_host {
        project.local_vite(host)?;
    }
    let mut workspace = Workspace::new(project, db, "local".into(), Session::Local)?;
    profile.mark("journal");
    let error = if workspace.project.waiting {
        None
    } else {
        workspace.project.render().err().map(|err| err.to_string())
    };
    Ok((workspace, error))
}

pub fn serve(project: Project, storage: Storage) -> Result<()> {
    let (workspace, error) = local(project, storage, None)?;
    listen(|host, token, _| {
        let app = App::new(workspace, host, &token, None, error)?;
        Ok((
            preview(Router::new()).layer(Extension(Arc::clone(&app))),
            Some(app),
        ))
    })
}

// Ports separate origins, but Chrome can keep the same renderer for all
// loopback ports. Periodically change the site at a new workspace boundary.
// Each workspace keeps its own advertised host and exact Host/Origin checks.
fn pool_host(port: u16) -> String {
    static SEQUENCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let index = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let host = if (index / 6).is_multiple_of(2) {
        "127.0.0.1"
    } else {
        "localhost"
    };
    format!("{host}:{port}")
}

struct Reservation {
    id: String,
    secret: String,
    app: Shared,
}

struct Pool {
    next: Mutex<Option<Reservation>>,
    db: Database,
    bearer: String,
    template: Project,
    payload: Arc<Template>,
    router: Router,
    sessions: Mutex<BTreeMap<String, (Shared, tokio::sync::OwnedSemaphorePermit)>>,
    slots: Arc<tokio::sync::Semaphore>,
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
    let permit = pool.acquire()?;
    #[derive(Deserialize, Default)]
    struct Create {
        id: Option<String>,
        files: Option<Vec<String>>,
        editing: Option<bool>,
    }
    let request: Create = if body.is_empty() {
        Create::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?
    };
    // Materializing source is independent of starting a development server.
    let editing = request.editing.unwrap_or(false);
    if !editing && request.id.is_none() {
        let spare = pool.next.lock().map_err(|_| unavailable)?.take();
        if let Some(next) = spare {
            // This origin already has a listener. A cancelled checkout or
            // invalid path must close it without handing its state to a retry.
            let mut guard = Opening(Some((&next.app, &pool)));
            let directory = expose(&next.app, request.files).await?;
            guard.0 = None;
            drop(guard);
            return pool.assign(next, permit, directory);
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| unavailable)?;
    let host = pool_host(listener.local_addr().map_err(|_| unavailable)?.port());
    let secret = token().map_err(|_| unavailable)?;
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
    let mut project = pool.template.clone();
    project.host = Some(host.clone());
    let key = id.clone();
    let open = move || -> Result<Workspace> {
        let mut w = Workspace::new(
            project,
            db,
            key,
            if resume {
                Session::Reopen
            } else {
                Session::New
            },
        )?;
        if editing {
            w.project.start_editing()?;
        }
        Ok(w)
    };
    let workspace = if resume || editing {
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
    let directory = expose(&app, request.files).await?;
    pool.serve(app.clone(), listener);
    pool.assign(Reservation { id, secret, app }, permit, directory)
}

struct Opening<'a>(Option<(&'a App, &'a Pool)>);

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        if let Some((app, pool)) = self.0 {
            app.closed.send_replace(true);
            // Allow the next origin to warm, without displacing another
            // workspace's active inspection on a failed file request.
            if pool
                .sessions
                .lock()
                .is_ok_and(|sessions| sessions.is_empty())
            {
                #[cfg(unix)]
                crate::inspector::rearm();
            }
        }
    }
}

async fn expose(app: &Shared, files: Option<Vec<String>>) -> Result<Value, StatusCode> {
    let Some(paths) = files else {
        return Ok(Value::Null);
    };
    let handle = Arc::clone(app);
    let mut value = tokio::task::spawn_blocking(move || handle.files(&paths))
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(value["directory"].take())
}

impl Pool {
    fn acquire(&self) -> Result<tokio::sync::OwnedSemaphorePermit, StatusCode> {
        if crate::limits::pressure() {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        Arc::clone(&self.slots)
            .try_acquire_owned()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
    }

    fn assign(
        &self,
        reservation: Reservation,
        permit: tokio::sync::OwnedSemaphorePermit,
        directory: Value,
    ) -> Result<Json<Value>, StatusCode> {
        let Reservation { id, secret, app } = reservation;
        let credentials = json!({"id":id,"directory":directory,"url":format!("http://{}/",app.host),"token":secret,"previewUrl":app.preview_url(),"agentToken":app.agent_token,"sourceToken":app.source_token});
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if sessions.contains_key(&id) {
            app.closed.send_replace(true);
            return Err(StatusCode::CONFLICT);
        }
        // Do not wait for the first Vite save to open the shared journal.
        // Unassigned pools and native read-only workspaces remain lazy.
        if self.payload.initial.vite {
            store::warm(&self.db);
        }
        sessions.insert(id, (app, permit));
        Ok(Json(credentials))
    }

    // Mount one unclaimed template at its final origin. Hand it off exactly
    // once. Never hand a used DOM, storage or credentials to another editor.
    #[cfg(unix)]
    fn reserve(&self) -> Result<()> {
        if !crate::inspector::enabled() || crate::limits::pressure() {
            return Ok(());
        }
        let mut next = self.next.lock().map_err(|_| anyhow!("pool unavailable"))?;
        if next.is_some() {
            return Ok(());
        }
        *next = Some(self.anonymous()?);
        Ok(())
    }

    fn anonymous(&self) -> Result<Reservation> {
        let socket = std::net::TcpListener::bind("127.0.0.1:0")?;
        socket.set_nonblocking(true)?;
        let host = pool_host(socket.local_addr()?.port());
        let listener = tokio::net::TcpListener::from_std(socket)?;
        let (secret, id) = (token()?, token()?);
        let mut project = self.template.clone();
        project.host = Some(host.clone());
        let workspace = Workspace::new(project, Arc::clone(&self.db), id.clone(), Session::New)?;
        let app = App::new(
            workspace,
            host,
            &secret,
            Some(Arc::clone(&self.payload)),
            None,
        )?;
        #[cfg(unix)]
        if crate::inspector::enabled() {
            crate::inspector::rearm();
        }
        self.serve(Arc::clone(&app), listener);
        Ok(Reservation { id, secret, app })
    }

    fn serve(&self, app: Shared, listener: tokio::net::TcpListener) {
        if app.latest.borrow().as_ref().is_some_and(|f| f.vite) {
            vite::Idle::monitor(&app);
        }
        app.prime();
        // Layer the workspace handle around the single shared route table.
        let service = Extension(Arc::clone(&app)).layer(self.router.clone());
        let router = axum::ServiceExt::<axum::extract::Request>::into_make_service(service);
        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener.tap_io(preview_socket), router)
                .with_graceful_shutdown(async move {
                    app.shutdown().await;
                })
                .await
            {
                eprintln!("workspace: {err}");
            }
        });
    }
}

async fn remove(
    State(pool): State<Arc<Pool>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> StatusCode {
    if !authorized(&headers, &pool.bearer) {
        return StatusCode::UNAUTHORIZED;
    }
    let (app, _permit) = {
        let Ok(mut sessions) = pool.sessions.lock() else {
            return StatusCode::INTERNAL_SERVER_ERROR;
        };
        let Some(session) = sessions.remove(&id) else {
            return StatusCode::NOT_FOUND;
        };
        session
    };
    app.closed.send_replace(true);
    #[cfg(unix)]
    if pool.sessions.lock().is_ok_and(|s| s.is_empty())
        && let Err(error) = pool.reserve()
    {
        eprintln!("inspector reservation: {error}");
    }
    if app
        .latest
        .send_replace(None)
        .is_some_and(|f| f.dev_port.is_some())
    {
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(mut workspace) = app.project.lock() {
                workspace.project.return_worker();
            }
        })
        .await;
    }
    StatusCode::NO_CONTENT
}

pub enum Start {
    Pool,
    Workspace,
}

pub fn pool(template: Project, start: Start) -> Result<()> {
    let mut profile = crate::profile::Startup::start();
    #[cfg(feature = "bench-nfs")]
    crate::nfs::report("cache");
    let frame = template
        .frame
        .as_ref()
        .ok_or_else(|| anyhow!("missing cached page"))?;
    let index = template
        .cache_digest
        .as_ref()
        .and_then(|digest| downloads::version_modules(frame.site.as_deref()?, digest));
    let digest = index.as_ref().and(template.cache_digest.as_ref());
    let payload = Arc::new(Template {
        index,
        digest: template.cache_digest,
        document: initial_document(frame, digest)
            .unwrap_or_else(|| Bytes::from_static(HTML.as_bytes())),
        // The inline viewer already has this data. Serialize the fallback
        // only when a browser actually asks for it.
        wire: Default::default(),
        initial: Arc::clone(frame),
        script: std::sync::OnceLock::new(),
        files: Default::default(),
    });
    listen(|_, token, credentials| {
        let pool = Arc::new(Pool {
            next: Mutex::default(),
            db: store::open(&template, Storage::Pool)?,
            bearer: format!("Bearer {token}"),
            template,
            payload,
            router: preview(Router::new()),
            sessions: Mutex::default(),
            slots: Arc::new(tokio::sync::Semaphore::new(crate::limits::workspaces())),
        });
        match start {
            Start::Workspace => {
                let permit = pool
                    .acquire()
                    .map_err(|_| anyhow!("workspace unavailable"))?;
                let first = pool.anonymous()?;
                // Open the journal while the first page loads. A concurrent save
                // joins the same OnceCell and still waits for its FULL commit.
                store::warm(&pool.db);
                credentials["workspace"] = pool
                    .assign(first, permit, Value::Null)
                    .map_err(|_| anyhow!("cannot register workspace"))?
                    .0;
            }
            Start::Pool =>
            {
                #[cfg(unix)]
                if let Err(error) = pool.reserve() {
                    eprintln!("inspector reservation: {error}");
                }
            }
        }
        let router = Router::new()
            .route("/v2/workspaces", post(create))
            .route("/v2/workspaces/{id}", delete(remove))
            .with_state(pool);
        profile.mark("pool-ready");
        Ok((router, None))
    })
}
