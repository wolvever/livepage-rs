// Serve only the local Vite instance for this explicit development session.
// Keep owner headers, browser cookies and session tokens out of the child.
use super::*;

pub(super) async fn fetch(
    port: u16,
    host: String,
    uri: Uri,
    validator: Option<header::HeaderValue>,
) -> Response {
    let task = tokio::task::spawn_blocking(move || -> Result<Response> {
        static CLIENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
        let client = CLIENT.get_or_init(|| {
            ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_global(Some(Duration::from_secs(15)))
                .build()
                .into()
        });
        let path = uri
            .path_and_query()
            .ok_or_else(|| anyhow!("missing development path"))?;
        let mut request = client
            .get(format!("http://127.0.0.1:{port}{path}"))
            .header("x-livepage-workspace", host);
        if let Some(value) = validator {
            request = request.header(header::IF_NONE_MATCH, value);
        }
        let mut response = request.call()?;
        let status = response.status();
        let mut headers = HeaderMap::new();
        // Only reuse an asset while its project validator is current. Never
        // forward the user's cookies or authorization to the project.
        for name in [header::CONTENT_TYPE, header::ETAG] {
            if let Some(value) = response.headers().get(&name) {
                headers.insert(name, value.clone());
            }
        }
        // Only local optimizer output carries both a project cache path and
        // a Vite version. Pooled origins and source still revalidate.
        let immutable = status == StatusCode::OK
            && uri.path().contains("/.livepage/vite/deps/")
            && uri.path().ends_with(".js")
            && uri
                .query()
                .and_then(|q| q.strip_prefix("v="))
                .is_some_and(|v| v.len() >= 8 && v.bytes().all(|c| c.is_ascii_hexdigit()))
            && response
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|value| value.split(',').any(|s| s.trim() == "immutable"));
        let policy = if immutable {
            "private, max-age=3600, immutable"
        } else if headers.contains_key(header::ETAG) {
            "private, no-cache"
        } else {
            "no-store"
        };
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static(policy),
        );
        let body = response
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_vec()?;
        Ok((status, headers, body).into_response())
    })
    .await;
    match task {
        Ok(Ok(response)) => response,
        _ => (
            StatusCode::BAD_GATEWAY,
            "Vite unavailable. Retry after an edit.",
        )
            .into_response(),
    }
}

// Only pooled sessions can return a worker to the shared budget. Keep the
// source revision and release alive. Never evict an attached HMR viewer.
#[derive(Default)]
pub(super) struct Idle {
    monitoring: std::sync::atomic::AtomicBool,
    active: std::sync::atomic::AtomicBool,
    asleep: std::sync::atomic::AtomicBool,
}
use std::sync::atomic::Ordering::SeqCst;

impl Idle {
    pub(super) fn awake(&self) {
        self.asleep.store(false, SeqCst);
    }

    pub(super) fn monitor(app: &Shared) {
        // A prepared workspace has no Vite process to evict. Allocate
        // its monitor only when a real dev server is first attached.
        if app.idle.monitoring.swap(true, SeqCst) {
            return;
        }
        let mut frames = app.latest.subscribe();
        let weak = Arc::downgrade(app);
        tokio::spawn(async move {
            let mut quiet = None;
            loop {
                let live = frames
                    .borrow_and_update()
                    .as_ref()
                    .is_some_and(|f| f.dev_port.is_some());
                if !live {
                    if frames.changed().await.is_err() {
                        return;
                    }
                    continue;
                }
                tokio::select! {
                    changed=frames.changed()=>{if changed.is_err(){return} quiet=None;continue}
                    ()=tokio::time::sleep(Duration::from_secs(5))=>{}
                }
                let Some(app) = weak.upgrade() else { return };
                if app.idle.asleep.load(SeqCst) {
                    drop(app);
                    if frames.changed().await.is_err() {
                        return;
                    }
                    continue;
                }
                if app.idle.active.swap(false, SeqCst) || app.status().clients > 0 {
                    quiet = None;
                    continue;
                }
                if !crate::limits::pressure()
                    && quiet.get_or_insert_with(std::time::Instant::now).elapsed()
                        < Duration::from_secs(15)
                {
                    continue;
                }
                if let Ok(mut w) = app.project.try_lock()
                    && !frames.has_changed().unwrap_or(true)
                    && app.status().clients == 0
                    && w.project.dev.is_some()
                {
                    app.idle.asleep.store(true, SeqCst);
                    if app.idle.active.swap(false, SeqCst) {
                        app.idle.asleep.store(false, SeqCst);
                    } else {
                        w.project.dev = None;
                    }
                }
                quiet = None;
            }
        });
    }

    pub(super) async fn wake(app: &Shared) -> Result<()> {
        app.idle.active.store(true, SeqCst);
        if !app.idle.asleep.load(SeqCst) {
            return Ok(());
        }
        let app = Arc::clone(app);
        tokio::task::spawn_blocking(move || {
            let mut w = app
                .project
                .lock()
                .map_err(|_| anyhow!("workspace unavailable"))?;
            if app.idle.asleep.load(SeqCst) {
                w.project.start_editing()?;
                app.latest.send_replace(w.project.frame.clone());
                app.idle.asleep.store(false, SeqCst);
            }
            Ok(())
        })
        .await?
    }
}
