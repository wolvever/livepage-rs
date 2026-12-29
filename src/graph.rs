use crate::{Change, Draft, Edit, Imports, Unit, compiler::compile_for, resources};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Deserialize)]
pub struct Sfc {
    pub code: String,
    pub css: String,
}

#[derive(Debug, Default)]
pub struct Snapshot {
    pub modules: BTreeMap<String, Arc<Unit>>,
    pub links: Arc<BTreeMap<String, BTreeMap<String, String>>>,
    pub packages: Arc<Imports>,
    pub css: Arc<String>,
}

#[derive(Serialize, Debug)]
pub struct Patch<'a> {
    pub code: &'a str,
    pub shape: &'a str,
    pub links: Option<&'a BTreeMap<String, String>>,
}

impl Snapshot {
    pub fn delta<'a>(&'a self, previous: Option<&'a Self>) -> BTreeMap<&'a str, Option<Patch<'a>>> {
        let mut changes = BTreeMap::new();
        for (path, unit) in &self.modules {
            let links = self.links.get(path);
            if previous.is_some_and(|prev| {
                prev.modules.get(path).is_some_and(|u| Arc::ptr_eq(unit, u))
                    && (Arc::ptr_eq(&self.links, &prev.links) || links == prev.links.get(path))
            }) {
                continue;
            }
            changes.insert(
                path.as_str(),
                Some(Patch {
                    code: &unit.code,
                    shape: &unit.shape,
                    links,
                }),
            );
        }
        if let Some(prev) = previous {
            for path in prev
                .modules
                .keys()
                .filter(|p| !self.modules.contains_key(*p))
            {
                changes.insert(path.as_str(), None);
            }
        }
        changes
    }
}

#[derive(Clone, Debug)]
pub struct Graph {
    pub entry: String,
    pub draft: Draft,
    shared: Arc<BTreeMap<String, Arc<Unit>>>,
    cache: BTreeMap<String, Arc<Unit>>,
    single: Option<String>,
    aliases: Arc<BTreeMap<String, String>>,
    pub rules: Arc<crate::Rules>,
    pub config_key: String,
    pub postcss: bool,
    partial: bool,
    media: Arc<BTreeMap<String, (&'static str, Arc<String>)>>,
    public: Arc<std::collections::BTreeSet<String>>,
}

// A complete JS module followed by whitespace or a new comment has identical
// output. Require a new line so the preceding token cannot consume the comment.
fn trivia(append: &str, tail: &str) -> bool {
    let suffix = format!("{append}{tail}");
    let text = suffix.trim_ascii();
    if text.is_empty() {
        return true;
    }
    if !suffix[..suffix.len() - suffix.trim_ascii_start().len()].contains(['\n', '\r']) {
        return false;
    }
    if let Some(line) = text.strip_prefix("//") {
        return !line.contains(['\r', '\n', '\u{2028}', '\u{2029}']);
    }
    text.strip_prefix("/*")
        .and_then(|body| body.split_once("*/"))
        .is_some_and(|(_, rest)| rest.is_empty())
}

impl Graph {
    pub fn new(entry: String) -> Self {
        Self {
            entry,
            draft: Draft::default(),
            shared: Arc::default(),
            cache: BTreeMap::new(),
            single: None,
            aliases: Arc::default(),
            rules: Arc::default(),
            config_key: String::new(),
            postcss: false,
            partial: false,
            media: Arc::default(),
            public: Arc::default(),
        }
    }

    /// A graph loaded on demand cannot enumerate all glob matches.
    pub fn imports_only(&mut self) {
        self.partial = true;
    }

    pub fn add_media(&mut self, name: String, mime: &'static str, data: Arc<String>) {
        Arc::make_mut(&mut self.media).insert(name, (mime, data));
    }

    pub fn configure(
        &mut self,
        paths: BTreeMap<String, String>,
        public: impl Iterator<Item = String>,
    ) {
        self.aliases = Arc::new(paths);
        self.public = Arc::new(public.collect());
    }

    fn alias(&self, spec: &str) -> Option<String> {
        self.aliases
            .iter()
            .filter_map(|(pattern, to)| {
                if let Some(prefix) = pattern.strip_suffix('*') {
                    let tail = spec.strip_prefix(prefix)?;
                    return Some((prefix.len(), format!("/{}{tail}", to.strip_suffix('*')?)));
                }
                (spec == pattern).then(|| (usize::MAX, format!("/{to}")))
            })
            .max_by_key(|(len, _)| *len)
            .map(|(_, path)| path)
    }

