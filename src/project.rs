use crate::cache::{Cache, Stats, Usage, uses_tailwind};
use crate::release::Release;
use crate::tools::{ROOT, Tools};
use anyhow::{Result, ensure};
use livepage_rs::{Change, Edit, Graph, MAX_BYTES, MAX_FILES, Snapshot, valid_name};
use serde_json::json;
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    env,
    fmt::Write,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub const RUNTIME: &str = include_str!("../web/runtime.js");
pub const CLIENT: &str = include_str!("../web/client.js");
pub const HTML: &str = r#"<!DOCTYPE html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style id="style"></style></head><body><div id="root"></div><script src="./vendor.js"></script><script src="./app.js"></script></body></html>"#;

pub struct Frame {
    pub revision: u64,
    pub incomplete: bool,
    pub view: Snapshot,
    pub vendor: Arc<String>,
    pub css: Arc<String>,
    style_key: u64,
    release: Mutex<Option<Arc<Release>>>,
}

pub enum Output {
    Static,
    Browser,
}

#[derive(Clone)]
pub struct Project {
    pub root: PathBuf,
    tools: Tools,
    pub graph: Graph,
    pub frame: Option<Arc<Frame>>,
    last_release: Option<Arc<Release>>,
}

pub fn environment() -> BTreeMap<String, String> {
    env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(k, _)| k.starts_with("VITE_"))
        .collect()
}

pub fn source_root(root: &Path, entry: &str) -> PathBuf {
    if entry.starts_with("src/") {
        root.join("src")
    } else {
        root.to_owned()
    }
}

fn load(root: &Path, dir: &Path, edit: &mut Edit, size: &mut usize) -> Result<()> {
    for file in fs::read_dir(dir)? {
        let file = file?;
        let path = file.path();
        let Some(name) = path.strip_prefix(root)?.to_str() else {
            continue;
        };
        let kind = file.file_type()?;
        let file_name = file.file_name();
        if file_name.to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir()
            && !matches!(
                file_name.to_str(),
                Some("node_modules" | "target" | "dist" | "public")
            )
        {
            load(root, &path, edit, size)?;
        } else if kind.is_file() && valid_name(name) && !name.ends_with(".d.ts") {
            *size += usize::try_from(file.metadata()?.len())?;
            ensure!(
                *size <= MAX_BYTES && edit.changes.len() < MAX_FILES,
                "source limit exceeded"
            );
            edit.changes
                .insert(name.into(), Some(Change::Set(fs::read_to_string(path)?)));
        }
    }
    Ok(())
}

impl Project {
    pub fn open(root: PathBuf, entry: String) -> Result<Self> {
        ensure!(valid_name(&entry), "invalid entry");
        let mut graph = Graph::new(entry);
        let mut edit = Edit {
            base: 0,
            changes: BTreeMap::new(),
        };
        let dir = source_root(&root, &graph.entry);
        ensure!(!dir.is_symlink(), "symlinked source root");
        load(&root, &dir, &mut edit, &mut 0)?;
        if !edit.changes.is_empty() {
            graph.apply(&edit)?;
        }
        graph.draft.revision = 0;
        Ok(Self {
            tools: Tools::new(&root),
            root,
            graph,
            frame: None,
            last_release: None,
        })
    }

    pub fn template(mut self) -> Result<Self> {
        let mut cache = Cache::open(&self.root, &mut self.graph, Usage::Pool)?;
        self.render_inner(Some(&mut cache))?;
        self.graph.freeze()?;
        Ok(self)
    }

    pub fn warm(&mut self) -> Result<Stats> {
        let mut cache = Cache::open(&self.root, &mut self.graph, Usage::Warm)?;
        let frame = self.render_inner(Some(&mut cache))?;
        cache.save(&frame)
    }

    pub fn render(&mut self) -> Result<Arc<Frame>> {
        if self.graph.draft.revision != 0 || self.frame.is_some() {
            return self.render_inner(None);
        }
        // An unavailable cache must never prevent previews or exports.
        let mut cache = match Cache::open(&self.root, &mut self.graph, Usage::Project) {
            Ok(cache) => cache,
            Err(e) => {
                eprintln!("cache: {e}");
                return self.render_inner(None);
            }
        };
        let frame = self.render_inner(Some(&mut cache))?;
        if let Err(err) = cache.save(&frame) {
            eprintln!("cache: {err}");
        }
        Ok(frame)
    }

