pub(crate) mod globs;
mod link;
pub mod objects;
mod pack;
use crate::assets::document;
use crate::cache::{Cache, Stats, Usage, uses_tailwind};
use crate::inputs::Scope;
use crate::prepared::document::Patch as DocumentPatch;
use crate::release::{BuildIntent, Release};
use crate::styles::{Index, Prepared};
use crate::tools::{ROOT, Tools};
use crate::volume as fs;
use crate::volume::Checkout;
use anyhow::{Result, ensure};
use livepage_rs::{Change, Edit, Graph, MAX_BYTES, MAX_FILES, Snapshot, valid_name};
pub(crate) use pack::CachedPage;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    env,
    fmt::Write,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

pub fn sha256(text: &str) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(text.as_bytes()) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

pub const RUNTIME: &str = include_str!("../web/runtime.js");
pub const CLIENT: &str = include_str!("../web/client.js");
pub const HTML: &str = r#"<!DOCTYPE html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="data:,"><style id="style"></style></head><body><div id="root"></div><script src="./vendor.js"></script><script src="./app.js"></script></body></html>"#;

type Styles = Arc<Mutex<std::collections::VecDeque<(u64, Arc<String>)>>>;
pub type Site = BTreeMap<String, Arc<String>>;

struct ViteOutput {
    preset: ViteConfig,
    base: String,
    release: Arc<Release>,
    reservation: Option<tokio::sync::SemaphorePermit<'static>>,
}

// Unclaimed builds share a process-wide allowance. A real export uses
// the normal frame lifetime and gives its reservation back to the pool.
static SPARES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(48 << 20);

pub struct Frame {
    pub entry: String,
    pub env: Arc<serde_json::Value>,
    pub site: Option<Arc<Site>>,
    pub vite: bool,
    pub root_route: bool,
    pub tasks: Site,
    pub dev_port: Option<u16>,
    pub revision: u64,
    pub incomplete: bool,
    pub view: Snapshot,
    pub vendor: Arc<String>,
    pub css: Arc<String>,
    style_key: u64,
    pub prepared: Option<Arc<Prepared>>,
    release: Mutex<Option<(String, Arc<Release>)>>,
    vite_output: Mutex<Vec<ViteOutput>>,
    pages: OnceLock<Vec<String>>,
    bindings: crate::prepared::binding::Hits,
}

impl Frame {
    // A frame is immutable. Index its document links once, including
    // across all the workspaces still displaying the prepared frame.
    pub(crate) fn pages(&self) -> &[String] {
        self.pages.get_or_init(|| {
            let mut paths: Vec<_> = self
                .tasks
                .keys()
                .chain(
                    self.site
                        .iter()
                        .flat_map(|s| s.keys())
                        .filter(|p| document(p)),
                )
                .take(100)
                .map(|p| format!("/{p}"))
                .collect();
            paths.sort_unstable();
            paths.dedup();
            paths
        })
    }

    pub(crate) fn built(&self, base: &str, preset: ViteConfig) -> Option<Arc<Release>> {
        let items = self.vite_output.try_lock().ok()?;
        let item = items
            .iter()
            .find(|item| item.preset == preset && item.base == base)?;
        Some(Arc::clone(&item.release))
    }

