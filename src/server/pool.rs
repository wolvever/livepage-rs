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

// Only the first reservation is assignable. Additional admissions must
// not consume the next inspector owner's clean origin.
#[derive(Default)]
struct Reservations {
    first: Option<Reservation>,
    #[cfg(unix)]
    standby: std::collections::VecDeque<Reservation>,
    #[cfg(unix)]
    previous_close: Option<std::time::Instant>,
}

#[cfg(unix)]
impl Reservations {
    fn spare_count(&mut self, closed_at: Option<std::time::Instant>) -> usize {
        let Some(at) = closed_at else { return 0 };
        match self
            .previous_close
            .replace(at)
            .map(|last| at.saturating_duration_since(last))
        {
            Some(gap) if gap >= Duration::from_secs(1) => 0,
            _ => 1,
        }
    }
}

#[cfg(all(unix, test))]
#[test]
fn speculate_only_after_a_workspace_is_replaced() {
    let mut next = Reservations::default();
    let now = std::time::Instant::now();
    assert_eq!(next.spare_count(None), 0);
    assert_eq!(next.spare_count(Some(now)), 1);
    assert_eq!(next.spare_count(Some(now + Duration::from_millis(100))), 1);
    assert_eq!(next.spare_count(Some(now + Duration::from_secs(1))), 1);
    assert_eq!(next.spare_count(Some(now + Duration::from_secs(2))), 0);
}

struct Pool {
    next: Mutex<Reservations>,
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
        count: Option<usize>,
        id: Option<String>,
        files: Option<Vec<String>>,
        editing: Option<bool>,
    }
    let request: Create = if body.is_empty() {
        Create::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| StatusCode::BAD_REQUEST)?
    };
    if let Some(count) = request.count {
        if !(1..=1024).contains(&count)
            || request.id.is_some()
            || request.files.is_some()
            || request.editing.is_some()
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        return pool.batch(count).await;
    }
    let admission = Admission {
        _name: request.id.as_deref().map(|id| pool.claim(id)).transpose()?,
        slot: pool.acquire()?,
    };
    // Materializing source is independent of starting a development server.
    let editing = request.editing.unwrap_or(false);
    if !editing && request.id.is_none() {
        let spare = pool.next.lock().map_err(|_| unavailable)?.first.take();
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
    app.prime();
    pool.serve(Arc::clone(&app), listener);
    pool.assign(Reservation { id, secret, app }, admission.slot, directory)
}