    fn render_inner(&mut self, mut cache: Option<&mut Cache>) -> Result<Arc<Frame>> {
        let tools = &self.tools;
        let mut view = self.graph.render(|path, text| {
            Ok(serde_json::from_str(
                &tools.run(json!({"vue":path,"source":text}))?,
            )?)
        })?;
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
        } else {
            Arc::new(tools.run(json!({"packages":view.packages}))?)
        };

        let utilities = uses_tailwind(&view);
        let mut hash = DefaultHasher::new();
        view.css.hash(&mut hash);
        if utilities {
            for unit in view.modules.values() {
                unit.candidates.hash(&mut hash);
            }
        }
        let style_key = hash.finish();
        let css =
            if let Some(prev) = previous.filter(|f| f.style_key == style_key) {
                Arc::clone(&prev.css)
            } else if let Some(css) = cache.and_then(|c| c.tailwind()) {
                css
            } else if utilities {
                let mut content = String::new();
                for path in view.modules.keys() {
                    if let Some(text) = self.graph.draft.text(path) {
                        content.push_str(&text);
                        content.push('\n');
                    }
                }
                Arc::new(tools.run(
                    json!({"css":view.css,"content":content,"isolated":self.graph.is_shared()}),
                )?)
            } else {
                Arc::clone(&view.css)
            };
        let frame = Arc::new(Frame {
            revision: self.graph.draft.revision,
            incomplete: self.graph.draft.is_open(),
            view,
            css,
            vendor,
            style_key,
            release: Mutex::default(),
        });
        self.frame = Some(Arc::clone(&frame));
        Ok(frame)
    }

    pub fn export(&mut self, out: &Path, output: Output) -> Result<()> {
        ensure!(!self.graph.draft.is_open(), "incomplete draft");
        let frame = self.render()?;
        let browser = matches!(output, Output::Browser);
        let pkg = Path::new(ROOT).join("web/pkg");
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
        fs::write(out.join("app.js"), self.script(&frame, output)?)?;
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
            let mut chars = text.chars().skip(offset);
            let source: String = chars.by_ref().take(16000).collect();
            return Ok(
                json!({"revision":draft.revision,"path":path,"source":source,
                "next":chars.next().map(|_| offset+16000),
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

    pub fn release(&mut self, base: u64) -> Result<Arc<Release>> {
        ensure!(base == self.graph.draft.revision, "revision conflict");
        ensure!(!self.graph.draft.is_open(), "incomplete draft");
        let Some(frame) = self.frame.as_ref().filter(|f| f.revision == base) else {
            anyhow::bail!("draft has errors")
        };
        // The initial frame is shared by the pool. Only materialize output
        // when requested, once per successful revision, even across workspaces.
        let mut slot = frame
            .release
            .lock()
            .map_err(|_| anyhow::anyhow!("release unavailable"))?;
        let release = if let Some(cached) = slot.as_ref() {
            Arc::clone(cached)
        } else {
            let files = BTreeMap::from([
                ("index.html", Arc::new(static_html())),
                ("app.js", Arc::new(self.script(frame, Output::Static)?)),
                ("vendor.js", Arc::clone(&frame.vendor)),
                ("style.css", Arc::clone(&frame.css)),
            ]);
            let current = Arc::new(Release::new(files, self.last_release.as_deref()));
            *slot = Some(Arc::clone(&current));
            current
        };
        self.last_release = Some(Arc::clone(&release));
        Ok(release)
    }

    fn script(&self, frame: &Frame, mode: Output) -> Result<String> {
        let mut js = String::new();
        let browser = matches!(mode, Output::Browser);
        let entry = serde_json::to_string(&self.graph.entry)?;
        writeln!(
            js,
            "(() => {{\n{RUNTIME}\nconst preview=createPreview({entry},{},{browser});",
            serde_json::to_string(&environment())?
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
            writeln!(
                js,
                "{CLIENT}\n{}\nattachEditor(preview,{entry});",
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
