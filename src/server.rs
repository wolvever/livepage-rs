use crate::project::{CLIENT, Frame, HTML, Project, RUNTIME, environment, source_root};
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
use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use tokio::sync::{Notify, watch};
use tower_layer::Layer;

#[derive(Default, Serialize)]
struct Status {
    revision: u64,
    displayed: Option<u64>,
    error: Option<String>,
    clients: usize,
    #[serde(skip)]
    heading: Option<String>,
}

struct App {
    project: Mutex<Project>,
    latest: watch::Sender<Option<Arc<Frame>>>,
    status: Mutex<Status>,
    entry: String,
    bearer: String,
    viewer: String,
    host: String,
    template: Option<Bytes>,
    closed: watch::Sender<bool>,
    changed: Notify,
}

type Shared = Arc<App>;

impl App {
    fn new(
        project: Project,
        host: String,
        secret: &str,
        template: Option<Bytes>,
        error: Option<String>,
    ) -> Result<Shared> {
        Ok(Arc::new(Self {
            entry: project.graph.entry.to_owned(),
            latest: watch::channel(project.frame.clone()).0,
            project: Mutex::new(project),
            status: Mutex::new(Status {
                error,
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

    fn publish(&self, project: &mut Project) -> Value {
        let result = project.render();
        let mut status = self.status();
        status.revision = project.graph.draft.revision;
        status.error = None;
        match result {
            Ok(frame) => {
                self.latest.send_replace(Some(frame));
            }
            Err(err) => status.error = Some(err.to_string()),
        }
        self.changed.notify_waiters();
        json!(*status)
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
                    return json!({"url":self.preview_url(),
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

    fn apply(&self, edit: Edit) -> Result<Value> {
        let mut project = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        project.graph.apply(&edit)?;
        Ok(self.publish(&mut project))
    }

    fn refresh(&self, paths: BTreeSet<std::path::PathBuf>) -> Result<()> {
        let mut project = self
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        let draft = &project.graph.draft;
        let mut changes = BTreeMap::new();
        for path in paths {
            let Some(name) = path
                .strip_prefix(&project.root)
                .ok()
                .and_then(|p| p.to_str())
            else {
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
            if path.is_file() && path.canonicalize()? == path {
                if path.metadata()?.len() > u64::try_from(MAX_BYTES)? {
                    continue;
                }
                let text = fs::read_to_string(&path)?;
                if draft.text(name).as_deref() != Some(&text) {
                    changes.insert(name.to_owned(), Some(Change::Set(text)));
                }
            } else if draft.contains(name) {
                changes.insert(name.to_owned(), None);
            }
        }
        if !changes.is_empty() {
            let edit = Edit {
                base: draft.revision,
                changes,
            };
            project.graph.apply(&edit)?;
            self.publish(&mut project);
        }
        Ok(())
    }
}

fn watch_files(app: Shared) -> Result<notify::RecommendedWatcher> {
    let (tx, rx) = mpsc::channel();
    let mut watcher =
        notify::recommended_watcher(move |result: notify::Result<notify::Event>| match result {
            Ok(event) if !event.kind.is_access() => {
                if let Err(e) = tx.send(event.paths) {
                    eprintln!("{e}");
                }
            }
            Err(e) => eprintln!("watch: {e}"),
            _ => {}
        })?;
    let root = app
        .project
        .lock()
        .map_err(|_| anyhow!("project unavailable"))?
        .root
        .to_owned();
    watcher.watch(&source_root(&root, &app.entry), RecursiveMode::Recursive)?;
    thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            thread::sleep(Duration::from_millis(2));
            let paths = first.into_iter().chain(rx.try_iter().flatten()).collect();
            if let Err(e) = app.refresh(paths) {
                eprintln!("watch: {e}");
            }
        }
    });
    Ok(watcher)
}

#[derive(Deserialize)]
struct Receipt {
    revision: u64,
    heading: Option<String>,
    error: Option<String>,
}

fn update(entry: &str, frame: &Frame, prev: Option<&Frame>) -> String {
    let css = prev
        .is_none_or(|last| !Arc::ptr_eq(&frame.css, &last.css))
        .then_some(frame.css.as_str());
    json!({"revision":frame.revision,"incomplete":frame.incomplete,"entry":entry,"env":prev.is_none().then(environment),
        "changes":frame.view.delta(prev.map(|f|&f.view)), "css":css})
    .to_string()
}

async fn stream(app: &App, mut socket: WebSocket) -> Result<()> {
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
        let msg = if app.template.is_some() && frame.revision == 0 {
            Message::Text(r#"{"template":true}"#.into())
        } else {
            Message::Text(update(&app.entry, &frame, prev).into())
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
        if receipt.revision == status.revision {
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
    ws: WebSocketUpgrade,
) -> Response {
    if headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
        != Some(&format!("http://{}", app.host))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.read_buffer_size(1024)
        .write_buffer_size(0)
        .on_upgrade(move |socket| async move {
            app.status().clients += 1;
            tokio::select! {
                result = stream(&app, socket) => if let Err(err) = result {
                    eprintln!("viewer: {err}");
                },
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

async fn agent(
    Extension(app): Extension<Shared>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&headers, &app.bearer) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if uri.path() == "/state" {
        return Json(json!(*app.status())).into_response();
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
    let work = if uri.path() == "/inspect" {
        let Ok(query) = serde_json::from_slice::<Inspect>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        tokio::task::spawn_blocking(move || {
            app.project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?
                .inspect(query.path.as_deref(), query.offset)
        })
    } else if matches!(uri.path(), "/build" | "/release") {
        let Ok(build) = serde_json::from_slice::<Build>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        tokio::task::spawn_blocking(move || {
            let release = app
                .project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?
                .release(build.base)?;
            let changed = release.delta(&build.known);
            if uri.path() == "/build" {
                return Ok(json!(changed));
            }
            Ok(
                json!({"revision":build.base,"files":release.manifest(),"changed":changed.keys().collect::<Vec<_>>(),"previewUrl":app.preview_url(),
                "downloadUrl":format!("http://{}/download/{}/{}",app.host,app.viewer,build.base)}),
            )
        })
    } else {
        let Ok(edit) = serde_json::from_slice::<Edit>(&body) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        tokio::task::spawn_blocking(move || app.apply(edit))
    };
    match work.await {
        Ok(Ok(result)) => Json(result).into_response(),
        Ok(Err(err)) => {
            (StatusCode::CONFLICT, Json(json!({"error":err.to_string()}))).into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn download(
    Extension(app): Extension<Shared>,
    Path((key, base)): Path<(String, u64)>,
) -> Response {
    if key != app.viewer {
        return StatusCode::NOT_FOUND.into_response();
    }
    let result = tokio::task::spawn_blocking(move || {
        let release = app
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?
            .release(base)?;
        release.archive()
    })
    .await;
    match result {
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, "application/zip".to_owned()),
                (header::CACHE_CONTROL, "no-store".to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=livepage-r{base}.zip"),
                ),
            ],
            bytes,
        )
            .into_response(),
        Ok(Err(err)) => (StatusCode::CONFLICT, err.to_string()).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn token() -> Result<String> {
    let mut random = [0u8; 24];
    getrandom::fill(&mut random).map_err(|e| anyhow!("{e}"))?;
    Ok(random.iter().map(|b| format!("{b:02x}")).collect())
}

fn preview() -> Router {
    const JS: [(header::HeaderName, &str); 2] = [
        (header::CONTENT_TYPE, "text/javascript"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    Router::new()
        .route(
            "/",
            get(|| async { ([(header::REFERRER_POLICY, "no-referrer")], Html(HTML)) }),
        )
        .route(
            "/app.js",
            get(move || async move {
                (
                    JS,
                    format!("{RUNTIME}\n{CLIENT}\n{}", include_str!("../web/socket.js")),
                )
            }),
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
                    .clone()
                    .map(|bytes| {
                        (
                            [
                                (header::CONTENT_TYPE, "application/json"),
                                (header::CACHE_CONTROL, "no-store"),
                            ],
                            bytes,
                        )
                    })
                    .ok_or(StatusCode::NOT_FOUND)
            }),
        )
        .route("/events", get(events))
        .route("/preview", post(agent))
        .route("/inspect", post(agent))
        .route("/edit", post(agent))
        .route("/release", post(agent))
        .route("/download/{key}/{base}", get(download))
        .route("/build", post(agent))
        .route("/state", get(agent))
        .layer(DefaultBodyLimit::max(MAX_BYTES * 2))
}

fn listen(start: impl FnOnce(String, String) -> Result<(Router, Option<Shared>)>) -> Result<()> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let host = listener.local_addr()?.to_string();
    let token = token()?;
    let (router, app) = start(host.to_owned(), token.to_owned())?;
    let _watcher = app
        .as_ref()
        .map(|a| watch_files(Arc::clone(a)))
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

pub fn serve(mut project: Project) -> Result<()> {
    let error = project.render().err().map(|err| err.to_string());
    listen(|host, token| {
        let app = App::new(project, host, &token, None, error)?;
        Ok((preview().layer(Extension(Arc::clone(&app))), Some(app)))
    })
}

struct Pool {
    bearer: String,
    template: Project,
    payload: Bytes,
    router: Router,
    sessions: Mutex<BTreeMap<String, Shared>>,
}

async fn create(
    State(pool): State<Arc<Pool>>,
    headers: HeaderMap,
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
    let id = token().map_err(|_| unavailable)?;
    let app = App::new(
        pool.template.clone(),
        host.to_owned(),
        &secret,
        Some(pool.payload.clone()),
        None,
    )
    .map_err(|_| unavailable)?;
    let preview_url = app.preview_url();
    pool.sessions
        .lock()
        .map_err(|_| unavailable)?
        .insert(id.to_owned(), Arc::clone(&app));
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
        json!({"id":id,"url":format!("http://{host}/"),"token":secret,"previewUrl":preview_url}),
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
    let payload = Bytes::from(update(&template.graph.entry, frame, None));
    listen(|_, token| {
        let pool = Arc::new(Pool {
            bearer: format!("Bearer {token}"),
            template,
            payload,
            router: preview(),
            sessions: Mutex::default(),
        });
        let router = Router::new()
            .route("/workspaces", post(create))
            .route("/workspaces/{id}", delete(remove))
            .with_state(pool);
        Ok((router, None))
    })
}