    pub(crate) fn build_ready(&self) -> bool {
        self.vite_output.try_lock().is_ok_and(|items| {
            items
                .iter()
                .any(|item| item.preset == ViteConfig::Project && item.base == "./")
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViteConfig {
    Project,
    Prepared,
    Web,
}

enum Backend {
    Prepared(Arc<Site>),
    Document,
    Vite,
}

fn validate_output(site: &Site) -> Result<()> {
    ensure!(
        site.contains_key("index.html"),
        "Vite emitted no index.html"
    );
    for name in site.keys() {
        ensure!(
            livepage_rs::valid_path(name)
                && (crate::assets::text_mime(name).is_some()
                    || crate::assets::mime(name).is_some()),
            "unsupported Vite output {name}"
        );
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CacheContents {
    Preview,
    WithBuild,
}

pub enum Output {
    Static,
    Browser,
}

#[derive(Clone)]
pub struct Project {
    pub waiting: bool,
    initial_disk: bool,
    cached_vite: bool,
    pub(crate) cache_digest: Option<[u8; 32]>,
    production: Option<Arc<pack::Production>>,
    pub(crate) host: Option<String>,
    layers: Option<Arc<crate::vite_pool::Layers>>,
    spare: Arc<Mutex<Option<Arc<crate::tools::DevServer>>>>,
    pub(crate) pending: Option<crate::prepared::component::Pending>,
    document_patch: Option<Arc<DocumentPatch>>,
    imports_only: bool,
    pub root: PathBuf,
    pub assets: Arc<Site>,
    public_index: Arc<once_cell::sync::OnceCell<Release>>,
    pub objects: Arc<objects::Objects>,
    inputs: Arc<Site>,
    transforms: crate::inputs::Transforms,
    pub tools: Tools,
    pub dev: Option<Arc<crate::tools::DevServer>>,
    pub graph: Graph,
    pub frame: Option<Arc<Frame>>,
    last_release: Option<Arc<Release>>,
    styles: Styles,
}

pub fn environment() -> BTreeMap<String, String> {
    env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(k, _)| k.starts_with("VITE_"))
        .collect()
}

// Keep Vite's public strings and typed client flags separate from cache keys.
pub enum ClientMode<'a> {
    Preview,
    Build(&'a str),
    Prerender,
}

fn client_environment(inputs: &Site, mode: ClientMode<'_>) -> serde_json::Value {
    let preview = matches!(mode, ClientMode::Preview);
    let mut values = json!(crate::inputs::dotenv::values(inputs, &mode));
    values["MODE"] = json!(if preview { "development" } else { "production" });
    values["BASE_URL"] = json!(match mode {
        ClientMode::Preview => "/",
        ClientMode::Build(url) => url,
        ClientMode::Prerender => "./",
    });
    values["DEV"] = json!(preview);
    values["PROD"] = json!(!preview);
    values["SSR"] = json!(matches!(mode, ClientMode::Prerender));
    values
}

pub fn source_root(root: &Path, entry: &str) -> PathBuf {
    if entry.starts_with("src/") {
        root.join("src")
    } else {
        root.to_owned()
    }
}

fn load_import(root: &Path, graph: &mut Graph, name: &str) -> Result<bool> {
    let media = crate::assets::mime(name);
    if (!valid_name(name) && !(media.is_some() && livepage_rs::valid_path(name)))
        || name.ends_with(".d.ts")
        || graph.entry.starts_with("src/") && !name.starts_with("src/")
        || !crate::inputs::source_tree(name)
    {
        return Ok(false);
    }
    let path = root.join(name);
    if !path.is_file() {
        return Ok(false);
    }
    for dir in path.ancestors().take_while(|d| *d != root) {
        ensure!(!fs::is_symlink(dir), "symlink in {name}");
        if dir != path && crate::bundle::is_output(root, dir) {
            return Ok(false);
        }
    }
    ensure!(
        path.metadata()?.len() <= u64::try_from(MAX_BYTES)?,
        "source limit exceeded"
    );
    if let Some(mime) = media {
        use base64::{Engine, engine::general_purpose::STANDARD};
        graph.add_media(
            name.to_owned(),
            mime,
            Arc::new(STANDARD.encode(fs::read(path)?)),
        );
        return Ok(true);
    }
    graph.draft.apply(&Edit {
        base: 0,
        changes: BTreeMap::from([(
            name.to_owned(),
            Some(Change::Set(fs::read_to_string(path)?)),
        )]),
    })?;
    graph.draft.revision = 0;
    Ok(true)
}

fn load(
    root: &Path,
    dir: &Path,
    files: &mut Site,
    size: &mut usize,
    index: &mut Checkout,
) -> Result<()> {
    for item in index.entries(dir)? {
        let (file_name, kind) = item?;
        let path = dir.join(&file_name);
        let Some(name) = path.strip_prefix(root)?.to_str() else {
            continue;
        };
        if file_name.to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir()
            && !index.is_output(root, &path)
            && name != "public"
            && file_name.to_str().is_some_and(crate::inputs::source_dir)
        {
            load(root, &path, files, size, index)?;
        } else if kind.is_file()
            && valid_name(name)
            && !name.ends_with(".d.ts")
            && !crate::inputs::project_file(name)
        {
            let meta = fs::symlink_metadata(&path)?;
            if !meta.is_file() {
                continue;
            }
            let len = usize::try_from(meta.len())?;
            ensure!(len <= MAX_BYTES, "file limit exceeded");
            *size += len;
            ensure!(
                *size <= livepage_rs::MAX_SOURCE_BYTES && files.len() < MAX_FILES,
                "source limit exceeded"
            );
            files.insert(name.into(), index.read(&path, name, &meta)?);
        }
    }
    Ok(())
}

fn shared_install(modules: &Path, runtime: &str) -> bool {
    let matches = |name: &str, expected: &[u8]| {
        !expected.is_empty()
            && fs::read(modules.join(name).join("package.json")).is_ok_and(|data| data == expected)
    };
    if runtime == "react.js" {
        matches(
            "react",
            include_bytes!(concat!(env!("OUT_DIR"), "/react.json")),
        ) && matches(
            "react-dom",
            include_bytes!(concat!(env!("OUT_DIR"), "/react-dom.json")),
        )
    } else {
        matches("vue", include_bytes!(concat!(env!("OUT_DIR"), "/vue.json")))
    }
}

fn runtime(root: &Path, view: &Snapshot) -> Option<Arc<String>> {
    static REACT: OnceLock<Option<Arc<String>>> = OnceLock::new();
    static VUE: OnceLock<Option<Arc<String>>> = OnceLock::new();
    let (slot, name, bundled) = if view.packages.keys().all(|p| {
        matches!(
            p.as_str(),
            "react" | "react-dom" | "react-dom/client" | "react/jsx-runtime"
        )
    }) {
        (&REACT, "react.js", &crate::vendor::REACT)
    } else if view.packages.len() == 1 && view.packages.contains_key("vue") {
        (&VUE, "vue.js", &crate::vendor::VUE)
    } else {
        return None;
    };
    // A sandbox can mount the same frozen dependencies used to prepare
    // the bundled runtimes. Never substitute a different project install.
    let modules = root.join("node_modules");
    if (fs::is_dir(&modules) || fs::is_file(root.join("package.json")))
        && (fs::canonicalize(&modules).ok()? != fs::canonicalize(ROOT.join("node_modules")).ok()?
            || !shared_install(&modules, name))
    {
        return None;
    }
    slot.get_or_init(|| {
        if !bundled.is_empty() {
            return Some(Arc::clone(bundled));
        }
        fs::read_to_string(ROOT.join("node_modules/.cache/livepage").join(name))
            .ok()
            .map(Arc::new)
    })
    .as_ref()
    .map(Arc::clone)
}

pub(crate) fn detect(mut exists: impl FnMut(&str) -> bool) -> Option<String> {
    [
        "src/main.tsx",
        "src/main.jsx",
        "src/index.tsx",
        "src/index.jsx",
        "index.html",
        "index.htm",
        "src/index.js",
        "App.tsx",
        "App.jsx",
        "App.vue",
        "src/App.tsx",
        "src/App.jsx",
        "src/App.vue",
        "main.tsx",
        "main.jsx",
        "main.ts",
        "main.js",
        "src/main.ts",
        "src/main.js",
        "src/main.mts",
        "src/main.mjs",
    ]
    .into_iter()
    .find(|name| exists(name))
    .map(str::to_owned)
}

// A simple Vue shell can use the same native SFC graph as a standalone App.vue.
// An explicit HTML entry always retains document and project-config semantics.
fn disk_entry(root: &Path, index: &mut Checkout) -> Option<String> {
    let entry = detect(|name| fs::is_file(root.join(name)))?;
    let mut text = |name: &str, limit: u64| {
        let path = root.join(name);
        let meta = fs::symlink_metadata(&path).ok()?;
        (meta.is_file() && meta.len() <= limit)
            .then(|| index.read(&path, name, &meta).ok())
            .flatten()
    };
    // A checkout can still contain the starter's JSX after the author
    // replaces the page with a self-contained HTML app. Keep its document
    // writable. External scripts and explicit entry choices keep precedence.
    if entry.starts_with("src/")
        && let Some(html) = text("index.html", MAX_BYTES as u64)
        && html.contains("<script")
        && html.contains("</script>")
        && !html.contains(&entry)
        && html.split("<script").skip(1).all(|tail| {
            tail.split_once('>')
                .is_some_and(|(tag, _)| !tag.to_ascii_lowercase().contains("src"))
        })
    {
        return Some("index.html".into());
    }
    if entry != "index.html" || !fs::is_file(root.join("src/App.vue")) {
        return Some(entry);
    }
    let mut small_text = |name: &str| text(name, 16384);
    let html = small_text("index.html").unwrap_or_default();
    if html.matches("<script").count() != 1
        || html.contains("<style")
        || html.contains("stylesheet")
        || html.contains("<base")
    {
        return Some(entry);
    }
    // Keep authored markup in the HTML engine. Only replace a bare mount shell.
    let body = if let Some((_, tail)) = html.split_once("<body>") {
        tail.split_once("</body>").map_or(tail, |(body, _)| body)
    } else {
        html.trim_start().trim_start_matches("<!doctype html>")
    };
    let body = body
        .split_whitespace()
        .collect::<String>()
        .replace('\'', "\"");
    for ext in ["js", "ts", "mjs", "mts", "cjs", "cts"] {
        let name = format!("vite.config.{ext}");
        if fs::present(&root.join(&name))
            && !small_text(&name).is_some_and(|text| {
                text.contains("@vitejs/plugin-vue") && livepage_rs::Rules::parse(&text).is_some()
            })
        {
            return Some(entry);
        }
    }
    for main in ["src/main.ts", "src/main.js", "src/main.mts", "src/main.mjs"] {
        if body == format!(r#"<divid="app"></div><scripttype="module"src="/{main}"></script>"#)
            && small_text(main).is_some_and(|text| {
                text.contains("createApp")
                    && text.contains("./App.vue")
                    && (text.contains(".mount('#app')") || text.contains(r##".mount("#app")"##))
            })
        {
            return Some(main.into());
        }
    }
    Some(entry)
}

pub(crate) fn history(path: &str, source: &str) -> bool {
    matches!(
        path.rsplit('.').next(),
        Some("jsx" | "tsx" | "js" | "ts" | "mts" | "mjs" | "vue")
    ) && (source.contains("createWebHistory()")
        || (source.contains("BrowserRouter")
            && source.contains("react-router")
            && !source.contains("basename")))
}

impl Project {
    pub fn discover(root: PathBuf, entry: Option<String>) -> Result<Self> {
        let dir = crate::cache::configured(&root).ok();
        Self::discover_in(root, entry, dir.as_deref())
    }

    pub fn discover_in(root: PathBuf, entry: Option<String>, dir: Option<&Path>) -> Result<Self> {
        Self::scan(root, entry, dir).map(|(project, _)| project)
    }

    pub fn for_dev(root: PathBuf, entry: Option<String>) -> Result<Self> {
        let dir = crate::cache::configured(&root).ok();
        // Only the local checkout may learn implicitly. Shared template
        // directories belong to the builder, never to an editing session.
        let (project, index) = Self::scan(root, entry, dir.as_deref())?;
        if !project.waiting
            && std::env::var_os("LIVEPAGE_CACHE_DIR").is_none()
            && let Some(path) = dir
            && let Err(error) = project.save_checkout(index, &path)
        {
            eprintln!("checkout cache: {error}");
        }
        Ok(project)
    }

    fn save_checkout(&self, index: Checkout, dir: &Path) -> Result<bool> {
        index.save(dir, |key| {
            self.inputs.contains_key(key) || self.graph.draft.contains(key)
        })
    }

    fn scan(root: PathBuf, entry: Option<String>, dir: Option<&Path>) -> Result<(Self, Checkout)> {
        let mut index = dir
            .map(|path| Checkout::open(path, None))
            .unwrap_or_default();
        let selected = entry.or_else(|| disk_entry(&root, &mut index));
        let waiting = selected.is_none();
        let mut project = Self::load_checkout(
            root,
            selected.unwrap_or_else(|| "index.html".to_owned()),
            &mut index,
        )?;
        project.waiting = waiting;
        if waiting && let Some(path) = project.graph.draft.names().find(|p| document(p)) {
            project.graph.entry = path.to_owned();
            project.waiting = false;
        }
        Ok((project, index))
    }

    // Build and warm need the entry graph, not a writable snapshot of every
    // file. HTML documents can refer to arbitrary paths and still need a scan.
    pub fn for_build(root: PathBuf, entry: Option<String>) -> Result<Self> {
        let Some(entry) = entry.or_else(|| disk_entry(&root, &mut Checkout::default())) else {
            let project = Self::discover(root, None)?;
            ensure!(
                !project.waiting,
                "waiting for index.html, App.tsx, App.vue or a main entry"
            );
            return Ok(project);
        };
        ensure!(valid_name(&entry), "invalid entry");
        if document(&entry) {
            return Self::open(root, entry);
        }
        let mut project = Self::empty(
            root,
            Graph::new(entry),
            Scope::Graph,
            &mut Checkout::default(),
        )?;
        project.imports_only = true;
        project.graph.imports_only();
        let tasks = project.root.join("tasks");
        if fs::is_dir(&tasks) && !fs::is_symlink(&tasks) {
            let mut files = Site::new();
            load(
                &project.root,
                &tasks,
                &mut files,
                &mut 0,
                &mut Checkout::default(),
            )?;
            files.retain(|path, _| document(path));
            project.graph.draft = livepage_rs::Draft::from_sources(files)?;
        }
        let name = project.graph.entry.to_owned();
        ensure!(
            load_import(&project.root, &mut project.graph, &name)?,
            "missing {name}"
        );
        Ok(project)
    }

    pub fn open(root: PathBuf, entry: String) -> Result<Self> {
        let dir = crate::cache::configured(&root).ok();
        Ok(Self::indexed(root, Some(entry), dir.as_deref(), None)?.0)
    }

    pub fn prepare_checkout(
        root: PathBuf,
        entry: Option<String>,
        dir: &Path,
        usage: &Usage,
    ) -> Result<Self> {
        Ok(Self::indexed(root, entry, Some(dir), Some(usage))?.0)
    }

    pub fn cache_native(
        root: PathBuf,
        entry: Option<String>,
        dir: &Path,
        usage: Usage,
    ) -> Result<serde_json::Value> {
        let entry = entry.or_else(|| disk_entry(&root, &mut Checkout::default()));
        let (mut project, unchanged) = match entry {
            Some(name) if document(&name) => {
                Self::indexed(root, Some(name), Some(dir), Some(&usage))?
            }
            other => (Self::for_build(root, other)?, false),
        };
        let mut value = serde_json::to_value(project.warm(dir, usage)?)?;
        value["path"] = json!(dir);
        value["hit"] = json!(
            unchanged
                || (value["compiled"] == 0
                    && value["reused"] != 0
                    && value["vendor"] != "built"
                    && value["tailwind"] != "built")
        );
        Ok(value)
    }

    fn indexed(
        root: PathBuf,
        entry: Option<String>,
        cache: Option<&Path>,
        usage: Option<&Usage>,
    ) -> Result<(Self, bool)> {
        let mut index = cache
            .map(|dir| Checkout::open(dir, usage))
            .unwrap_or_default();
        let entry = entry
            .or_else(|| disk_entry(&root, &mut index))
            .unwrap_or_else(|| "index.html".into());
        let project = Self::load_checkout(root, entry, &mut index)?;
        let unchanged = if let (Some(dir), Some(_)) = (cache, usage) {
            project.save_checkout(index, dir)?
        } else {
            false
        };
        Ok((project, unchanged))
    }

    fn load_checkout(root: PathBuf, entry: String, index: &mut Checkout) -> Result<Self> {
        ensure!(valid_name(&entry), "invalid entry");
        let mut graph = Graph::new(entry);
        let mut files = Site::new();
        let dir = source_root(&root, &graph.entry);
        ensure!(!fs::is_symlink(&dir), "symlinked source root");
        if fs::is_dir(&dir) {
            let mut size = 0;
            load(&root, &dir, &mut files, &mut size, index)?;
            let tasks = root.join("tasks");
            if dir != root && fs::is_dir(&tasks) && !fs::is_symlink(&tasks) {
                load(&root, &tasks, &mut files, &mut size, index)?;
            }
        }
        graph.draft = livepage_rs::Draft::from_sources(files)?;
        let project = Self::empty(root, graph, Scope::Checkout, index)?;
        index.profile();
        Ok(project)
    }

    fn empty(root: PathBuf, graph: Graph, scope: Scope, index: &mut Checkout) -> Result<Self> {
        let mut inputs = crate::inputs::capture(&root, &graph.entry, scope, index)?;
        let (assets, public) = crate::assets::load(&root, &graph.entry, index)?;
        inputs.extend(public);
        Ok(Self::from_parts(
            root,
            graph,
            Arc::new(inputs),
            Arc::new(assets),
        ))
    }

    fn from_parts(root: PathBuf, mut graph: Graph, inputs: Arc<Site>, assets: Arc<Site>) -> Self {
        let mut transforms = crate::inputs::transforms(&inputs);
        let (mut aliases, complete_paths) = crate::inputs::aliases(&inputs);
        let mut configs = inputs
            .iter()
            .filter(|(k, _)| k.starts_with("vite.config.") && !k.contains(".dev."));
        if transforms.project
            && let Some((_, text)) = configs.next()
            && configs.next().is_none()
        {
            if let Some(plan) = livepage_rs::Rules::parse(text)
                && (!plan.tsconfig_paths || complete_paths)
            {
                aliases.extend(plan.aliases.clone());
                graph.rules = Arc::new(plan);
                transforms.scripts = false;
                transforms.project = false;
            } else if transforms.scripts {
                transforms.prepared_react = livepage_rs::Rules::supports_prepared_react(text);
            }
        }
        graph.postcss = transforms.postcss;
        let mut key = blake3::Hasher::new();
        for (name, text) in inputs.iter().filter(|(name, _)| {
            name.starts_with("vite.config.") || name.starts_with("postcss.config.")
        }) {
            key.update(name.as_bytes())
                .update(&[0])
                .update(text.as_bytes())
                .update(&[0]);
        }
        graph.config_key = key.finalize().to_hex().to_string();
        for (name, data) in inputs.iter() {
            if name.starts_with("src/")
                && let Some(mime) = crate::assets::mime(name)
            {
                graph.add_media(name.clone(), mime, Arc::clone(data));
            }
        }
        graph.configure(aliases, assets.keys().cloned());
        Self {
            cache_digest: None,
            production: None,
            objects: Arc::default(),
            waiting: false,
            initial_disk: true,
            cached_vite: false,
            host: None,
            layers: None,
            spare: Default::default(),
            pending: None,
            document_patch: None,
            imports_only: false,
            inputs,
            transforms,
            assets,
            public_index: Arc::default(),
            tools: Tools::new(&root),
            dev: None,
            root,
            graph,
            frame: None,
            last_release: None,
            styles: Arc::default(),
        }
    }

    pub fn local_vite(&mut self, host: String) -> Result<()> {
        self.host = Some(host);
        self.graph.freeze()?;
        let layers = Arc::new(crate::vite_pool::Layers::new(
            self.checkout(),
            Arc::clone(&self.objects),
        ));
        self.dev = Some(Arc::new(crate::tools::DevServer::new(&self.root, layers)));
        Ok(())
    }

    pub fn vite_from_cache(mut self, dir: &Path) -> Result<Self> {
        let page = Self::cached_page(&self.root, dir, &self.graph.entry, &self.checkout())
            .ok_or_else(|| anyhow::anyhow!("missing or stale page, run livepage cache --vite"))?;
        self.cache_digest = Some(page.digest);
        self.production = page.production;
        self.site(Backend::Prepared(Arc::new(page.site)))?;
        self.freeze_vite()
    }

    pub fn freeze_vite(mut self) -> Result<Self> {
        self.cached_vite = true;
        if self.frame.is_none() {
            self.site(Backend::Vite)?;
        }
        self.graph.freeze()?;
        let layers = Arc::new(crate::vite_pool::Layers::new(
            self.checkout(),
            Arc::clone(&self.objects),
        ));
        // Viewer-only pools do not pay for an unused server. An operator can
        // reserve one prewarmed worker for the first editor.
        if std::env::var("LIVEPAGE_VITE_WARM").is_ok_and(|v| v == "1")
            && self
                .frame
                .as_ref()
                .and_then(|f| f.site.as_deref())
                .is_some_and(crate::limits::can_warm)
        {
            let dev = Arc::new(crate::tools::DevServer::private(
                &self.root,
                Arc::clone(&layers),
            ));
            dev.warm(Default::default());
            self.spare = Arc::new(Mutex::new(Some(dev)));
        }
        self.layers = Some(layers);
        Ok(self)
    }

    fn claim_worker(&mut self) {
        if let Some(layers) = &self.layers
            && self.dev.is_none()
        {
            let ready = self.spare.lock().ok().and_then(|mut spare| spare.take());
            self.dev = Some(ready.unwrap_or_else(|| {
                Arc::new(crate::tools::DevServer::private(
                    &self.root,
                    Arc::clone(layers),
                ))
            }));
        }
    }

    // Return at most one idle graph. A cloned in-flight transaction still
    // needs its private worker, so it is never eligible for handoff.
    pub fn return_worker(&mut self) {
        self.host = None;
        if let Some(dev) = self.dev.take()
            && Arc::strong_count(&dev) == 1
            && !crate::limits::pressure()
            && dev.reset()
            && let Ok(mut spare) = self.spare.lock()
            && spare.is_none()
        {
            *spare = Some(dev);
        }
    }

    pub fn start_editing(&mut self) -> Result<()> {
        if self.cached_vite && self.dev.is_none() {
            self.claim_worker();
            if let Err(error) = self.site(Backend::Vite) {
                self.dev = None;
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn template(mut self, dir: &Path) -> Result<Self> {
        if document(&self.graph.entry) {
            self.render()?;
            self.graph.freeze()?;
            return Ok(self);
        }
        let mut cache =
            Cache::open_in(&self.root, dir, &mut self.graph, &self.inputs, Usage::Reuse)?;
        self.render_inner(Some(&mut cache))?;
        self.graph.freeze()?;
        Ok(self)
    }

    pub fn warm(&mut self, dir: &Path, usage: Usage) -> Result<Stats> {
        if document(&self.graph.entry) {
            self.render()?;
            return Ok(Stats::default());
        }
        let mut cache = Cache::open_in(&self.root, dir, &mut self.graph, &self.inputs, usage)?;
        let frame = self.render_inner(Some(&mut cache))?;
        if frame.site.is_some() {
            return Ok(Stats::default());
        }
        cache.save(&frame)
    }

    fn tasks(&self) -> Site {
        let draft = &self.graph.draft;
        draft
            .under("tasks/")
            .filter(|p| document(p))
            .filter_map(|p| Some((p.strip_prefix("tasks/")?.to_owned(), draft.shared_text(p)?)))
            .collect()
    }

    fn site(&mut self, backend: Backend) -> Result<Arc<Frame>> {
        let vite = !matches!(backend, Backend::Document);
        let mut dev_port = None;
        let files = if let Backend::Prepared(site) = backend {
            site
        } else if self.cached_vite && self.frame.is_none() {
            let page = crate::prepared::read(&self.root, &self.graph.entry, &self.checkout())
                .ok_or_else(|| {
                    anyhow::anyhow!("missing or stale page, run livepage cache --vite")
                })?;
            self.production = page.production;
            Arc::new(page.site)
        } else if let Some(dev) = &self.dev {
            let draft = &self.graph.draft;
            let changes = draft
                .local_names()
                .map(|p| (p.to_owned(), draft.shared_text(p)))
                .collect();
            let docs = dev.layers.documents(&changes);
            ensure!(
                docs.contains_key("index.html"),
                "dev --vite needs index.html"
            );
            if self.frame.is_none()
                && changes.is_empty()
                && let Some(page) =
                    crate::prepared::read(&self.root, &self.graph.entry, &dev.layers.files)
            {
                if crate::limits::can_warm(&page.site) {
                    dev.warm(changes);
                }
                // A starter's pack may have no local reference in this checkout.
                // Retain its verified release for the initial revision only.
                self.production = page.production;
                Arc::new(page.site)
            } else {
                let host = self
                    .host
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("workspace closed"))?;
                dev_port = Some(dev.sync(changes, Some(host))?);
                Arc::new(docs)
            }
        } else if vite {
            if self.imports_only {
                *self = Self::open(self.root.clone(), self.graph.entry.clone())?;
            }
            Arc::new(self.vite("./", ViteConfig::Project)?)
        } else {
            let mut files = self.sources();
            files.retain(|p, _| {
                !crate::inputs::project_file(p)
                    && matches!(
                        p.rsplit('.').next(),
                        Some("html" | "htm" | "css" | "js" | "mjs" | "svg")
                    )
            });
            ensure!(
                files
                    .get(&self.graph.entry)
                    .is_some_and(|s| !s.trim().is_empty()),
                "empty HTML document"
            );
            Arc::new(files)
        };
        let frame = Arc::new(Frame {
            tasks: self.tasks(),
            entry: self.graph.entry.to_owned(),
            env: Arc::default(),
            site: Some(files),
            vite,
            root_route: vite && self.root_route(),
            dev_port,
            revision: self.graph.draft.revision,
            incomplete: self.graph.draft.is_open(),
            view: Snapshot::default(),
            vendor: self.frame.as_ref().map_or_else(
                || Arc::new("globalThis.__packages={};".into()),
                |f| Arc::clone(&f.vendor),
            ),
            css: Arc::default(),
            style_key: 0,
            prepared: None,
            release: Mutex::default(),
            vite_output: Mutex::default(),
            pages: OnceLock::new(),
            bindings: Default::default(),
        });
        self.frame = Some(Arc::clone(&frame));
        Ok(frame)
    }

    pub fn vite_release(&self, base: &str, preset: ViteConfig) -> Result<Arc<Release>> {
        self.vite_output(base, preset, BuildIntent::Export)
    }

    pub(crate) fn prepare_build(mut self) -> Result<()> {
        if SPARES.available_permits() < 1 << 20 {
            return Ok(());
        }
        // Never queue editor operations behind a speculative compiler.
        self.tools = self.tools.background();
        self.vite_output("./", ViteConfig::Project, BuildIntent::Prepare)?;
        Ok(())
    }

    fn vite_output(
        &self,
        base: &str,
        preset: ViteConfig,
        intent: BuildIntent,
    ) -> Result<Arc<Release>> {
        let assemble = |mut files: Site| -> Result<Arc<Release>> {
            crate::fonts::release(&mut files);
            let mut release = Release::site(&files)?;
            if let Some(frame) = self.frame.as_ref() {
                release.add_assets(&frame.tasks)?;
            } else {
                release.add_assets(&self.tasks())?;
            }
            if !self.assets.is_empty() {
                // Public inputs are immutable across revisions and workspace clones.
                let public = self
                    .public_index
                    .get_or_try_init(|| Release::site(&self.assets))?;
                release.add_public(public);
            }
            let mut external = Site::new();
            self.objects.include(&mut external, "")?;
            release.add_assets(&external)?;
            Ok(Arc::new(release))
        };
        let build = || assemble(self.vite(base, preset)?);
        if self.frame.is_none() && self.graph.draft.revision == 0 {
            return build();
        }
        let frame = self
            .frame
            .as_ref()
            .filter(|f| f.revision == self.graph.draft.revision && !f.incomplete)
            .ok_or_else(|| anyhow::anyhow!("save a valid revision before building"))?;
        let mut slot = frame
            .vite_output
            .lock()
            .map_err(|_| anyhow::anyhow!("build unavailable"))?;
        if let Some(found) = slot
            .iter_mut()
            .find(|item| item.preset == preset && item.base == base)
        {
            if matches!(intent, BuildIntent::Export) {
                found.reservation = None;
            }
            return Ok(Arc::clone(&found.release));
        }
        let release = if frame.vite
            && self.dev.is_none()
            && !self.cached_vite
            && frame.dev_port.is_none()
            && base == "./"
            && preset == ViteConfig::Project
        {
            assemble(
                frame
                    .site
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("missing Vite output"))?
                    .clone(),
            )?
        } else {
            build()?
        };
        let reservation = if matches!(intent, BuildIntent::Prepare) {
            let bytes = release.retained_bytes();
            let Some(space) = u32::try_from(bytes.max(1 << 20))
                .ok()
                .and_then(|n| SPARES.try_acquire_many(n).ok())
            else {
                return Ok(release);
            };
            release.prepare_zip()?;
            Some(space)
        } else {
            None
        };
        // The frame owns one revision. Keep both its relative export and
        // one alternate base, without evicting either on each switch.
        if slot.len() == 2 {
            let keep_first = slot[0].preset == ViteConfig::Project && slot[0].base == "./";
            slot.remove(usize::from(keep_first));
        }
        slot.push(ViteOutput {
            preset,
            base: base.to_owned(),
            release: Arc::clone(&release),
            reservation,
        });
        Ok(release)
    }

    pub(crate) fn vite(&self, base: &str, preset: ViteConfig) -> Result<Site> {
        // Automatic builds render first, explicit Vite builds enter here directly.
        // Both must consult the same production cache before starting a worker.
        let generate = |files| self.vite_with_files(base, preset, files);
        if base == "./"
            && preset == ViteConfig::Project
            && self.graph.draft.revision > 0
            && let Some(build) = &self.production
        {
            if let Some(patch) = &self.document_patch
                && patch.revision == self.graph.draft.revision
                && !env::var("LIVEPAGE_BUILD_REUSE").is_ok_and(|v| v == "0")
                && let Some(site) = patch.apply(build.site()?, "./")
            {
                return Ok(site);
            }
            if let Some(site) = build.link(self) {
                return Ok(site);
            }
        }
        if self.graph.draft.revision == 0 && base == "./" && preset == ViteConfig::Project {
            if let Some(build) = &self.production {
                return build.site();
            }
            crate::prepared::production(self, self.checkout(), generate)
        } else {
            generate(self.checkout())
        }
    }

    fn vite_with_files(&self, base: &str, preset: ViteConfig, mut files: Site) -> Result<Site> {
        self.objects.include(&mut files, "public/")?;
        let mut request = json!({"base":base,"preset":preset==ViteConfig::Web,"preview":preset==ViteConfig::Prepared,"owner":self.host});
        if preset == ViteConfig::Prepared
            && let Some(entry) = files.get("index.html").and_then(|doc| link::script(doc))
            && let name = entry.trim_start_matches("./").trim_start_matches('/')
            && let Some(source) = files.get(name)
            && source.contains("react-dom/client")
        {
            let members = crate::prepared::namespace::members(source);
            if !members.is_empty() {
                request["namespace"] = json!({"name":name,"members":members});
            }
        }
        let site = self.tools.site(request, files)?;
        validate_output(&site)?;
        Ok(site)
    }

    // Vite serves modules under /site/. History routers without a base
    // interpret that prefix as an application route, often a 404.
    fn root_route(&self) -> bool {
        let draft = &self.graph.draft;
        let check = |path: &str| {
            draft
                .text(path)
                .is_some_and(|source| history(path, &source))
        };
        if let Some(layers) = self
            .layers
            .as_ref()
            .or_else(|| self.dev.as_ref().map(|d| &d.layers))
        {
            return layers.routes.iter().any(|p| check(p)) || draft.local_names().any(check);
        }
        draft.names().any(check)
    }

    fn vite_document(&self) -> bool {
        let html = self.graph.draft.text(&self.graph.entry).unwrap_or_default();
        self.transforms.project
            || html.contains("<script")
                && [".tsx", ".jsx", ".vue", ".ts\"", ".ts'", ".mts\"", ".mts'"]
                    .iter()
                    .any(|suffix| html.contains(suffix))
    }

    // Only local dev may keep a server. Pools and builds must pin exact revisions.
    pub fn prefers_vite_dev(&self) -> bool {
        if !(self.transforms.project || self.graph.entry == "index.html" && self.vite_document()) {
            return false;
        }
        Self::vite_script(self.inputs.get("package.json").map(|s| s.as_str()))
            && (self.inputs.contains_key("index.html") || self.graph.draft.contains("index.html"))
            && self.root.join("node_modules/vite").is_dir()
    }

    pub fn auto_vite(root: &Path) -> bool {
        fs::is_file(root.join("index.html"))
            && fs::is_dir(root.join("node_modules/vite"))
            && [
                "pnpm-lock.yaml",
                "yarn.lock",
                "package-lock.json",
                "bun.lock",
            ]
            .iter()
            .any(|name| fs::is_file(root.join(name)))
            && (Self::vite_script(
                fs::read_to_string(root.join("package.json"))
                    .ok()
                    .as_deref(),
            ) || ["js", "mjs", "ts", "mts", "cjs", "cts"]
                .iter()
                .any(|ext| fs::is_file(root.join(format!("vite.config.{ext}")))))
    }

    fn vite_script(manifest: Option<&str>) -> bool {
        manifest
            .and_then(|manifest| serde_json::from_str::<serde_json::Value>(manifest).ok())
            .is_some_and(|manifest| {
                manifest["scripts"]["dev"].as_str().is_some_and(|cmd| {
                    let mut words = cmd.split_whitespace();
                    if words.next() != Some("vite") {
                        return false;
                    }
                    // The adapter owns host, port and browser launch. Preserve the
                    // explicit path for scripts with custom modes or config files.
                    while let Some(arg) = words.next() {
                        match arg {
                            "--open" | "--strictPort" => {}
                            "--port" if words.next().is_some_and(|v| v.parse::<u16>().is_ok()) => {}
                            _ => return false,
                        }
                    }
                    true
                })
            })
    }

    pub fn prepared_page(&self) -> bool {
        (self.cached_vite || self.dev.is_some())
            && self.frame.as_ref().is_some_and(|f| {
                f.vite
                    && f.dev_port.is_none()
                    && !f.incomplete
                    && f.revision == self.graph.draft.revision
            })
    }

    fn document_edit(&mut self) -> Option<(DocumentPatch, Site)> {
        let previous = self.document_patch.take();
        let draft = &self.graph.draft;
        let frame = self.frame.as_ref()?;
        if !self.cached_vite
            || self.dev.is_some()
            || frame.dev_port.is_some()
            || draft.revision == 0
            || draft.is_open()
        {
            return None;
        }
        let original = match previous {
            Some(patch) => Arc::clone(&patch.original),
            None if frame.revision == 0 => Arc::clone(frame.site.as_ref()?),
            None => return None,
        };
        let patch = DocumentPatch::new(original, draft)?;
        if self.inputs.iter().any(|(name, src)| {
            name.starts_with("vite.config.")
                && !name.contains(".dev.")
                && !livepage_rs::Rules::supports_linked_react(src)
        }) {
            return None;
        }
        let site = patch.apply((*patch.original).clone(), "/site/")?;
        Some((patch, site))
    }

    pub fn render(&mut self) -> Result<Arc<Frame>> {
        let disk = std::mem::take(&mut self.initial_disk) && !self.waiting;
        if self.waiting {
            self.graph.entry = detect(|name| self.graph.draft.contains(name))
                .or_else(|| {
                    self.graph
                        .draft
                        .names()
                        .find(|p| document(p))
                        .map(str::to_owned)
                })
                .ok_or_else(|| {
                    anyhow::anyhow!("waiting for index.html, App.tsx, App.vue or a main entry")
                })?;
            self.waiting = false;
        }
        // A glob can observe edits to a matched module even if no import
        // changed. Both prepared patches and unreferenced saves need this.
        if self.graph.draft.revision > 0
            && let Some(layers) = self
                .layers
                .as_ref()
                .or_else(|| self.dev.as_ref().map(|dev| &dev.layers))
            && !layers.disjoint(&self.graph.draft)
        {
            self.pending = None;
            self.document_patch = None;
            self.claim_worker();
            return self.site(Backend::Vite);
        }
        if let Some((patch, site)) = self.document_edit() {
            self.pending = None;
            self.document_patch = Some(Arc::new(patch));
            return self.site(Backend::Prepared(Arc::new(site)));
        }
        if let Some(mut pending) = self.pending.take()
            && let Some(frame) = &self.frame
            && frame.revision == pending.base
            && frame.revision < self.graph.draft.revision
            && !self.graph.draft.is_open()
            && let Some(page) = frame.site.as_deref()
        {
            // Load Vite alongside the embedded SFC compiler. Local edits
            // can overlap the imports without evaluating the build config.
            let warm = !self.transforms.scripts
                && self.graph.draft.revision == 1
                && !self.cached_vite
                && self.dev.is_some()
                && crate::limits::small_page(page);
            let sfc = warm && self.graph.draft.local_names().any(|p| p.ends_with(".vue"));
            let parallel = sfc && crate::vue::available();
            if parallel {
                self.tools.preload(json!({"preload": true, "sfc": true}));
            }
            if let Some(next) = pending.patch(
                &self.tools,
                crate::prepared::binding::Page {
                    site: page,
                    hits: (frame.revision == 0).then_some(&frame.bindings),
                },
                &self.graph.draft,
                &self.graph.rules,
                self.transforms,
                self.inputs.get("package.json").map(|s| s.as_str()),
            ) {
                let frame = self.site(Backend::Prepared(Arc::new(next)))?;
                if warm && !parallel {
                    self.tools.preload(json!({"preload": true, "sfc": sfc}));
                }
                self.pending = Some(pending);
                return Ok(frame);
            }
        }
        if let Some(layers) = self
            .layers
            .as_ref()
            .or_else(|| self.dev.as_ref().map(|dev| &dev.layers))
            && let Some(frame) = &self.frame
            && frame.dev_port.is_none()
            && let Some(site) = &frame.site
            && ((!self.transforms.scripts || self.transforms.prepared_react)
                && crate::prepared::rewrite::unreferenced(&self.graph.draft, site, &layers.files)
                || !self.transforms.scripts
                    && self.dev.is_none()
                    && crate::prepared::component::standalone(&self.graph.draft, &layers.files))
        {
            return self.site(Backend::Prepared(Arc::clone(site)));
        }
        self.claim_worker();
        if self.dev.is_some() {
            return self.site(Backend::Vite);
        }
        if document(&self.graph.entry) {
            return self.site(if self.vite_document() {
                Backend::Vite
            } else {
                Backend::Document
            });
        }
        if self.frame.is_some() || self.graph.draft.revision != 0 && !disk {
            return self.render_inner(None);
        }
        // An unavailable cache must never prevent previews or exports.
        let mut cache = match Cache::open(&self.root, &mut self.graph, &self.inputs, Usage::Reuse) {
            Ok(cache) => cache,
            Err(e) => {
                eprintln!("cache: {e}");
                return self.render_inner(None);
            }
        };
        let frame = self.render_inner(Some(&mut cache))?;
        if frame.site.is_some() {
            return Ok(frame);
        }
        if let Err(err) = cache.save(&frame) {
            eprintln!("cache: {err}");
        }
        Ok(frame)
    }

    fn render_inner(&mut self, mut cache: Option<&mut Cache>) -> Result<Arc<Frame>> {
        if self.transforms.project {
            return self.site(Backend::Vite);
        }
        let tools = &self.tools;
        let prior = self
            .frame
            .as_ref()
            .filter(|f| f.entry == self.graph.entry && f.site.is_none())
            .map(|f| (&f.view, f.revision));
        let compile_vue = |path: &str, text: &str| {
            crate::stylesheet::compile(
                tools,
                prior
                    .and_then(|(view, _)| view.modules.get(path))
                    .map(Arc::as_ref),
                path,
                text,
            )
        };
        let mut profile = crate::profile::Startup::start();
        let render = if self.imports_only {
            self.graph.render_from(compile_vue, |graph, name| {
                if !load_import(&self.root, graph, name)? {
                    return Ok(false);
                }
                if let Some(disk) = &cache {
                    disk.restore(graph, name);
                }
                Ok(true)
            })
        } else {
            self.graph.render_next(prior, compile_vue)
        };
        let mut view = match render {
            Ok(view) => view,
            Err(error)
                if (error.to_string().contains("cannot resolve")
                    || error
                        .to_string()
                        .contains("Use an inline template and plain CSS for preview"))
                    && self.root.join("index.html").is_file()
                    && self.root.join("node_modules/vite").is_dir() =>
            {
                return self.site(Backend::Vite);
            }
            Err(error) => return Err(error),
        };
        profile.mark("native-graph");
        // Native styles are inlined, so a relative @import would otherwise
        // resolve against the page URL and skip project PostCSS transforms.
        if !view.css.is_empty()
            && (view.css.contains("@import")
                || self.transforms.postcss
                    && view
                        .modules
                        .iter()
                        .any(|(path, unit)| !unit.css.is_empty() && !path.ends_with(".css")))
            && self.root.join("index.html").is_file()
            && self.root.join("node_modules/vite").is_dir()
        {
            return self.site(Backend::Vite);
        }
        // A disk-only build usually loads just the import graph. A glob
        // needs the directory membership, including files with no other edges.
        if self.imports_only
            && view.modules.iter().any(|(name, unit)| {
                unit.vite
                    && self
                        .graph
                        .draft
                        .text(name)
                        .is_some_and(|text| text.contains("glob"))
            })
        {
            *self = Self::open(self.root.clone(), self.graph.entry.clone())?;
            return self.render_inner(cache);
        }
        if view.modules.values().any(|unit| unit.vite) {
            ensure!(
                self.root.join("node_modules/vite").is_dir(),
                "computed imports, import.meta and advanced CSS modules require project Vite"
            );
            return self.site(Backend::Vite);
        }
        if let Some(disk) = cache.as_mut() {
            disk.prepare(&self.root, &self.graph, &view)?;
        }
        let previous = self.frame.as_ref();
        if let Some(prev) = previous {
            if prev.view.links == view.links {
                view.links = Arc::clone(&prev.view.links);
            }
            if prev.view.css == view.css {
                view.css = Arc::clone(&prev.view.css);
            }
        }
        let vendor = if let Some(prev) = previous.filter(|f| f.view.packages == view.packages) {
            view.packages = Arc::clone(&prev.view.packages);
            Arc::clone(&prev.vendor)
        } else if let Some(js) = cache.as_ref().and_then(|c| c.vendor()) {
            js
        } else if view.packages.is_empty() {
            Arc::new("globalThis.__packages={};".into())
        } else if let Some(runtime) = runtime(&self.root, &view) {
            runtime
        } else if let Some(js) = crate::vendor::bundle(&self.root, &view.packages)? {
            js
        } else {
            Arc::new(tools.run(json!({"packages":view.packages}))?)
        };

        profile.mark("native-dependencies");
        let utilities = uses_tailwind(&view);
        let mut hash = DefaultHasher::new();
        view.css.hash(&mut hash);
        if utilities {
            for unit in view.modules.values() {
                unit.candidates.hash(&mut hash);
            }
        }
        let style_key = hash.finish();
        let mut prepared = previous.and_then(|f| f.prepared.as_ref().map(Arc::clone));
        let css = if let Some(prev) = previous.filter(|f| f.style_key == style_key) {
            Arc::clone(&prev.css)
        } else if let Some(disk) = cache.as_ref()
            && let Some(css) = disk.tailwind()
        {
            prepared = disk
                .rules()
                .map(|index| Arc::new(Prepared::new(index, &view)));
            prepared.as_ref().map_or(css, |p| Arc::clone(&p.index.css))
        } else if utilities && let Some(css) = prepared.as_ref().and_then(|p| p.apply(&view)) {
            css
        } else if utilities {
            let mut content = String::new();
            for path in view.modules.keys() {
                if let Some(text) = self.graph.draft.text(path) {
                    content.push_str(&text);
                    content.push('\n');
                }
            }
            if previous.is_none() && cache.is_some() {
                let index: Index = serde_json::from_str(&self.tools.run(
                    json!({"css":view.css,"content":content,"isolated":true,"prepare":true}),
                )?)?;
                let css = Arc::clone(&index.css);
                prepared = Some(Arc::new(Prepared::new(Arc::new(index), &view)));
                css
            } else {
                self.stylesheet(style_key, &view.css, &content)?
            }
        } else {
            Arc::clone(&view.css)
        };
        profile.mark("native-css");
        let frame = Arc::new(Frame {
            tasks: self.tasks(),
            entry: self.graph.entry.to_owned(),
            env: self
                .frame
                .as_ref()
                .filter(|old| old.site.is_none())
                .map_or_else(
                    || Arc::new(client_environment(&self.inputs, ClientMode::Preview)),
                    |old| Arc::clone(&old.env),
                ),
            site: None,
            vite: false,
            root_route: false,
            dev_port: None,
            revision: self.graph.draft.revision,
            incomplete: self.graph.draft.is_open(),
            view,
            css,
            vendor,
            style_key,
            prepared,
            release: Mutex::default(),
            vite_output: Mutex::default(),
            pages: OnceLock::new(),
            bindings: Default::default(),
        });
        self.frame = Some(Arc::clone(&frame));
        Ok(frame)
    }

    fn stylesheet(&self, key: u64, css: &str, content: &str) -> Result<Arc<String>> {
        let mut recent = self
            .styles
            .lock()
            .map_err(|_| anyhow::anyhow!("stylesheet cache unavailable"))?;
        if let Some((_, hit)) = recent.iter().find(|(id, _)| *id == key) {
            return Ok(Arc::clone(hit));
        }
        let output = Arc::new(
            self.tools
                .run(json!({"css":css,"content":content,"isolated":true}))?,
        );
        if output.len() <= 512 * 1024 {
            if recent.len() >= 4 {
                recent.pop_front();
            }
            recent.push_back((key, Arc::clone(&output)));
        }
        Ok(output)
    }

    pub fn export(&mut self, out: &Path, output: Output) -> Result<()> {
        ensure!(!self.graph.draft.is_open(), "incomplete draft");
        let frame = self.render()?;
        if frame.site.is_some() || (!self.assets.is_empty() && matches!(output, Output::Static)) {
            ensure!(
                matches!(output, Output::Static),
                "HTML needs no browser compiler"
            );
            return self.output(frame.revision, "client")?.write(out);
        }
        let browser = matches!(output, Output::Browser);
        let pkg = ROOT.join("web/pkg");
        let has_vue = frame.view.modules.keys().any(|name| name.ends_with(".vue"));
        ensure!(
            !browser || pkg.join("livepage_bg.wasm").exists(),
            "run npm run wasm first"
        );
        fs::create_dir_all(out)?;
        ensure!(
            fs::read_dir(out)?.next().is_none(),
            "choose an empty output directory"
        );
        fs::write(out.join("vendor.js"), frame.vendor.as_bytes())?;
        fs::write(out.join("style.css"), frame.css.as_bytes())?;
        fs::write(out.join("app.js"), self.script(&frame, output, "./")?)?;
        if browser {
            let mut files = vec!["livepage.js", "livepage_bg.wasm"];
            if has_vue {
                files.push("sfc.js");
            }
            for file in files {
                fs::copy(pkg.join(file), out.join(file))?;
            }
            let sources: BTreeMap<_, _> = frame
                .view
                .modules
                .iter()
                .map(|(p, u)| (p, (self.graph.draft.text(p), &u.imports, &u.css)))
                .collect();
            serde_json::to_writer(fs::File::create(out.join("sources.json"))?, &sources)?;
        }
        fs::write(out.join("index.html"), static_html())?;
        Ok(())
    }

    pub fn inspect(&self, path: Option<&str>, offset: usize) -> Result<serde_json::Value> {
        let draft = &self.graph.draft;
        let view = self.frame.as_ref().map(|f| &f.view);
        if let Some(path) = path {
            let text = draft
                .text(path)
                .ok_or_else(|| anyhow::anyhow!("unknown source file"))?;
            let advance = |s: &str, count: usize| {
                if s.as_bytes().get(..count).is_some_and(<[u8]>::is_ascii) {
                    return count;
                }
                s.char_indices().nth(count).map_or(s.len(), |(at, _)| at)
            };
            let rest = &text[advance(&text, offset)..];
            let source = &rest[..advance(rest, 16000)];
            return Ok(
                json!({"revision":draft.revision,"path":path,"source":source,
                "size":text.len(),"sha256":draft.sha256(path),"next":(source.len() < rest.len()).then(|| offset+16000),
                "imports":view.and_then(|v|v.links.get(path)),
                "compiledRevision":self.frame.as_ref().map(|f|f.revision)}),
            );
        }
        Ok(
            json!({"revision":draft.revision,"entry":self.graph.entry,"incomplete":draft.is_open(),
            "files":draft.names().collect::<Vec<_>>(),"compiledRevision":self.frame.as_ref().map(|f|f.revision),
            "packages":view.map(|v|v.packages.keys().collect::<Vec<_>>())}),
        )
    }

    pub fn checkout(&self) -> Site {
        let mut files = self.inputs.as_ref().clone();
        files.extend(self.sources());
        files
    }

    pub fn sources(&self) -> BTreeMap<String, Arc<String>> {
        let draft = &self.graph.draft;
        draft
            .names()
            .filter_map(|path| Some((path.to_owned(), draft.shared_text(path)?)))
            .collect()
    }

    pub fn output(&mut self, base: u64, mode: &str) -> Result<Arc<Release>> {
        self.output_at(base, mode, "./")
    }

    pub fn output_at(&mut self, base: u64, mode: &str, url: &str) -> Result<Arc<Release>> {
        let mut release = self.generate(base, mode, url)?;
        if matches!(mode, "web" | "vite")
            || self.dev.is_some()
            || self.cached_vite
            || mode == "client" && self.frame.as_ref().is_some_and(|f| f.site.is_none())
        {
            return Ok(release);
        }
        if let Some(frame) = &self.frame
            && !frame.tasks.is_empty()
        {
            Arc::make_mut(&mut release).add_assets(&frame.tasks)?;
        }
        if !self.assets.is_empty() {
            Arc::make_mut(&mut release).add_assets(&self.assets)?;
        }
        Ok(release)
    }

    fn generate(&mut self, base: u64, mode: &str, url: &str) -> Result<Arc<Release>> {
        ensure!(base == self.graph.draft.revision, "revision conflict");
        let frame = self
            .frame
            .as_ref()
            .filter(|f| f.revision == base && !f.incomplete)
            .ok_or_else(|| anyhow::anyhow!("incomplete or invalid draft"))?;
        if matches!(mode, "vite" | "web")
            || mode == "client" && (self.dev.is_some() || self.cached_vite)
        {
            return self.vite_release(
                url,
                if mode == "web" {
                    ViteConfig::Web
                } else {
                    ViteConfig::Project
                },
            );
        }
        if let Some(site) = &frame.site {
            ensure!(mode == "client", "choose client mode for an HTML entry");
            let mut files = site.as_ref().clone();
            if !files.contains_key("index.html") {
                let page = files
                    .get(&self.graph.entry)
                    .ok_or_else(|| anyhow::anyhow!("missing HTML entry"))?;
                files.insert("index.html".into(), Arc::clone(page));
            }
            return Ok(Arc::new(Release::site(&files)?));
        }
        if mode == "client" {
            return self.release(base, url);
        }
        if mode == "chunks" {
            let mut files = BTreeMap::new();
            let mut html = static_html();
            let entry = serde_json::to_string(&self.graph.entry)?;
            let env =
                serde_json::to_string(&client_environment(&self.inputs, ClientMode::Build(url)))?;
            files.insert(
                "app.js".into(),
                Arc::new(format!(
                    "{RUNTIME}\nconst preview=createPreview({entry},{env},false);"
                )),
            );
            files.insert("vendor.js".into(), Arc::clone(&frame.vendor));
            files.insert("style.css".into(), Arc::clone(&frame.css));
            let mut tags = String::new();
            for (name, patch) in frame.view.delta(None) {
                if let Some(patch) = patch {
                    let file = format!("{}.js", blake3::hash(name.as_bytes()).to_hex());
                    write!(tags, r#"<script src="./{file}"></script>"#)?;
                    files.insert(file,Arc::new(format!("preview.update({},{{links:{},factory(require,exports,__env){{\n{}\n}}}});",serde_json::to_string(name)?,serde_json::to_string(&patch.links)?,patch.code)));
                }
            }
            tags.push_str("<script>preview.mount()</script></body>");
            html = html.replace("</body>", &tags);
            files.insert("index.html".into(), Arc::new(html));
            return Ok(Arc::new(Release::new(files, None)));
        }
        ensure!(matches!(mode, "static" | "hydrate"), "unknown release mode");
        let body = self.tools.run(
            json!({"render":self.graph.entry,"modules":frame.view.delta(None),"env":client_environment(&self.inputs, ClientMode::Prerender)}),
        )?;
        let mut html = static_html();
        let mut files = BTreeMap::new();
        if mode == "static" {
            html = html.replace(
                r#"<script src="./vendor.js"></script><script src="./app.js"></script>"#,
                "",
            );
        } else {
            let mut imports = frame.view.packages.as_ref().clone();
            let (pkg, item) = if self.graph.entry.ends_with(".vue") {
                ("vue", "createSSRApp")
            } else {
                ("react-dom/client", "hydrateRoot")
            };
            imports.entry(pkg.into()).or_default().insert(item.into());
            files.insert(
                "vendor.js".into(),
                Arc::new(self.tools.run(json!({"packages":imports}))?),
            );
            files.insert(
                "app.js".into(),
                Arc::new(self.script(frame, Output::Static, url)?.replacen(
                    "preview.mount();",
                    "preview.mount(true);",
                    1,
                )),
            );
        }
        html = html.replacen(
            r#"<div id="root"></div>"#,
            &format!(r#"<div id="root">{body}</div>"#),
            1,
        );
        files.insert("index.html".into(), Arc::new(html));
        files.insert("style.css".into(), Arc::clone(&frame.css));
        Ok(Arc::new(Release::new(files, None)))
    }

    fn release(&mut self, base: u64, url: &str) -> Result<Arc<Release>> {
        ensure!(base == self.graph.draft.revision, "revision conflict");
        ensure!(!self.graph.draft.is_open(), "incomplete draft");
        let Some(frame) = self.frame.as_ref().filter(|f| f.revision == base) else {
            anyhow::bail!("draft has errors")
        };
        // The initial frame is shared by the pool. Only materialize output
        // when requested. Cache the last base URL used for this revision.
        let mut slot = frame
            .release
            .lock()
            .map_err(|_| anyhow::anyhow!("release unavailable"))?;
        let release = if let Some((_, cached)) = slot.as_ref().filter(|(prefix, _)| prefix == url) {
            Arc::clone(cached)
        } else {
            let files = BTreeMap::from([
                ("index.html".into(), Arc::new(static_html())),
                (
                    "app.js".into(),
                    Arc::new(self.script(frame, Output::Static, url)?),
                ),
                ("vendor.js".into(), Arc::clone(&frame.vendor)),
                ("style.css".into(), Arc::clone(&frame.css)),
            ]);
            // Include immutable inputs before sharing the release. Appending
            // them on each download would discard its assembled archive.
            let mut current = Release::new(files, self.last_release.as_deref());
            current.add_assets(&frame.tasks)?;
            if !self.assets.is_empty() {
                let public = self
                    .public_index
                    .get_or_try_init(|| Release::site(&self.assets))?;
                current.add_public(public);
            }
            let current = Arc::new(current);
            *slot = Some((url.to_owned(), Arc::clone(&current)));
            current
        };
        self.last_release = Some(Arc::clone(&release));
        Ok(release)
    }

    fn script(&self, frame: &Frame, mode: Output, url: &str) -> Result<String> {
        let mut js = String::new();
        let browser = matches!(mode, Output::Browser);
        let entry = serde_json::to_string(&self.graph.entry)?;
        writeln!(
            js,
            "(() => {{\n{RUNTIME}\nconst preview=createPreview({entry},{},{browser});",
            serde_json::to_string(&client_environment(&self.inputs, ClientMode::Build(url)))?
        )?;
        for (name, unit) in frame.view.delta(None) {
            if let Some(patch) = unit {
                writeln!(
                    js,
                    "preview.update({},{{shape:{},links:{},factory(require,exports,__env){{\n{}\n}}}});",
                    serde_json::to_string(name)?,
                    serde_json::to_string(patch.shape)?,
                    serde_json::to_string(&patch.links)?,
                    patch.code
                )?;
            }
        }
        writeln!(js, "preview.mount();")?;
        if browser {
            let version = blake3::hash(js.as_bytes());
            writeln!(
                js,
                "{CLIENT}\n{}\nattachEditor(preview,{entry},'{version}');",
                include_str!("../web/browser.js")
            )?;
        }
        writeln!(js, "}})();")?;
        Ok(js)
    }
}

fn static_html() -> String {
    HTML.replace(
        "<style",
        r#"<link rel="stylesheet" href="./style.css"><style"#,
    )
}
