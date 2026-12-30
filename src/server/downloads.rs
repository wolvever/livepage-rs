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

// The compiled HTML preloads the same modules that the entry imports.
// Version both references together so the browser instantiates each module
// once. Only an unchanged file in this verified template may be immutable.
pub(super) fn version_modules(
    site: &crate::project::Site,
    digest: &[u8; 32],
    html: &str,
) -> Option<Arc<String>> {
    const MODULE: &str = r#"<script type="module" crossorigin src="/site/"#;
    const PRELOAD: &str = r#"<link rel="modulepreload" crossorigin href="/site/"#;
    const STYLE: &str = r#"<link rel="stylesheet" crossorigin href="/site/"#;
    if html.len() > 64 * 1024 || !html.contains(MODULE) {
        return None;
    }
    let lower = html.to_ascii_lowercase();
    // Keep ordinary comments and inline setup scripts intact. Raw text
    // that could be mistaken for a link or module must use normal URLs.
    if [
        "integrity=",
        "content-security-policy",
        "importmap",
        "<base",
        "document.write",
    ]
    .iter()
    .any(|tag| lower.contains(tag))
        || html.matches(MODULE).count() != 1
        || lower.split("<!--").skip(1).any(|part| {
            part.split_once("-->")
                .is_none_or(|(body, _)| body.contains('<'))
        })
        || lower.matches("<script").count() != 1 + html.matches("<script>").count()
        || html.split("<script>").skip(1).any(|part| {
            part.split_once("</script>")
                .is_none_or(|(body, _)| body.contains('<'))
        })
    {
        return None;
    }
    let mut imports = BTreeMap::new();
    let mut result = String::with_capacity(html.len());
    let mut first = None;
    for part in html.split_inclusive('>') {
        let Some((before, _)) = part.rsplit_once('<') else {
            result.push_str(part);
            continue;
        };
        let tag = &part[before.len()..];
        let (prefix, suffix) = if tag.starts_with(MODULE) {
            first.get_or_insert(result.len() + before.len());
            (MODULE, ".js")
        } else if tag.starts_with(PRELOAD) {
            first.get_or_insert(result.len() + before.len());
            (PRELOAD, ".js")
        } else if tag.starts_with(STYLE) {
            (STYLE, ".css")
        } else {
            result.push_str(part);
            continue;
        };
        let name = tag.strip_prefix(prefix)?.strip_suffix(r#"">"#)?;
        if !name.starts_with("assets/")
            || !name.ends_with(suffix)
            || !livepage_rs::valid_path(name)
            || !site.contains_key(name)
            || imports.len() >= 128
        {
            return None;
        }
        let query = version(digest, name);
        if prefix == PRELOAD || prefix == MODULE {
            let url = format!("/site/{name}");
            imports.insert(url.clone(), format!("{url}{query}"));
        }
        result.push_str(before);
        result.push_str(prefix);
        result.push_str(name);
        result.push_str(&query);
        result.push_str(r#"">"#);
    }
    let first = first?;
    let map = json!({"imports":imports});
    result.insert_str(
        first,
        &format!(r#"<script type="importmap">{map}</script>"#),
    );
    Some(Arc::new(result))
}

// A changed bootstrap remounts React but keeps the original Vite graph.
// Use the same immutable URLs as the first visit, including import maps.
// Any other HTML or asset change must use the ordinary revision instead.
fn entry_document(
    site: &crate::project::Site,
    initial: &crate::project::Site,
    versioned: &str,
) -> Option<Arc<String>> {
    use crate::prepared::rewrite::ENTRY_TAG;
    let script = site.get("__lp_entry.js")?;
    let (before, after) = site.get("index.html")?.split_once(ENTRY_TAG)?;
    let original = initial.get("index.html")?;
    if original.strip_prefix(before)? != after
        || initial.contains_key("__lp_entry.js")
        || site.len() != initial.len() + 1
        || !initial.iter().all(|(path, data)| {
            path == "index.html" || site.get(path).is_some_and(|asset| Arc::ptr_eq(asset, data))
        })
    {
        return None;
    }
    // Match the unversioned entry's position before the first script.
    let at = versioned.find("<script")?;
    let mut html = versioned.to_owned();
    if script.len() <= 32 * 1024 && inline_script(script) {
        html.insert_str(at, &format!("<script>{script}</script>"));
    } else {
        html.insert_str(at, ENTRY_TAG);
    }
    Some(Arc::new(html))
}

pub(super) fn version(digest: &[u8; 32], name: &str) -> String {
    format!(
        "?lp={}",
        blake3::keyed_hash(digest, name.as_bytes()).to_hex()
    )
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
        let original = app.template.as_ref().filter(|template| {
            template
                .initial
                .site
                .as_ref()
                .and_then(|site| pages::lookup(site, &name))
                .is_some_and(|initial| Arc::ptr_eq(initial, data))
        });
        let replacement = original
            .filter(|t| frame.as_ref().is_some_and(|f| Arc::ptr_eq(f, &t.initial)))
            .and_then(|t| t.preview.get(&name));
        let entry = (name == "index.html" && replacement.is_none())
            .then(|| {
                let frame = frame.as_ref()?;
                let template = app.template.as_ref()?;
                entry_document(
                    frame.site.as_deref()?,
                    template.initial.site.as_deref()?,
                    template.preview.get(&name)?,
                )
            })
            .flatten();
        let data = replacement.or(entry.as_ref()).unwrap_or(data);
        let version = uri.query().and_then(|q| q.strip_prefix("lp=")).filter(|_| {
            name.starts_with("assets/") && (name.ends_with(".js") || name.ends_with(".css"))
        });
        let digest = original
            .filter(|_| replacement.is_none())
            .and_then(|template| template.digest);
        let hash = if (data.len() >= 64 * 1024 && name != "index.html" || version.is_some())
            && let Some(digest) = digest
        {
            blake3::keyed_hash(&digest, name.as_bytes())
        } else {
            blake3::hash(data.as_bytes())
        };
        let hex = hash.to_hex();
        let policy = if digest.is_some() && version == Some(hex.as_str()) {
            "private, max-age=31536000, immutable"
        } else {
            "private, no-cache"
        };
        let tag = format!("\"{hex}\"");
        let cache = [
            (header::ETAG, tag.as_str()),
            (header::CACHE_CONTROL, policy),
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
        // For a large first download, pack the same immutable files while
        // SQLite commits them. Never send a response before the FULL sync.
        static PACKER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let pin = || app.pin_release(&db, &id, base, mode, &release);
        if crate::limits::workers() > 1
            && !crate::limits::pressure()
            && release.files().map(|(_, data)| data.len()).sum::<usize>() >= 1 << 20
            && let Ok(_permit) = PACKER.try_acquire()
        {
            return std::thread::scope(|scope| {
                let archive = scope.spawn(|| release.archive());
                pin()?;
                archive.join().map_err(|_| anyhow!("archive unavailable"))?
            });
        }
        pin()?;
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

#[test]
fn version_links_only_in_unambiguous_vite_html() -> Result<()> {
    const MODULE: &str =
        r#"<script type="module" crossorigin src="/site/assets/index.js"></script>"#;
    const PRELOAD: &str = r#"<link rel="modulepreload" crossorigin href="/site/assets/lib.js">"#;
    let mut site = crate::project::Site::new();
    for name in ["assets/index.js", "assets/lib.js"] {
        site.insert(name.into(), Arc::default());
    }
    let render = |html: String| version_modules(&site, &[1; 32], &html);
    let entry = render(MODULE.into()).ok_or_else(|| anyhow!("missing entry"))?;
    assert_eq!(
        entry.matches(&version(&[1; 32], "assets/index.js")).count(),
        2
    );
    let html =
        render(format!("{MODULE}{PRELOAD}")).ok_or_else(|| anyhow!("missing versioned module"))?;
    assert!(html.starts_with(r#"<script type="importmap">"#));
    let key = version(&[1; 32], "assets/lib.js");
    assert_eq!(html.matches(&key).count(), 2);
    assert!(!html.contains(&version(&[2; 32], "assets/lib.js")));
    assert!(
        render(format!(
            "<!-- setup --><script>window.ready=true</script>{MODULE}"
        ))
        .is_some()
    );
    for extra in [
        "<script>document.write('wrong')</script>",
        "<!-- <script> -->",
        "<script>const html='<link>'</script>",
        "<script src='user.js'></script>",
        MODULE,
        r#"<meta http-equiv="Content-Security-Policy">"#,
        r#"<link integrity="sha256-a">"#,
        r#"<script type="importmap">{}</script>"#,
        r#"<base href="/">"#,
        r#"<link rel="modulepreload" crossorigin href="/site/assets/missing.js">"#,
        r#"<link rel="stylesheet" crossorigin href="/site/assets/main.css" media="print">"#,
    ] {
        assert!(render(format!("{extra}{MODULE}{PRELOAD}")).is_none());
    }
    Ok(())
}
