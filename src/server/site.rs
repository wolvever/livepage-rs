// Serve already-built files directly. No workspace, config execution or build step.
use super::*;
use anyhow::{Context, ensure};
use std::path::{Path as FsPath, PathBuf};

fn read(root: &FsPath, name: &str, headers: &HeaderMap) -> Option<(&'static str, Vec<u8>)> {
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
    if file.is_symlink() || !file.is_file() {
        return None;
    }
    let mime = match file.extension()?.to_str()? {
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "html" | "htm" | "js" | "mjs" | "css" | "svg" => downloads::content(file.to_str()?),
        _ => crate::assets::mime(file.to_str()?).unwrap_or("application/octet-stream"),
    };
    Some((mime, fs::read(file).ok()?))
}
async fn serve(root: Arc<PathBuf>, path: String, headers: HeaderMap) -> Response {
    match tokio::task::spawn_blocking(move || read(&root, &path, &headers)).await {
        Ok(Some((mime, bytes))) => (
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            bytes,
        )
            .into_response(),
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
            get(|State(root): State<Arc<PathBuf>>, headers| {
                serve(root, "index.html".into(), headers)
            }),
        )
        .route(
            "/{*path}",
            get(
                |State(root): State<Arc<PathBuf>>, Path(path): Path<String>, headers| {
                    serve(root, path, headers)
                },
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
