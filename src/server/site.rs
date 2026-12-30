// Serve already-built files directly. No workspace, config execution or build step.
use super::*;
use anyhow::{Context, ensure};
use axum::{body::Body, extract::State, http::Method};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path as FsPath, PathBuf};

// Chrome probes media with single byte ranges. Ignore other range units,
// malformed syntax and multipart requests, serving the full resource.
fn requested_range(value: &str, size: u64) -> Option<std::ops::Range<u64>> {
    let (unit, spec) = value.split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (start, end) = spec.trim().split_once('-')?;
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    if start.is_empty() {
        return Some(size.saturating_sub(number(end)?)..size);
    }
    let start = number(start)?;
    if end.is_empty() {
        return Some(start..size);
    }
    let last = number(end)?;
    (start <= last).then(|| start..size.min(last.saturating_add(1)))
}

fn file_body(path: &FsPath, offset: u64, length: u64) -> std::io::Result<Body> {
    let mut file = fs::File::open(path)?;
    if offset != 0 {
        file.seek(SeekFrom::Start(offset))?;
    }
    if length <= 128 * 1024 {
        let mut bytes = vec![0; usize::try_from(length).map_err(std::io::Error::other)?];
        file.read_exact(&mut bytes)?;
        return Ok(Body::from(bytes));
    }
    let reader = tokio::io::AsyncReadExt::take(tokio::fs::File::from_std(file), length);
    Ok(Body::from_stream(
        tokio_util::io::ReaderStream::with_capacity(reader, 64 * 1024),
    ))
}

fn read(root: &FsPath, name: &str, headers: &HeaderMap, method: Method) -> Option<Response> {
    let document = headers
        .get(header::ACCEPT)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.contains("text/html"));
    let mut file = root.to_owned();
    for part in name.trim_end_matches('/').split('/') {
        if part.is_empty() || part.starts_with('.') || part.contains(['\\', ':']) {
            return None;
        }
        file.push(part);
        if file.is_symlink() {
            return None;
        }
    }
    if file.is_dir() {
        file.push("index.html");
    }
    if !file.exists() && document && file.extension().is_none() {
        file = root.join("index.html");
    }
    let metadata = file.symlink_metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mime = match file.extension()?.to_str()? {
        "map" => "application/json",
        _ => downloads::content(file.to_str()?),
    };
    // Revalidate the output on every request. Avoid opening, reading or
    // sending the body again if the browser still holds this version.
    let tag = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|time| format!(r#"W/"{:x}-{:x}""#, time.as_nanos(), metadata.len()));
    let unchanged = headers
        .get(header::IF_NONE_MATCH)
        .zip(tag.as_deref())
        .is_some_and(|(value, tag)| value == tag);
    let size = metadata.len();
    // The metadata validator is weak, so If-Range always requires a full response.
    let range = if method == Method::GET && !headers.contains_key(header::IF_RANGE) {
        headers
            .get(header::RANGE)
            .and_then(|value| requested_range(value.to_str().ok()?, size))
    } else {
        None
    };
    let mut response = if unchanged {
        StatusCode::NOT_MODIFIED.into_response()
    } else if let Some(range) = range {
        if range.is_empty() {
            (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{size}"))],
            )
                .into_response()
        } else {
            let bytes = format!("bytes {}-{}/{size}", range.start, range.end - 1);
            let len = range.end - range.start;
            (
                StatusCode::PARTIAL_CONTENT,
                [
                    (header::CONTENT_RANGE, bytes),
                    (header::CONTENT_LENGTH, len.to_string()),
                ],
                file_body(&file, range.start, len).ok()?,
            )
                .into_response()
        }
    } else {
        let body = if method == Method::HEAD {
            Body::empty()
        } else {
            file_body(&file, 0, size).ok()?
        };
        ([(header::CONTENT_LENGTH, size.to_string())], body).into_response()
    };
    response.headers_mut().insert(
        header::ACCEPT_RANGES,
        header::HeaderValue::from_static("bytes"),
    );
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, header::HeaderValue::from_static(mime));
    if let Some(tag) = tag {
        response
            .headers_mut()
            .insert(header::ETAG, tag.parse().ok()?);
    }
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    );
    Some(response)
}
async fn serve(root: Arc<PathBuf>, path: String, headers: HeaderMap, method: Method) -> Response {
    match tokio::task::spawn_blocking(move || read(&root, &path, &headers, method)).await {
        Ok(Some(response)) => response,
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
pub fn run(dir: &FsPath, port: u16, format: crate::cli::Format) -> Result<()> {
    ensure!(
        dir.join("index.html").is_file(),
        "missing {}/index.html. Run livepage build or livepage dev",
        dir.display()
    );
    let root = Arc::new(dir.canonicalize()?);
    let socket =
        std::net::TcpListener::bind(("127.0.0.1", port)).context("cannot bind preview port")?;
    socket.set_nonblocking(true)?;
    let url = format!("http://{}/", socket.local_addr()?);
    let router = Router::new()
        .route(
            "/",
            get(
                |State(root): State<Arc<PathBuf>>, headers, method: Method| {
                    serve(root, "index.html".into(), headers, method)
                },
            ),
        )
        .route(
            "/{*path}",
            get(
                |State(root): State<Arc<PathBuf>>,
                 Path(path): Path<String>,
                 headers,
                 method: Method| { serve(root, path, headers, method) },
            ),
        )
        .with_state(root);
    if format == crate::cli::Format::Json {
        println!("{}", json!({"url":url}))
    } else {
        println!("{url}")
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(8)
        .build()?
        .block_on(async move {
            axum::serve(tokio::net::TcpListener::from_std(socket)?, router).await
        })?;
    Ok(())
}
