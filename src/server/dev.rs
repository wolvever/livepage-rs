// A single runtime serves each project on a separate loopback origin.
use super::*;
use anyhow::{Context, ensure};
use std::path::PathBuf;

struct SessionFile(PathBuf);

impl Drop for SessionFile {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(&self.0) {
            eprintln!("session cleanup: {e}");
        }
    }
}

fn open(
    root: PathBuf,
    entry: Option<String>,
    port: u16,
) -> Result<(
    std::net::TcpListener,
    Shared,
    notify::RecommendedWatcher,
    SessionFile,
    Value,
)> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", port))
        .with_context(|| format!("port {port} unavailable, omit --port for a free port"))?;
    listener.set_nonblocking(true)?;
    let host = listener.local_addr()?.to_string();
    let secret = token()?;
    let storage = if entry.is_some() {
        Storage::Local
    } else {
        Storage::Auto
    };
    let project = Project::discover(root.clone(), entry)?;
    let dir = source_root(&root, &project.graph.entry);
    let state = root.join(".livepage");
    ensure!(!state.is_symlink(), "symlinked session directory");
    fs::create_dir_all(&state)?;
    let file = state.join("session.json");
    if file.exists()
        && crate::agent::Client::local(&root)
            .and_then(|c| c.call("state", &json!({})))
            .is_ok()
    {
        anyhow::bail!("already running, use livepage preview or livepage stop")
    }
    let (workspace, error) = super::local(project, storage)?;
    let app = App::new(workspace, host.clone(), &secret, None, error)?;
    let watcher = files::local(&app, if dir.is_dir() { &dir } else { &root })?;
    let mut tmp = tempfile::NamedTempFile::new_in(&state)?;
    serde_json::to_writer(
        &mut tmp,
        &json!({"url":format!("http://{host}/"),"token":secret}),
    )?;
    if !state.join(".gitignore").exists() {
        use std::io::Write;
        fs::File::create_new(state.join(".gitignore"))?.write_all(b"*\n")?;
    }
    tmp.persist(&file)?;
    let status = app.status();
    let info = json!({"root":root,"pid":std::process::id(),"url":app.preview_url(),
        "entry":app.entry,"waiting":status.waiting,"error":status.error});
    drop(status);
    Ok((listener, app, watcher, SessionFile(file), info))
}

async fn stop(Extension(app): Extension<Shared>, headers: HeaderMap) -> Response {
    if !authorized(&headers, &app.bearer) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    app.closed.send_replace(true);
    Json(json!({"stopped":true})).into_response()
}

pub fn run(
    roots: Vec<PathBuf>,
    entry: Option<String>,
    port: u16,
    json_output: crate::cli::Format,
) -> Result<()> {
    ensure!(port == 0 || roots.len() == 1, "use --port with one folder");
    ensure!(
        roots.iter().collect::<BTreeSet<_>>().len() == roots.len(),
        "duplicate project folder"
    );
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(8)
        .build()?
        .block_on(async move {
            let mut jobs = Vec::new();
            for root in roots {
                let entry = entry.clone();
                jobs.push(tokio::task::spawn_blocking(move || {
                    let name = root.display().to_string();
                    open(root, entry, port).with_context(|| name)
                }));
            }
            let mut servers = tokio::task::JoinSet::new();
            let mut list = Vec::new();
            for job in jobs {
                let (socket, app, watcher, session, info) = job.await??;
                list.push(info);
                let listener = tokio::net::TcpListener::from_std(socket)?;
                let router = preview()
                    .route("/stop", post(stop))
                    .layer(Extension(Arc::clone(&app)));
                servers.spawn(async move {
                    let _resources = (watcher, session);
                    axum::serve(listener, router)
                        .with_graceful_shutdown(async move { app.shutdown().await })
                        .await
                });
            }
            crate::cli::started(&Value::Array(list), json_output)?;
            while let Some(result) = servers.join_next().await {
                result??;
            }
            Ok(())
        })
}
