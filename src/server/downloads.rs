use super::*;

// Bytes retains an Arc while the socket writes, with no copy of the JS or HTML.
struct Text(Arc<String>);
impl AsRef<[u8]> for Text {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}
pub(super) fn text_bytes(data: &Arc<String>) -> Bytes {
    Bytes::from_owner(Text(Arc::clone(data)))
}

fn release_bytes(release: &Release, name: &str) -> Option<Bytes> {
    site_bytes(name, release.asset(name)?)
}

pub(super) fn site_bytes(name: &str, data: &Arc<String>) -> Option<Bytes> {
    Some(match crate::assets::bytes(name, data).ok()? {
        std::borrow::Cow::Borrowed(_) => text_bytes(data),
        std::borrow::Cow::Owned(bytes) => Bytes::from(bytes),
    })
}

pub(super) fn content(name: &str) -> &'static str {
    crate::assets::mime(name)
        .or_else(|| crate::assets::text_mime(name))
        .unwrap_or("application/octet-stream")
}

pub(super) async fn asset(app: &App, name: &str) -> Response {
    if app.objects.contains(name) {
        let objects = Arc::clone(&app.objects);
        let key = name.to_owned();
        return match tokio::task::spawn_blocking(move || objects.get(&key)).await {
            Ok(Ok(bytes)) => ([(header::CONTENT_TYPE, content(name))], bytes).into_response(),
            _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
    }
    if let Some(data) = app.assets.get(name)
        && let Ok(bytes) = crate::assets::bytes(name, data)
    {
        return ([(header::CONTENT_TYPE, content(name))], bytes.into_owned()).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

pub(super) async fn site_index(app: Extension<Shared>, uri: Uri, headers: HeaderMap) -> Response {
    site_file(app, Path("index.html".into()), uri, headers).await
}

pub(super) async fn site_file(
    Extension(app): Extension<Shared>,
    Path(name): Path<String>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    if let Err(error) = vite::Idle::wake(&app).await {
        return (StatusCode::SERVICE_UNAVAILABLE, error.to_string()).into_response();
    }
    let port = app.latest.borrow().as_ref().and_then(|f| f.dev_port);
    if let Some(port) = port {
        if headers.get(header::HOST).and_then(|v| v.to_str().ok()) != Some(&app.host) {
            return StatusCode::FORBIDDEN.into_response();
        }
        return vite::fetch(
            port,
            app.host.clone(),
            uri,
            headers.get(header::IF_NONE_MATCH).cloned(),
        )
        .await;
    }
    let frame = app.latest.borrow().clone();
    let name = if !name.contains('.')
        && !name.starts_with("api/")
        && headers.get("sec-fetch-dest").is_some_and(|v| v == "iframe")
        && headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "same-origin")
        && frame.as_ref().is_some_and(|f| {
            f.vite
                && f.site
                    .as_ref()
                    .is_some_and(|s| pages::lookup(s, &name).is_none())
        }) {
        "index.html".into()
    } else {
        name
    };
    if let Some(data) = frame
        .as_ref()
        .and_then(|f| f.site.as_ref())
        .and_then(|site| pages::lookup(site, &name))
    {
        // The verified cache digest already covers every byte of every file.
        // Avoid hashing large bundles on the HTTP thread for each new origin.
        // A replaced asset must get a new validator even on the same port.
        let hash = if data.len() >= 64 * 1024
            && let Some(template) = &app.template
            && let Some(digest) = template.digest
            && let Some(initial) = &template.initial.site
            && pages::lookup(initial, &name).is_some_and(|original| Arc::ptr_eq(original, data))
        {
            blake3::keyed_hash(&digest, name.as_bytes())
        } else {
            blake3::hash(data.as_bytes())
        };
        let tag = format!("\"{}\"", hash.to_hex());
        let cache = [
            (header::ETAG, tag.as_str()),
            (header::CACHE_CONTROL, "private, no-cache"),
        ];
        if headers
            .get(header::IF_NONE_MATCH)
            .is_some_and(|v| v == tag.as_str())
        {
            return (StatusCode::NOT_MODIFIED, cache).into_response();
        }
        let mime = if name.ends_with('/') {
            "text/html; charset=utf-8"
        } else {
            content(&name)
        };
        if let Some(bytes) = site_bytes(&name, data) {
            return (cache, [(header::CONTENT_TYPE, mime)], bytes).into_response();
        }
    }
    asset(&app, &name).await
}

pub(super) async fn review(
    Extension(app): Extension<Shared>,
    Path((key, rev, mode, name)): Path<(String, u64, String, String)>,
) -> Response {
    if key != app.viewer {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mime = content(&name);
    let data = tokio::task::spawn_blocking(move || -> Option<Bytes> {
        if let Some(release) = app.cached_pin(rev, &mode) {
            return release_bytes(&release, &name);
        }
        let (db, id) = {
            let w = app.project.lock().ok()?;
            (Arc::clone(&w.db), w.id.to_owned())
        };
        release_bytes(
            &Release::pinned(&db, &id, rev, &mode, Some(&name)).ok()??,
            &name,
        )
    })
    .await;
    match data {
        Ok(Some(bytes)) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::REFERRER_POLICY, "no-referrer"),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

pub(super) async fn download(
    Extension(app): Extension<Shared>,
    Path((key, base)): Path<(String, u64)>,
    uri: Uri,
    session: Option<Extension<access::SessionKey>>,
) -> Response {
    if session.as_ref().map_or(key != app.viewer, |s| s.id != key) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let result = tokio::task::spawn_blocking(move || {
        let mode = uri
            .query()
            .and_then(|q| q.strip_prefix("mode="))
            .unwrap_or("client");
        if let Some(release) = app.cached_pin(base, mode) {
            return release.archive();
        }
        let (db, id) = {
            let w = app
                .project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?;
            (Arc::clone(&w.db), w.id.to_owned())
        };
        if let Some(release) = Release::pinned(&db, &id, base, mode, None)? {
            return release.archive();
        }
        let mut project = {
            let w = app
                .project
                .lock()
                .map_err(|_| anyhow!("project unavailable"))?;
            anyhow::ensure!(w.latest(), "unsaved draft");
            w.project.clone()
        };
        let release = project.output(base, mode)?;
        app.pin_release(&db, &id, base, mode, &release)?;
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
