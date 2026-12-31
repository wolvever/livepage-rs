// The control plane is loopback-only. A public origin can only serve the
// preview to a browser that redeemed a one-time invitation for this workspace.
use super::*;
use axum::{extract::Request, middleware::Next};
use tokio::time::Instant;

const INVITE: Duration = Duration::from_secs(60);
const SESSION: Duration = Duration::from_secs(1800);
const DENIED: StatusCode = StatusCode::FORBIDDEN;
const BUSY: StatusCode = StatusCode::SERVICE_UNAVAILABLE;

#[derive(Default)]
pub(super) struct Access {
    origin: Option<String>,
    grants: Mutex<BTreeMap<String, Grant>>,
}
struct Grant {
    secret: String,
    expires: Instant,
    active: bool,
    cancel: watch::Sender<()>,
}
#[derive(Clone)]
pub(super) struct SessionKey {
    pub id: String,
    expires: Instant,
    cancel: watch::Receiver<()>,
}
pub(super) async fn revoked(session: Option<Extension<SessionKey>>) {
    if let Some(Extension(mut s)) = session {
        tokio::select! {
            _=s.cancel.changed()=>{},
            ()=tokio::time::sleep_until(s.expires)=>{}
        }
    } else {
        std::future::pending::<()>().await
    }
}

impl Access {
    pub fn new(host: &str) -> Result<Self> {
        let origin = std::env::var("LIVEPAGE_PUBLIC_ORIGIN")
            .ok()
            .map(|s| s.replace("{port}", host.rsplit(':').next().unwrap_or_default()));
        if let Some(url) = &origin {
            let uri = url.parse::<Uri>()?;
            let authority = uri
                .authority()
                .ok_or_else(|| anyhow!("missing preview host"))?;
            anyhow::ensure!(
                !authority.as_str().contains('@')
                    && (uri.scheme_str() == Some("https")
                        || (uri.scheme_str() == Some("http") && authority.host() == "localhost"))
                    && *url == format!("{}://{authority}", uri.scheme_str().unwrap_or_default()),
                "expected an HTTPS preview origin without a path"
            );
        }
        Ok(Self {
            origin,
            ..Self::default()
        })
    }

    fn lookup(&self, cookies: &str, wanted: Option<&str>) -> Option<SessionKey> {
        let grants = self.grants.lock().ok()?;
        cookies.split(';').take(64).find_map(|cookie| {
            let (id, secret) = cookie.trim().strip_prefix("lp-")?.split_once('=')?;
            if wanted.is_some_and(|target| target != id) {
                return None;
            }
            let grant = grants.get(id)?;
            (grant.active && grant.secret == secret && grant.expires > Instant::now()).then(|| {
                SessionKey {
                    id: id.to_owned(),
                    expires: grant.expires,
                    cancel: grant.cancel.subscribe(),
                }
            })
        })
    }
}

fn origin(app: &App) -> String {
    app.access
        .origin
        .clone()
        .unwrap_or_else(|| format!("http://{}", app.host))
}

pub(super) fn pair(app: &App) -> Result<Json<Value>, StatusCode> {
    let id = format!("p{}", token().map_err(|_| BUSY)?);
    let secret = token().map_err(|_| BUSY)?;
    let url = format!("{}/connect#{id}.{secret}", origin(app));
    let mut grants = app.access.grants.lock().map_err(|_| BUSY)?;
    grants.retain(|_, v| v.expires > Instant::now());
    if grants.len() >= 16 {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    grants.insert(
        id.to_owned(),
        Grant {
            secret,
            expires: Instant::now() + INVITE,
            active: false,
            cancel: watch::channel(()).0,
        },
    );
    Ok(Json(
        json!({"url":url,"viewer":id,"expiresIn":INVITE.as_secs(),"sessionSeconds":SESSION.as_secs()}),
    ))
}

pub(super) async fn unpair(
    Extension(app): Extension<Shared>,
    Path(id): Path<String>,
) -> Result<Json<Value>, StatusCode> {
    // Removing the sender also interrupts both WebSocket tasks.
    let grant = app.access.grants.lock().map_err(|_| BUSY)?.remove(&id);
    Ok(Json(json!({"revoked":grant.is_some()})))
}

pub(super) async fn disconnect(
    Extension(app): Extension<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    let id = std::str::from_utf8(&body).map_err(|_| DENIED)?;
    if headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some(&origin(&app)) {
        return Err(DENIED);
    }
    let cookies = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .ok_or(DENIED)?;
    let session = app.access.lookup(cookies, Some(id)).ok_or(DENIED)?;
    app.access
        .grants
        .lock()
        .map_err(|_| BUSY)?
        .remove(&session.id);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn connect(
    Extension(app): Extension<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, StatusCode> {
    if body.len() > 128
        || headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) != Some(&origin(&app))
    {
        return Err(DENIED);
    }
    let (id, secret) = std::str::from_utf8(&body)
        .ok()
        .and_then(|s| s.split_once('.'))
        .ok_or(DENIED)?;
    let mut grants = app.access.grants.lock().map_err(|_| BUSY)?;
    let entry = grants.get_mut(id).ok_or(DENIED)?;
    if entry.active || entry.expires <= Instant::now() || entry.secret != secret {
        return Err(DENIED);
    }
    entry.secret = token().map_err(|_| BUSY)?;
    entry.active = true;
    entry.expires = Instant::now() + SESSION;
    let secure = if origin(&app).starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "lp-{id}={}; HttpOnly; Path=/; SameSite=Strict; Max-Age={}{secure}",
        entry.secret,
        SESSION.as_secs()
    );
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({"viewer":id}))).into_response())
}