    /// Move immutable sources and transforms into shared storage. Cloning
    /// the resulting graph starts with empty source and transform overlays.
    pub fn freeze(&mut self) -> Result<()> {
        self.draft.freeze()?;
        self.shared = Arc::new(std::mem::take(&mut self.cache));
        Ok(())
    }

    pub fn is_shared(&self) -> bool {
        !self.shared.is_empty()
    }

    fn cached(&self, path: &str) -> Option<&Arc<Unit>> {
        if self.is_shared() && self.draft.inherits(path) {
            self.shared.get(path).or_else(|| self.cache.get(path))
        } else {
            self.cache.get(path)
        }
    }

    /// Seed a validated transform. Import links are always resolved against the current draft.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn restore(&mut self, path: String, unit: Arc<Unit>) {
        self.cache.insert(path, unit);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn seed(&mut self, path: String, imports: Imports, css: String) {
        self.cache.insert(
            path,
            Arc::new(Unit {
                imports,
                css,
                ..Unit::default()
            }),
        );
    }

    pub fn apply(&mut self, edit: &Edit) -> Result<()> {
        let reuse = match edit.changes.first_key_value() {
            Some((key, Some(Change::Append { append, tail })))
                if edit.changes.len() == 1
                    && matches!(
                        key.rsplit('.').next(),
                        Some("js" | "mjs" | "ts" | "mts" | "jsx" | "tsx")
                    )
                    && !self.draft.is_open()
                    && trivia(append, tail) =>
            {
                self.cached(key).cloned()
            }
            _ => None,
        };
        self.draft.apply(edit)?;
        self.single = match edit.changes.first_key_value() {
            Some((key, Some(_))) if edit.changes.len() == 1 => Some(key.to_owned()),
            _ => None,
        };
        if let (Some(key), Some(unit)) = (&self.single, reuse) {
            self.cache.insert(key.clone(), unit);
        } else {
            for key in edit.changes.keys() {
                self.cache.remove(key);
            }
        }
        Ok(())
    }

