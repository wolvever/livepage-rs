// Serve only the local Vite instance for this explicit development session.
// Keep owner headers, browser cookies and session tokens out of the child.
use super::*;

pub(super) async fn fetch(port: u16, uri: Uri) -> Response {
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
        let mut response = client
            .get(format!("http://127.0.0.1:{port}{path}"))
            .call()?;
        let status = response.status();
        let mime = response
            .headers()
            .get(header::CONTENT_TYPE)
            .cloned()
            .unwrap_or_else(|| axum::http::HeaderValue::from_static("application/octet-stream"));
        let body = response
            .body_mut()
            .with_config()
            .limit(32 << 20)
            .read_to_vec()?;
        Ok((
            status,
            [
                (header::CONTENT_TYPE, mime),
                (
                    header::CACHE_CONTROL,
                    axum::http::HeaderValue::from_static("no-store"),
                ),
            ],
            body,
        )
            .into_response())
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
