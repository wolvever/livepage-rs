// Pool membership, listener admission, and template handoff.
use super::*;
use axum::extract::State;
use tower_layer::Layer;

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
    sessions: Mutex<Sessions>,
    slots: Arc<tokio::sync::Semaphore>,
}

#[derive(Default)]
struct Sessions {
    opening: BTreeSet<String>,
    active: BTreeMap<String, (Shared, tokio::sync::OwnedSemaphorePermit)>,
}

// A pending name is not a live listener. Do not let two requests restore
// or materialize the same workspace. Cancellation also gives back its name.
struct Claim {
    pool: Arc<Pool>,
    id: String,
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Ok(mut sessions) = self.pool.sessions.lock() {
            sessions.opening.remove(&self.id);
        }
    }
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
    let admission = Admission {
        _name: request.id.as_deref().map(|id| pool.claim(id)).transpose()?,
        slot: pool.acquire()?,
    };
    // Materializing source is independent of starting a development server.
    let editing = request.editing.unwrap_or(false);
    if !editing && request.id.is_none() {
        let spare = pool.next.lock().map_err(|_| unavailable)?.take();
        if let Some(next) = spare {
            // This origin already has a listener. A cancelled checkout or
            // invalid path must close it without handing its state to a retry.
            let mut guard = Opening(Some((&next.app, &pool)));
            let (admission, directory) = admission.expose(&next.app, request.files).await?;
            guard.0 = None;
            drop(guard);
            return pool.assign(next, admission.slot, directory);
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| unavailable)?;
    let host = pool_host(listener.local_addr().map_err(|_| unavailable)?.port());
    let secret = token().map_err(|_| unavailable)?;
    let resume = request.id.is_some();
    let id = match request.id {
        Some(name) => name,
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
    let (admission, workspace) = if resume || editing {
        admission.blocking(open).await?
    } else {
        (admission, open())
    };
    let workspace = workspace.map_err(|e| {
        eprintln!("workspace: {e}");
        unavailable
    })?;
    let app = App::new(
        workspace,
        host,
        &secret,
        Some(Arc::clone(&pool.payload)),
        None,
    )
    .map_err(|_| unavailable)?;
    let (admission, directory) = admission.expose(&app, request.files).await?;
    pool.serve(Arc::clone(&app), listener);
    pool.assign(Reservation { id, secret, app }, admission.slot, directory)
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
                .is_ok_and(|sessions| sessions.active.is_empty())
            {
                #[cfg(unix)]
                crate::inspector::rearm();
            }
        }
    }
}

// A cancelled HTTP request cannot stop blocking checkout work. Its slot
// and name stay with that work until it has actually finished.
struct Admission {
    _name: Option<Claim>,
    slot: tokio::sync::OwnedSemaphorePermit,
}

impl Admission {
    async fn blocking<T: Send + 'static>(
        self,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> Result<(Self, T), StatusCode> {
        tokio::task::spawn_blocking(move || (self, task()))
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
    }

    async fn expose(
        self,
        app: &Shared,
        files: Option<Vec<String>>,
    ) -> Result<(Self, Value), StatusCode> {
        let Some(paths) = files else {
            return Ok((self, Value::Null));
        };
        let handle = Arc::clone(app);
        let (admission, result) = self.blocking(move || handle.files(&paths)).await?;
        let mut value = result.map_err(|_| StatusCode::BAD_REQUEST)?;
        Ok((admission, value["directory"].take()))
    }
}

impl Pool {
    fn claim(self: &Arc<Self>, id: &str) -> Result<Claim, StatusCode> {
        if id.is_empty()
            || id.len() > 96
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if sessions.active.contains_key(id) || !sessions.opening.insert(id.to_owned()) {
            return Err(StatusCode::CONFLICT);
        }
        Ok(Claim {
            pool: Arc::clone(self),
            id: id.to_owned(),
        })
    }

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
        if sessions.active.contains_key(&id) {
            app.closed.send_replace(true);
            return Err(StatusCode::CONFLICT);
        }
        // Do not wait for the first Vite save to open the shared journal.
        // Unassigned pools and native read-only workspaces remain lazy.
        if self.payload.initial.vite {
            store::warm(&self.db);
        }
        sessions.active.insert(id, (app, permit));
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
        if app
            .latest
            .borrow()
            .as_ref()
            .is_some_and(|f| f.dev_port.is_some())
        {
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
        let Some(session) = sessions.active.remove(&id) else {
            return StatusCode::NOT_FOUND;
        };
        session
    };
    app.closed.send_replace(true);
    #[cfg(unix)]
    if pool.sessions.lock().is_ok_and(|s| s.active.is_empty())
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

#[cfg(test)]
#[tokio::test(flavor = "current_thread")]
async fn cancellation_keeps_capacity_until_blocking_work_finishes() -> Result<()> {
    use std::time::Duration;
    let slots = Arc::new(tokio::sync::Semaphore::new(1));
    let admission = Admission {
        _name: None,
        slot: Arc::clone(&slots).try_acquire_owned()?,
    };
    let (start, started) = tokio::sync::oneshot::channel();
    let (finish, wait) = std::sync::mpsc::channel();
    let request = tokio::spawn(admission.blocking(move || {
        start.send(()).expect("waiting for checkout");
        wait.recv_timeout(Duration::from_secs(5))
            .expect("checkout released");
    }));
    started.await?;
    request.abort();
    assert!(request.await.is_err_and(|e| e.is_cancelled()));
    assert_eq!(slots.available_permits(), 0);
    finish.send(())?;
    let _permit = tokio::time::timeout(Duration::from_secs(5), slots.acquire()).await??;
    Ok(())
}