    fn resolve(
        &mut self,
        path: &str,
        spec: &str,
        load: &mut impl FnMut(&mut Self, &str) -> Result<bool>,
    ) -> Result<String> {
        let mut parts: Vec<_> = if spec.starts_with('/') {
            vec![]
        } else if spec.starts_with("@/") {
            vec!["src"]
        } else {
            path.rsplit_once('/')
                .map(|(dir, _)| dir.split('/').collect())
                .unwrap_or_default()
        };
        for part in spec
            .strip_prefix("@/")
            .unwrap_or(spec)
            .trim_start_matches('/')
            .split('/')
        {
            match part {
                "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        bail!("outside source tree: {spec}")
                    }
                }
                _ => parts.push(part),
            }
        }
        let base = parts.join("/");
        // Match Vite's exact-file and TypeScript output substitution order.
        // Use the same probes for the draft and a one-shot build from disk.
        let mut found = |key: &str| -> Result<bool> {
            Ok(self.draft.contains(key) || self.media.contains_key(key) || load(self, key)?)
        };
        if found(&base)? {
            return Ok(base);
        }
        if let Some((stem, extension)) = base.rsplit_once('.') {
            let alternatives: &[&str] = match extension {
                "js" => &["ts", "tsx"],
                "jsx" => &["tsx"],
                "mjs" => &["mts"],
                _ => &[],
            };
            for extension in alternatives {
                let key = format!("{stem}.{extension}");
                if found(&key)? {
                    return Ok(key);
                }
            }
        }
        for prefix in ["", "/index"] {
            for extension in ["mjs", "js", "mts", "ts", "jsx", "tsx", "json", "vue"] {
                let key = format!("{base}{prefix}.{extension}");
                if found(&key)? {
                    return Ok(key);
                }
            }
        }
        bail!("{path}: cannot resolve {spec}")
    }

    fn unit(
        &mut self,
        path: &str,
        sfc: &mut impl FnMut(&str, &str) -> Result<Sfc>,
    ) -> Result<Arc<Unit>> {
        Ok(
            if let Some(unit) = self.cached(path).filter(|u| !u.contextual) {
                Arc::clone(unit)
            } else {
                let Some(text) = self.draft.text(path) else {
                    bail!("missing {path}")
                };
                let compile = |name: &str, code: &str| {
                    compile_for(
                        name,
                        code,
                        (code.contains("import.meta") && !(self.partial && code.contains("glob")))
                            .then_some(&self.draft),
                        &self.rules,
                    )
                };
                let mut unit = if path.ends_with(".json") {
                    resources::data(&text)?
                } else if path.ends_with(".vue") {
                    let Sfc { code, css } = sfc(path, &text)?;
                    Unit {
                        css,
                        style_source: text.find("<style lang=").map(|i| text[i..].to_owned()),
                        ..compile(path, &code)?
                    }
                } else if path.ends_with(".svg") {
                    // The same self-contained asset works in the live graph and offline builds.
                    let svg = serde_json::to_string(text.as_ref())?;
                    Unit {
                        code: format!(
                            "exports.__esModule=true;exports.default='data:image/svg+xml;charset=utf-8,'+encodeURIComponent({svg});"
                        ),
                        ..Unit::default()
                    }
                } else if path.ends_with(".module.css") {
                    let processed;
                    let css = if self.postcss {
                        processed = sfc(path, &text)?.css;
                        processed.as_str()
                    } else {
                        &text
                    };
                    crate::css_module::compile(path, css).unwrap_or_else(|| Unit {
                        vite: true,
                        ..Unit::default()
                    })
                } else if path.ends_with(".less")
                    || path.ends_with(".scss")
                    || self.postcss && path.ends_with(".css")
                {
                    resources::stylesheet(&sfc(path, &text)?.css)
                } else if path.ends_with(".css") {
                    resources::stylesheet(&text)
                } else if let Some(unit) = self.shared.get(path)
                    && let Some(original) = self.draft.template_text(path)
                    && !self.rules.replaces_source(path)
                    && let Some(updated) = unit.relabel(original, &text)
                {
                    updated
                } else {
                    compile(path, &text)?
                };
                if let Some(base) = self.shared.get(path)
                    && base.tokens == unit.tokens
                {
                    unit.tokens = Arc::clone(&base.tokens);
                }
                let unit = Arc::new(unit);
                self.cache.insert(path.to_owned(), Arc::clone(&unit));
                unit
            },
        )
    }

    // A single existing module with unchanged imports and CSS cannot alter
    // resolution, the npm bundle, or stylesheet order. Reuse that snapshot.
    pub fn render_next(
        &mut self,
        previous: Option<(&Snapshot, u64)>,
        mut sfc: impl FnMut(&str, &str) -> Result<Sfc>,
    ) -> Result<Snapshot> {
        if let Some((prev, base)) = previous
            && base.checked_add(1) == Some(self.draft.revision)
            && let Some(path) = self.single.take()
            && !path.ends_with(".svg")
            && let Some(old) = prev.modules.get(&path)
            && !prev
                .modules
                .keys()
                .any(|key| key.split_once('?').is_some_and(|(id, _)| id == path))
        {
            let new = self.unit(&path, &mut sfc)?;
            if old.imports == new.imports && old.css == new.css && old.styles == new.styles {
                let mut modules = prev.modules.clone();
                modules.insert(path, new);
                return Ok(Snapshot {
                    modules,
                    packages: Arc::clone(&prev.packages),
                    links: Arc::clone(&prev.links),
                    css: Arc::clone(&prev.css),
                });
            }
        }
        self.render(sfc)
    }

    pub fn render(&mut self, sfc: impl FnMut(&str, &str) -> Result<Sfc>) -> Result<Snapshot> {
        self.render_from(sfc, |_, _| Ok(false))
    }

    /// Load missing relative imports on demand for a one-shot disk build.
    /// The normal editor and browser resolve only against their draft.
    pub fn render_from(
        &mut self,
        mut sfc: impl FnMut(&str, &str) -> Result<Sfc>,
        mut load: impl FnMut(&mut Self, &str) -> Result<bool>,
    ) -> Result<Snapshot> {
        let mut modules = BTreeMap::new();
        let mut links = BTreeMap::<String, BTreeMap<String, String>>::new();
        let mut packages = Imports::new();
        let mut styles = Vec::new();
        let mut has_css = false;
        let mut pending = vec![self.entry.to_owned()];
        while let Some(path) = pending.pop() {
            if modules.contains_key(&path) {
                continue;
            }
            let unit = self.unit(&path, &mut sfc)?;
            has_css |= !unit.css.is_empty();
            if !unit.css.is_empty() || !unit.styles.is_empty() {
                styles.push(path.clone());
            }
            for (spec, names) in &unit.imports {
                let alias = self.alias(spec);
                if let Some(source) = self.rules.modules.get(spec) {
                    if !modules.contains_key(spec) {
                        modules.insert(
                            spec.clone(),
                            Arc::new(crate::compile("virtual.js", source)?),
                        );
                    }
                    links
                        .entry(path.clone())
                        .or_default()
                        .insert(spec.clone(), spec.clone());
                } else if let Some(asset) = spec.strip_prefix('/')
                    && self.public.contains(asset)
                {
                    let url = serde_json::to_string(spec)?;
                    modules.entry(spec.clone()).or_insert_with(|| {
                        Arc::new(Unit {
                            code: format!("exports.__esModule=true;exports.default={url};"),
                            ..Unit::default()
                        })
                    });
                    links
                        .entry(path.to_owned())
                        .or_default()
                        .insert(spec.clone(), spec.clone());
                } else if alias.is_some() || spec.starts_with(['.', '/']) || spec.starts_with("@/")
                {
                    let source = alias.as_deref().unwrap_or(spec);
                    let (file, query) = source
                        .split_once('?')
                        .map_or((source, None), |(f, q)| (f, Some(q)));
                    let target = self.resolve(&path, file, &mut load)?;
                    if let Some((mime, data)) = self.media.get(&target) {
                        let id = format!("{target}?{}", query.unwrap_or("url"));
                        if !modules.contains_key(&id) {
                            modules
                                .insert(id.clone(), Arc::new(resources::media(mime, data, query)?));
                        }
                        links
                            .entry(path.clone())
                            .or_default()
                            .insert(spec.clone(), id);
                        continue;
                    }
                    if let Some(kind) = query {
                        let id = format!("{target}?{kind}");
                        if !modules.contains_key(&id) {
                            let text = self
                                .draft
                                .text(&target)
                                .ok_or_else(|| anyhow::anyhow!("missing {target}"))?;
                            modules.insert(
                                id.clone(),
                                Arc::new(resources::query(&target, &text, kind)?),
                            );
                        }
                        links
                            .entry(path.clone())
                            .or_default()
                            .insert(spec.clone(), id);
                        continue;
                    }
                    links
                        .entry(path.to_owned())
                        .or_default()
                        .insert(spec.to_owned(), target.to_owned());
                    pending.push(target);
                } else {
                    packages
                        .entry(spec.to_owned())
                        .or_default()
                        .extend(names.iter().cloned());
                }
            }
            modules.insert(path, unit);
        }
        if self.entry.ends_with(".vue") {
            packages
                .entry("vue".into())
                .or_default()
                .insert("createApp".into());
        }
        if self.entry.ends_with('x') || packages.contains_key("react-dom/client") {
            for (dep, name) in [
                ("react", "createElement"),
                ("react", "useSyncExternalStore"),
                ("react-dom", "flushSync"),
                ("react-dom/client", "createRoot"),
            ] {
                packages.entry(dep.into()).or_default().insert(name.into());
            }
        }
        let css = if !has_css {
            String::new()
        } else {
            resources::styles(styles, &modules, &links, |id, spec| {
                use base64::{Engine, engine::general_purpose::STANDARD};
                if let Some(asset) = spec.strip_prefix('/')
                    && self.public.contains(asset)
                {
                    return Ok(spec.to_owned());
                }
                let alias = self.alias(spec);
                let target = self.resolve(id, alias.as_deref().unwrap_or(spec), &mut load)?;
                if let Some((mime, data)) = self.media.get(&target) {
                    return Ok(format!("data:{mime};base64,{data}"));
                }
                if target.ends_with(".svg")
                    && let Some(text) = self.draft.text(&target)
                {
                    return Ok(format!(
                        "data:image/svg+xml;base64,{}",
                        STANDARD.encode(text.as_bytes())
                    ));
                }
                bail!("{id}: cannot resolve CSS asset {spec}")
            })?
        };
        self.cache.retain(|key, _| modules.contains_key(key));
        Ok(Snapshot {
            modules,
            links: Arc::new(links),
            packages: Arc::new(packages),
            css: Arc::new(css),
        })
    }
}