struct Opening<'a>(Option<(&'a App, &'a Pool)>);

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        if let Some((app, pool)) = self.0 {
            pool.close(app);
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
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        if sessions.active.contains_key(&reservation.id) {
            drop(sessions);
            self.close(&reservation.app);
            return Err(StatusCode::CONFLICT);
        }
        // Do not wait for the first Vite save to open the shared journal.
        // Unassigned pools and native read-only workspaces remain lazy.
        if self.payload.initial.vite {
            store::warm(&self.db);
        }
        Ok(Json(Self::insert(
            &mut sessions,
            reservation,
            permit,
            directory,
        )))
    }

    fn insert(
        sessions: &mut Sessions,
        reservation: Reservation,
        permit: tokio::sync::OwnedSemaphorePermit,
        directory: Value,
    ) -> Value {
        let Reservation { id, secret, app } = reservation;
        let credentials = json!({"id":id,"directory":directory,"url":format!("http://{}/",app.host),"token":secret,"previewUrl":app.preview_url(),"agentToken":app.agent_token,"sourceToken":app.source_token});
        sessions.active.insert(id, (app, permit));
        credentials
    }

    // Prepare all listeners and admission permits before publishing any
    // workspace. A failed batch must not consume the mounted reservation.
    async fn batch(self: &Arc<Self>, count: usize) -> Result<Json<Value>, StatusCode> {
        let mut timing = crate::profile::Startup::start();
        let unavailable = StatusCode::SERVICE_UNAVAILABLE;
        if crate::limits::pressure() {
            return Err(unavailable);
        }
        let slots = Arc::clone(&self.slots)
            .try_acquire_many_owned(u32::try_from(count).map_err(|_| unavailable)?)
            .map_err(|_| unavailable)?;
        // Leave the HTTP thread available for the document and its assets.
        // The blocking work keeps its permits if the caller disconnects.
        let pool = Arc::clone(self);
        let prepare = move || {
            let mut pending = Vec::with_capacity(count);
            for _ in 1..count {
                pending.push(pool.unserved().map_err(|_| unavailable)?);
            }
            Ok::<_, StatusCode>((slots, pending))
        };
        let (mut slots, mut pending) = if count > 32 {
            tokio::task::spawn_blocking(prepare)
                .await
                .map_err(|_| unavailable)??
        } else {
            prepare()?
        };
        timing.mark("pool-bind");
        let mut next = self.next.lock().map_err(|_| unavailable)?;
        if next.first.is_none() {
            pending.push(self.unserved().map_err(|_| unavailable)?);
        }
        if crate::limits::pressure() {
            return Err(unavailable);
        }
        let mut sessions = self.sessions.lock().map_err(|_| unavailable)?;
        let mut results = Vec::with_capacity(count);
        let members =
            next.first
                .take()
                .into_iter()
                .chain(pending.into_iter().map(|(member, listener)| {
                    self.serve(Arc::clone(&member.app), listener);
                    member
                }));
        for member in members {
            let permit = slots.split(1).ok_or(unavailable)?;
            if results.is_empty() {
                member.app.prime();
            }
            results.push(Self::insert(&mut sessions, member, permit, Value::Null));
        }
        if self.payload.initial.vite {
            store::warm(&self.db)
        }
        timing.mark("pool-publish");
        Ok(Json(Value::Array(results)))
    }

    fn close(&self, app: &App) {
        app.closed.send_replace(true);
        #[cfg(unix)]
        if crate::inspector::closed(&app.viewer) {
            // The reservation already wakes the worker. A separate wakeup
            // would fill both queue entries before the real check arrives.
            if !crate::inspector::enabled() || crate::limits::pressure() {
                crate::inspector::release();
            } else if let Err(error) = self.reserve(Some(std::time::Instant::now())) {
                crate::inspector::release();
                eprintln!("inspector reservation: {error}");
            }
        }
    }

    // A cached Vite pool can overlap the next render with real inspections.
    // A batch of URLs alone does not predict a second browser visit.
    // Start lookahead on the first replacement and adapt to the close rate.
    #[cfg(unix)]
    fn reserve(&self, closed_at: Option<std::time::Instant>) -> Result<()> {
        if !crate::inspector::enabled() || crate::limits::pressure() {
            return Ok(());
        }
        let mut next = self.next.lock().map_err(|_| anyhow!("pool unavailable"))?;
        if next.first.is_none() {
            next.first = Some(match next.standby.pop_front() {
                Some(member) => member,
                None => self.anonymous()?,
            });
        }
        let mut count = 0;
        if self.payload.initial.vite
            && self.payload.initial.dev_port.is_none()
            && crate::limits::workspaces() > 1
        {
            count = next.spare_count(closed_at);
        }
        while next.standby.len() < count && crate::inspector::can_stage(next.standby.len() + 2) {
            let Ok(member) = self.anonymous() else { break };
            next.standby.push_back(member);
        }
        let standby = next
            .standby
            .iter()
            .take(count)
            .filter_map(|r| r.app.page())
            .collect();
        crate::inspector::prime_pool(|| next.first.as_ref()?.app.page(), standby);
        Ok(())
    }

    fn anonymous(&self) -> Result<Reservation> {
        let (member, listener) = self.unserved()?;
        self.serve(Arc::clone(&member.app), listener);
        Ok(member)
    }

    fn unserved(&self) -> Result<(Reservation, tokio::net::TcpListener)> {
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
        Ok((Reservation { id, secret, app }, listener))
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
    pool.close(&app);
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
    let mut overrides = frame
        .site
        .as_deref()
        .filter(|_| frame.vite)
        .map(fonts::preview)
        .unwrap_or_default();
    // Never issue immutable links for rewritten CSS under the original key.
    let index = template
        .cache_digest
        .filter(|_| overrides.keys().all(|k| k == "index.html"))
        .as_ref()
        .and_then(|digest| {
            let site = frame.site.as_deref()?;
            let html = overrides
                .get("index.html")
                .or_else(|| site.get("index.html"))?;
            downloads::version_modules(site, digest, html)
        });
    let digest = index.as_ref().and(template.cache_digest.as_ref());
    if let Some(html) = index {
        overrides.insert("index.html".into(), html);
    }
    let payload = Arc::new(Template {
        preview: overrides,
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
                first.app.prime();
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
                if let Err(error) = pool.reserve(None) {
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
