// A single runtime serves each project on a separate loopback origin.
use super::*;
use anyhow::{Context, ensure};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Auto,
    Vite,
}

struct SessionFile {
    path: PathBuf,
    #[cfg(unix)]
    _lock: Arc<fs::File>,
}

impl Drop for SessionFile {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(&self.path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("session cleanup: {e}");
        }
    }
}

// A live owner can still be publishing session.json. Take the lease once
// and pass it to the new server, or join the existing registration.
#[cfg(unix)]
fn claim(root: &std::path::Path) -> Result<Option<Arc<fs::File>>> {
    let dir = fs::File::open(root)?;
    match dir.try_lock() {
        Ok(()) => Ok(Some(Arc::new(dir))),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

fn open(
    root: PathBuf,
    #[cfg(unix)] lease: Arc<fs::File>,
    entry: Option<String>,
    port: u16,
    engine: Engine,
) -> Result<(
    std::net::TcpListener,
    Shared,
    notify::RecommendedWatcher,
    Arc<SessionFile>,
    Value,
)> {
    let mut profile = crate::profile::Startup::start();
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
    let state = root.join(".livepage");
    ensure!(!state.is_symlink(), "symlinked session directory");
    // A first launch can create its own index during discovery. Register
    // that new session synchronously, as for any other cold checkout.
    let cached = cfg!(unix) && state.join("cache").is_dir();
    profile.mark("session-lock");
    let project = Project::for_dev(root.clone(), entry)?;
    profile.mark("discovery");
    let use_vite = engine == Engine::Vite || storage == Storage::Auto && project.prefers_vite_dev();
    if use_vite {
        ensure!(
            root.join("node_modules/vite").is_dir(),
            "install project Vite first"
        );
    }
    let dir = source_root(&root, &project.graph.entry);
    let early = cfg!(unix)
        && project.waiting
        && !state.exists()
        && std::env::var_os("LIVEPAGE_DAEMON").is_none();
    let file = state.join("session.json");
    #[cfg(not(unix))]
    if file.exists()
        && crate::agent::Client::local(&root)
            .and_then(|c| c.call("preview", &json!({})))
            .is_ok()
    {
        anyhow::bail!("already running, use livepage preview or livepage stop")
    }
    let (workspace, error) = super::local(project, storage, use_vite.then(|| host.clone()))?;
    #[cfg(unix)]
    workspace.db.lease.get_or_init(|| Arc::clone(&lease));
    profile.mark("workspace-and-render");
    let prepared = workspace.project.dev.is_some()
        && workspace
            .project
            .frame
            .as_ref()
            .is_some_and(|frame| frame.dev_port.is_none());
    let app = App::new(workspace, host.clone(), &secret, None, error)?;
    let watcher = files::local(&app, if dir.is_dir() { &dir } else { &root })?;
    profile.mark("app-and-watch");
    let session = Arc::new(SessionFile {
        path: file,
        #[cfg(unix)]
        _lock: lease,
    });
    // A cached preview already has its source and a directory lease.
    // Browser requests do not need CLI credentials. Keep stale session
    // replacement and recovered revisions synchronous.
    let cached = cached && app.status().revision == 0 && !session.path.try_exists()?;
    let guard = Arc::clone(&session);
    let register = move || -> Result<()> {
        fs::create_dir_all(&state)?;
        ensure!(!state.is_symlink(), "symlinked session directory");
        let mut tmp = tempfile::NamedTempFile::new_in(&state)?;
        use std::io::Write;
        let data = json!({"url":format!("http://{host}/"),"token":secret});
        tmp.write_all(&serde_json::to_vec(&data)?)?;
        if !state.join(".gitignore").exists() {
            fs::File::create_new(state.join(".gitignore"))?.write_all(b"*\n")?;
        }
        tmp.persist(&guard.path)?;
        Ok(())
    };
    if early || cached {
        let closed = app.closed.clone();
        let mut first = app.latest.subscribe();
        tokio::spawn(async move {
            // Give the editor's first write priority over metadata on slow disks.
            // No source yet? Register in time for CLI discovery anyway.
            if early && first.borrow().is_none() {
                tokio::select! {
                    _=first.changed()=>{},
                    ()=tokio::time::sleep(Duration::from_millis(120))=>{}
                }
            }
            match tokio::task::spawn_blocking(register).await {
                Ok(Ok(())) => return,
                Ok(Err(err)) => eprintln!("cannot register session: {err}"),
                Err(err) => eprintln!("session task: {err}"),
            }
            closed.send_replace(true);
        });
    } else {
        register()?;
    }
    profile.mark("registration");
    let status = app.status();
    let info = json!({"root":root,"pid":std::process::id(),"url":app.preview_url(),
        "entry":app.entry,"prepared":prepared,"waiting":status.waiting,"error":status.error});
    drop(status);
    Ok((listener, app, watcher, session, info))
}

async fn stop(Extension(app): Extension<Shared>) -> Response {
    app.closed.send_replace(true);
    Json(json!({"stopped":true})).into_response()
}

pub fn run(
    roots: Vec<PathBuf>,
    entry: Option<String>,
    port: u16,
    engine: Engine,
    json_output: crate::cli::Format,
) -> Result<()> {
    crate::limits::monitor();
    ensure!(port == 0 || roots.len() == 1, "use --port with one folder");
    ensure!(
        roots.iter().collect::<BTreeSet<_>>().len() == roots.len(),
        "duplicate project folder"
    );
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(crate::limits::workers())
        .build()?
        .block_on(async move {
            let mut jobs = Vec::new();
            let mut list = vec![Value::Null; roots.len()];
            for (index, root) in roots.into_iter().enumerate() {
                #[cfg(unix)]
                let lease = claim(&root)?;
                #[cfg(unix)]
                let running = lease.is_none();
                #[cfg(not(unix))]
                let running = root.join(".livepage/session.json").is_file();
                if port == 0 && running {
                    let dir = root.clone();
                    let existing = tokio::task::spawn_blocking(move || {
                        crate::agent::Client::local(&dir)
                            .and_then(|client| client.call("preview", &json!({})))
                    })
                    .await?;
                    if let Ok(mut info) = existing
                        && info["url"].is_string()
                    {
                        ensure!(
                            entry.as_ref().is_none_or(|path| info["entry"] == *path
                                && info["engine"] != "vite-dev"
                                && info["engine"] != "vite"),
                            "stop the current preview before switching entries"
                        );
                        ensure!(
                            engine == Engine::Auto
                                || info["engine"] == "vite-dev"
                                || info["engine"] == "vite",
                            "stop the current preview before switching to dev --vite"
                        );
                        info["prepared"] = json!(info["engine"] == "vite");
                        info["root"] = json!(root);
                        list[index] = info;
                        continue;
                    }
                }
                #[cfg(unix)]
                let lease =
                    lease.context("already running, use livepage preview or livepage stop")?;
                #[cfg(unix)]
                if jobs.is_empty() {
                    crate::inspector::warm();
                }
                let entry = entry.clone();
                jobs.push((
                    index,
                    tokio::task::spawn_blocking(move || {
                        let name = root.display().to_string();
                        open(
                            root,
                            #[cfg(unix)]
                            lease,
                            entry,
                            port,
                            engine,
                        )
                        .with_context(|| name)
                    }),
                ));
            }
            let mut servers = tokio::task::JoinSet::new();

            for (index, job) in jobs {
                let (socket, app, watcher, session, info) = job.await??;
                list[index] = info;
                let listener = tokio::net::TcpListener::from_std(socket)?;
                let router = preview(Router::new().route("/v2/session", delete(stop)))
                    .layer(Extension(Arc::clone(&app)));
                // Prepare the first Vite journal at launch. Native pages and
                // other paths wait for the first browser or source edit.
                if index == 0 && list[index]["prepared"] == true {
                    app.warm_journal();
                }
                app.prime();
                servers.spawn(async move {
                    let _resources = (watcher, session);
                    axum::serve(listener.tap_io(preview_socket), router)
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

#[cfg(all(test, unix))]
#[tokio::test(flavor = "current_thread")]
async fn a_background_journal_holds_the_directory_until_sqlite_closes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    fs::write(root.join("index.html"), "<h1>Restart</h1>")?;
    let next = fs::File::open(&root)?;
    let lease = claim(&root)?.context("directory in use")?;
    let (socket, app, watcher, session, _) = open(root, lease, None, 0, Engine::Auto)?;
    // A pending warmup owns the journal even after the HTTP server exits.
    let journal = Arc::clone(
        &app.project
            .lock()
            .map_err(|_| anyhow!("workspace unavailable"))?
            .db,
    );
    drop(store::lock(&journal)?);
    drop((socket, watcher, app, session));
    assert!(matches!(
        next.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(journal);
    next.try_lock()?;
    Ok(())
}
