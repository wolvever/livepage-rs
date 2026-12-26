use super::*;
pub(super) fn content(name: &str) -> &'static str {
    if let Some(mime) = crate::assets::mime(name) {
        mime
    } else if name.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if name.ends_with(".css") {
        "text/css"
    } else if name.ends_with(".svg") {
        "image/svg+xml"
    } else {
        "text/javascript"
    }
}

pub(super) fn asset(app: &App, name: &str) -> Response {
    if let Some(data) = app.assets.get(name)
        && let Ok(bytes) = crate::assets::bytes(name, data)
    {
        return ([(header::CONTENT_TYPE, content(name))], bytes.into_owned()).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

pub(super) async fn site_file(
    Extension(app): Extension<Shared>,
    Path(name): Path<String>,
) -> Response {
    let frame = app.latest.borrow();
    if let Some(bytes) = frame
        .as_ref()
        .and_then(|f| f.site.as_ref())
        .and_then(|site| site.get(&name))
    {
        return (
            [
                (header::CONTENT_TYPE, content(&name)),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes.as_str().to_owned(),
        )
            .into_response();
    }
    asset(&app, &name)
}

pub(super) async fn review(
    Extension(app): Extension<Shared>,
    Path((key, rev, mode, name)): Path<(String, u64, String, String)>,
) -> Response {
    if key != app.viewer {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mime = content(&name);
    let data = tokio::task::spawn_blocking(move || -> Option<Vec<u8>> {
        let w = app.project.lock().ok()?;
        let release = Release::pinned(&w.db, &w.id, rev, &mode, Some(&name)).ok()??;
        let (path, data) = release.files().next()?;
        Some(crate::assets::bytes(path, data).ok()?.into_owned())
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
        let mut w = app
            .project
            .lock()
            .map_err(|_| anyhow!("project unavailable"))?;
        let release = if let Some(release) = Release::pinned(&w.db, &w.id, base, mode, None)? {
            Arc::new(release)
        } else {
            anyhow::ensure!(w.latest(), "unsaved draft");
            let release = w.project.output(base, mode)?;
            release.pin(&w.db, &w.id, base, mode)?;
            release
        };
        drop(w);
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
