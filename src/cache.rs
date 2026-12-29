// A single bounded snapshot per entry. Only the initial disk revision can read or write it.
use crate::project::{Frame, Site};
use crate::volume as fs;
use anyhow::{Context, Result, ensure};
use livepage_rs::{Graph, Snapshot, Unit};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

const LIMIT: usize = 32 << 20;

pub fn configured(root: &Path) -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("LIVEPAGE_CACHE_DIR").filter(|v| !v.is_empty()) {
        let dir = std::path::absolute(dir)?;
        ensure!(
            !crate::volume::is_symlink(&dir),
            "symlinked cache directory"
        );
        return Ok(dir);
    }
    directory(root)
}

pub fn directory(root: &Path) -> Result<PathBuf> {
    let state = root.join(".livepage");
    ensure!(
        !crate::volume::is_symlink(&state),
        "symlinked .livepage directory"
    );
    let dir = state.join("cache");
    ensure!(
        !crate::volume::is_symlink(&dir),
        "symlinked cache directory"
    );
    Ok(dir)
}

#[derive(Default, Serialize, Deserialize)]
struct Image {
    modules: BTreeMap<String, (String, Arc<Unit>)>,
    #[serde(default)]
    processors: Option<String>,
    vendor: Option<Asset>,
    tailwind: Option<Asset>,
    rules: Option<Arc<crate::styles::Index>>,
}

#[derive(Serialize, Deserialize)]
struct Asset {
    key: String,
    output: Option<Content>,
}

// Record a reference only after the selected bundle matches byte for byte.
// The cache stamp binds these references to this binary's runtime contents.
#[derive(Serialize, Deserialize)]
enum Content {
    React,
    Vue,
    Text(Arc<String>),
}

impl Content {
    fn vendor(code: Arc<String>) -> Self {
        if !code.is_empty() && code.as_str() == crate::vendor::REACT_JS {
            Self::React
        } else if !code.is_empty() && code.as_str() == crate::vendor::VUE_JS {
            Self::Vue
        } else {
            Self::Text(code)
        }
    }

    fn text(&self) -> &Arc<String> {
        match self {
            Self::React => &crate::vendor::REACT,
            Self::Vue => &crate::vendor::VUE,
            Self::Text(text) => text,
        }
    }
}

#[derive(Default, Serialize)]
pub struct Stats {
    compiled: usize,
    reused: usize,
    vendor: &'static str,
    tailwind: &'static str,
}

#[derive(PartialEq, Eq)]
pub enum Usage {
    Reuse,
    Refresh,
}

pub struct Cache {
    inputs: Arc<Site>,
    file: PathBuf,
    stamp: blake3::Hasher,
    previous: Option<blake3::Hash>,
    installed: Option<blake3::Hasher>,
    image: Image,
    dirty: bool,
    stats: Stats,
}