pub(super) async fn guard(
    Extension(app): Extension<Shared>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let local = host == app.host;
    let public = app
        .access
        .origin
        .as_deref()
        .and_then(|s| s.split_once("://"))
        .is_some_and(|(_, h)| host == h);
    if !local && !public {
        return DENIED.into_response();
    }
    if let Some(value) = req.headers().get(header::ORIGIN) {
        let expected = if local {
            format!("http://{host}")
        } else {
            origin(&app)
        };
        if value != expected.as_str() {
            return DENIED.into_response();
        }
    }
    let control = path.starts_with("/v2/") && path != "/v2/connect";
    if control && (!local || req.headers().contains_key(header::ORIGIN)) {
        return DENIED.into_response();
    }
    if control && !authorized(req.headers(), &app.bearer) {
        let supplied = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|s| s.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "));
        let source = supplied == Some(app.source_token.as_str());
        if !source && supplied != Some(app.agent_token.as_str()) {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        if !(matches!(path, "/v2/preview" | "/v2/lint" | "/v2/build")
            || source && path == "/v2/source")
        {
            return DENIED.into_response();
        }
    }
    // Limit outstanding payloads before decoding the body or scheduling a build.
    static REQUESTS: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let _request = if control
        && path != "/v2/preview"
        && !matches!(
            *req.method(),
            axum::http::Method::GET | axum::http::Method::DELETE
        ) {
        let slots = REQUESTS
            .get_or_init(|| tokio::sync::Semaphore::new((crate::limits::workers() * 4).max(16)));
        let Ok(slot) = slots.try_acquire() else {
            return BUSY.into_response();
        };
        // A small ZIP request can still read a completed release. The build
        // handler admits only existing output while pressure persists.
        if crate::limits::pressure()
            && !(path == "/v2/build"
                && req
                    .headers()
                    .get(header::ACCEPT)
                    .is_some_and(|v| v == "application/zip")
                && req
                    .headers()
                    .get(header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok()?.parse::<usize>().ok())
                    .is_some_and(|n| n <= 4096))
        {
            return BUSY.into_response();
        }
        Some(slot)
    } else {
        None
    };
    let requested = path
        .strip_prefix("/actions/")
        .or_else(|| path.strip_prefix("/mapped/"))
        .or_else(|| path.strip_prefix("/download/"))
        .and_then(|s| s.split('/').next())
        .filter(|s| s.starts_with('p'));
    let query = req.uri().query().unwrap_or_default();
    let viewer = requested.or_else(|| query.split('&').find_map(|s| s.strip_prefix("paired=")));
    if (!local || viewer.is_some()) && !matches!(path, "/connect" | "/v2/connect") {
        if !matches!(
            *req.method(),
            axum::http::Method::GET | axum::http::Method::HEAD
        ) || path.starts_with("/review/")
            || (path.starts_with("/download/") && !query.is_empty())
        {
            return DENIED.into_response();
        }
        let cookies = req
            .headers()
            .get(header::COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let Some(session) = app.access.lookup(cookies, viewer) else {
            return DENIED.into_response();
        };
        req.extensions_mut().insert(session);
    }
    let mut response = next.run(req).await;
    if control || !local || response.headers().contains_key(header::SET_COOKIE) {
        let headers = response.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        headers.insert(
            header::REFERRER_POLICY,
            header::HeaderValue::from_static("no-referrer"),
        );
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            header::HeaderValue::from_static("nosniff"),
        );
    }
    response
}
