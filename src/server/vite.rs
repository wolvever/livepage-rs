// Serve only the local Vite instance for this explicit development session.
// Keep owner headers, browser cookies and session tokens out of the child.
use super::*;

pub(super) async fn fetch(port: u16, uri: Uri, validator: Option<header::HeaderValue>) -> Response {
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
        let mut request = client.get(format!("http://127.0.0.1:{port}{path}"));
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
        let policy = if headers.contains_key(header::ETAG) {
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