fn digest(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

// Include the actual transforms and their pinned toolchains in the format version.
fn stamp() -> blake3::Hasher {
    static STAMP: std::sync::OnceLock<blake3::Hasher> = std::sync::OnceLock::new();
    STAMP
        .get_or_init(|| {
            let mut hash = blake3::Hasher::new();
            hash.update(b"livepage-3");
            hash.update(blake3::hash(crate::vendor::REACT_JS.as_bytes()).as_bytes());
            hash.update(blake3::hash(crate::vendor::VUE_JS.as_bytes()).as_bytes());
            hash.update(include_bytes!("styles.rs"));
            hash.update(include_bytes!("compiler.rs"));
            hash.update(include_bytes!("vendor.rs"));
            hash.update(include_bytes!("graph.rs"));
            hash.update(include_bytes!("config.rs"));
            hash.update(include_bytes!("stylesheet.rs"));
            hash.update(include_bytes!("meta.rs"));
            hash.update(include_bytes!("resources.rs"));
            hash.update(include_bytes!("css_assets.rs"));
            hash.update(include_bytes!("css_module.rs"));
            hash.update(include_bytes!("../Cargo.lock"));
            hash.update(include_bytes!("../package-lock.json"));
            hash.update(include_bytes!("../web/sfc.mjs"));
            hash.update(include_bytes!("../scripts/tools.mjs"));
            hash.update(include_bytes!("../scripts/style-index.mjs"));
            hash
        })
        .clone()
}

fn read(file: &Path, stamp: &blake3::Hasher) -> Option<(Image, blake3::Hash)> {
    let bytes = fs::cache_bytes(file, u64::try_from(LIMIT).ok()?)?;
    let (checksum, payload) = bytes.split_at_checked(32)?;
    let digest = stamp.clone().update(payload).finalize();
    if checksum != digest.as_bytes() {
        return None;
    }
    Some((serde_json::from_slice(payload).ok()?, digest))
}

// Package output assumes a frozen install. Without a lock, keep only source transforms.
fn dependencies(root: &Path, inputs: &Site) -> Option<blake3::Hasher> {
    let mut hash = blake3::Hasher::new();
    // A local install may replace a parent preset without touching the lockfile.
    if let Some(dir) = root
        .ancestors()
        .find(|dir| dir.join("node_modules").is_dir())
    {
        hash.update(
            dir.join("node_modules")
                .canonicalize()
                .ok()?
                .as_os_str()
                .as_encoded_bytes(),
        );
    }
    for dir in root.ancestors() {
        let mut locked = false;
        for name in [
            "package.json",
            "package-lock.json",
            "npm-shrinkwrap.json",
            "pnpm-lock.yaml",
            "yarn.lock",
            "bun.lock",
            "bun.lockb",
        ] {
            // The checkout already validated and loaded root package files.
            // Graph-only builds and parent installations can still fall back to disk.
            let digest = if dir == root
                && let Some(data) = inputs.get(name)
            {
                blake3::hash(data.as_bytes())
            } else {
                match fs::read(dir.join(name)) {
                    Ok(data) => blake3::hash(&data),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(_) => return None,
                }
            };
            hash.update(name.as_bytes()).update(digest.as_bytes());
            locked |= name != "package.json";
        }
        if locked {
            return Some(hash);
        }
    }
    None
}

fn processed(path: &str, unit: &Unit, graph: &Graph) -> bool {
    unit.style_source.is_some()
        || path.ends_with(".less")
        || path.ends_with(".scss")
        || graph.postcss && path.ends_with(".css")
}

impl Cache {
    pub fn open(root: &Path, graph: &mut Graph, inputs: &Arc<Site>, usage: Usage) -> Result<Self> {
        Self::open_in(root, &configured(root)?, graph, inputs, usage)
    }

    pub fn open_in(
        root: &Path,
        dir: &Path,
        graph: &mut Graph,
        inputs: &Arc<Site>,
        usage: Usage,
    ) -> Result<Self> {
        ensure!(!dir.is_symlink(), "symlinked cache directory");
        let file = dir.join(digest(graph.entry.as_bytes()));
        let mut stamp = stamp();
        stamp.update(graph.config_key.as_bytes());
        let (mut image, previous) = if usage == Usage::Refresh {
            (Image::default(), None)
        } else {
            read(&file, &stamp)
                .map(|(image, hash)| (image, Some(hash)))
                .unwrap_or_default()
        };
        if let Some(index) = image.rules.as_mut().and_then(Arc::get_mut)
            && let Some(asset) = image.tailwind.as_ref().and_then(|a| a.output.as_ref())
        {
            index.css = Arc::clone(asset.text());
        }
        let mut installed = None;
        if image.processors.is_some() {
            installed = dependencies(root, inputs);
            if installed
                .as_ref()
                .map(|h| h.finalize().to_hex().to_string())
                != image.processors
            {
                image
                    .modules
                    .retain(|path, (_, unit)| !processed(path, unit, graph));
            }
        }
        let cache = Self {
            inputs: Arc::clone(inputs),
            file,
            stamp,
            previous,
            installed,
            image,
            dirty: false,
            stats: Stats::default(),
        };
        for path in cache.image.modules.keys() {
            cache.restore(graph, path);
        }
        Ok(cache)
    }

    pub fn restore(&self, graph: &mut Graph, path: &str) {
        if let Some((hash, unit)) = self.image.modules.get(path)
            && graph
                .draft
                .text(path)
                .is_some_and(|s| digest(s.as_bytes()) == *hash)
        {
            graph.restore(path.to_owned(), Arc::clone(unit));
        }
    }

    // Resolve imports again before this step. A missing file, a new extension or a
    // changed index file can redirect an unchanged import to a different module.
    pub fn prepare(&mut self, root: &Path, graph: &Graph, view: &Snapshot) -> Result<()> {
        let mut source = blake3::Hasher::new();
        let modules = &mut self.image.modules;
        self.dirty |= modules.len() != view.modules.len();
        modules.retain(|path, (_, unit)| {
            view.modules
                .get(path)
                .is_some_and(|current| Arc::ptr_eq(unit, current))
        });
        self.stats.reused = modules.len();
        self.stats.compiled = view.modules.len() - modules.len();
        self.dirty |= self.stats.compiled != 0;
        for (path, unit) in &view.modules {
            let (hash, _) = modules.entry(path.to_owned()).or_insert_with(|| {
                let text = graph.draft.text(path).unwrap_or_default();
                (digest(text.as_bytes()), Arc::clone(unit))
            });
            // SWC's shape covers every byte except JSX text. A heading edit
            // keeps all utility declarations. Vue and other inputs use the full source.
            let style_input = if unit.shape.is_empty() {
                hash.as_str()
            } else {
                unit.shape.as_str()
            };
            source
                .update(path.as_bytes())
                .update(&[0])
                .update(style_input.as_bytes())
                .update(&[0]);
        }
        let utilities = uses_tailwind(view);
        let processed = view
            .modules
            .iter()
            .any(|(path, unit)| processed(path, unit, graph));
        let deps = if utilities || !view.packages.is_empty() || processed {
            self.installed
                .take()
                .or_else(|| dependencies(root, &self.inputs))
        } else {
            None
        };
        self.image.processors = if processed {
            deps.as_ref()
                .map(|h| h.clone().finalize().to_hex().to_string())
                .or_else(|| Some("unlocked".into()))
        } else {
            None
        };
        let vendor = if !view.packages.is_empty() {
            let imports = serde_json::to_vec(&view.packages)?;
            deps.clone()
                .map(|mut h| h.update(&imports).finalize().to_hex().to_string())
        } else {
            None
        };
        // Reuse the prepared template until the config or its tracked inputs change.
        let config = ["js", "cjs", "ts", "mjs"]
            .iter()
            .map(|ext| root.join(format!("tailwind.config.{ext}")))
            .find(|path| utilities && path.exists());
        let style = if utilities && let Some(mut hash) = deps {
            hash.update(source.finalize().as_bytes())
                .update(view.css.as_bytes());
            if let Some(path) = config {
                hash.update(b"frozen-config");
                if let Some(data) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| self.inputs.get(n))
                {
                    hash.update(data.as_bytes());
                } else {
                    hash.update(&fs::read(path)?);
                }
                Some(hash.finalize().to_hex().to_string())
            } else {
                Some(hash.finalize().to_hex().to_string())
            }
        } else {
            None
        };
        for (asset, key) in [
            (&mut self.image.vendor, vendor),
            (&mut self.image.tailwind, style),
        ] {
            if asset.as_ref().map(|a| &a.key) != key.as_ref() {
                self.dirty = true;
                *asset = key.map(|key| Asset { key, output: None });
            }
        }
        self.stats.vendor = if view.packages.is_empty() {
            "none"
        } else if self.vendor().is_some() {
            "hit"
        } else {
            "built"
        };
        self.stats.tailwind = if !utilities {
            "none"
        } else if self.tailwind().is_some() {
            "hit"
        } else {
            "built"
        };
        Ok(())
    }

    pub fn vendor(&self) -> Option<Arc<String>> {
        self.image
            .vendor
            .as_ref()
            .and_then(|a| a.output.as_ref().map(|c| Arc::clone(c.text())))
    }
    pub fn tailwind(&self) -> Option<Arc<String>> {
        self.image
            .tailwind
            .as_ref()
            .and_then(|a| a.output.as_ref().map(|c| Arc::clone(c.text())))
    }

    pub fn rules(&self) -> Option<Arc<crate::styles::Index>> {
        self.image.rules.as_ref().map(Arc::clone)
    }
    pub fn save(mut self, frame: &Frame) -> Result<Stats> {
        self.image.rules = frame.prepared.as_ref().map(|s| Arc::clone(&s.index));
        if self.dirty {
            if let Some(asset) = &mut self.image.vendor {
                asset.output = Some(Content::vendor(Arc::clone(&frame.vendor)));
            }
            if let Some(asset) = &mut self.image.tailwind {
                asset.output = Some(Content::Text(Arc::clone(&frame.css)));
            }
            let payload = serde_json::to_vec(&self.image)?;
            ensure!(payload.len() + 32 <= LIMIT, "native cache exceeds 32 MiB");
            // Glob membership and asset queries need fresh resolution. A new
            // Arc can still produce a byte-identical cache. Avoid replacing it.
            let digest = self.stamp.update(&payload).finalize();
            if self.previous == Some(digest) {
                return Ok(self.stats);
            }
            let dir = self.file.parent().context("invalid cache path")?;
            if !dir.exists() {
                fs::create_dir_all(dir)?;
                match fs::File::create_new(dir.join(".gitignore")) {
                    Ok(mut file) => file.write_all(b"*\n")?,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
            }
            fs::publish(
                &self.file,
                &[digest.as_bytes(), &payload],
                fs::Publish::Cache,
            )?;
        }
        Ok(self.stats)
    }
}

pub fn uses_tailwind(view: &Snapshot) -> bool {
    view.css.contains("@tailwind")
        || view.css.contains("@apply")
        || view.css.split("@import").skip(1).any(|part| {
            let value = part.trim_start();
            value.starts_with("\"tailwindcss") || value.starts_with("'tailwindcss")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_embedded_outputs_are_shared() -> Result<()> {
        let empty = Content::vendor(Arc::new(String::new()));
        assert!(matches!(empty, Content::Text(_)));
        for source in [crate::vendor::REACT_JS, crate::vendor::VUE_JS] {
            if source.is_empty() {
                continue;
            }
            let bytes = serde_json::to_vec(&Content::vendor(Arc::new(source.to_owned())))?;
            assert!(bytes.len() < 16);
            let first: Content = serde_json::from_slice(&bytes)?;
            let second: Content = serde_json::from_slice(&bytes)?;
            assert_eq!(first.text().as_str(), source);
            assert!(Arc::ptr_eq(first.text(), second.text()));

            let mut patched = source.to_owned();
            patched.replace_range(..1, if source.starts_with(' ') { "x" } else { " " });
            let bytes = serde_json::to_vec(&Content::vendor(Arc::new(patched.clone())))?;
            let decoded: Content = serde_json::from_slice(&bytes)?;
            assert!(matches!(decoded, Content::Text(_)));
            assert_eq!(decoded.text().as_str(), patched);
        }
        Ok(())
    }
}
