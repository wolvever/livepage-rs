use crate::{Draft, Edit, Imports, Unit, compile};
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
    pub links: BTreeMap<String, BTreeMap<String, String>>,
    pub packages: Imports,
    pub css: String,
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
                    && links == prev.links.get(path)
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

#[derive(Debug)]
pub struct Graph {
    pub entry: String,
    pub draft: Draft,
    cache: BTreeMap<String, Arc<Unit>>,
}

impl Graph {
    pub fn new(entry: String) -> Self {
        Self {
            entry,
            draft: Draft::default(),
            cache: BTreeMap::new(),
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
        self.draft.apply(edit)?;
        for key in edit.changes.keys() {
            self.cache.remove(key);
        }
        Ok(())
    }

    fn resolve(&self, path: &str, spec: &str) -> Result<String> {
        let mut parts: Vec<_> = if spec.starts_with("@/") {
            vec!["src"]
        } else {
            path.rsplit_once('/')
                .map(|(dir, _)| dir.split('/').collect())
                .unwrap_or_default()
        };
        for part in spec.trim_start_matches("@/").split('/') {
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
        for suffix in [
            "",
            ".tsx",
            ".ts",
            ".jsx",
            ".js",
            ".vue",
            "/index.tsx",
            "/index.ts",
            "/index.jsx",
            "/index.js",
        ] {
            let key = format!("{base}{suffix}");
            if self.draft.contains(&key) {
                return Ok(key);
            }
        }
        bail!("{path}: cannot resolve {spec}")
    }

    pub fn render(&mut self, mut sfc: impl FnMut(&str, &str) -> Result<Sfc>) -> Result<Snapshot> {
        let mut view = Snapshot::default();
        let mut pending = vec![self.entry.to_owned()];
        while let Some(path) = pending.pop() {
            if view.modules.contains_key(&path) {
                continue;
            }
            let unit = if let Some(unit) = self.cache.get(&path) {
                Arc::clone(unit)
            } else {
                let Some(text) = self.draft.text(&path) else {
                    bail!("missing {path}")
                };
                let unit = Arc::new(if path.ends_with(".vue") {
                    let Sfc { code, css } = sfc(&path, &text)?;
                    Unit {
                        css,
                        ..compile(&path, &code)?
                    }
                } else if path.ends_with(".css") {
                    Unit {
                        css: text.into_owned(),
                        ..Unit::default()
                    }
                } else {
                    compile(&path, &text)?
                });
                self.cache.insert(path.to_owned(), Arc::clone(&unit));
                unit
            };
            if !unit.css.is_empty() {
                view.css.push_str(&unit.css);
                view.css.push('\n');
            }
            for (spec, names) in &unit.imports {
                if spec.starts_with('.') || spec.starts_with("@/") {
                    let target = self.resolve(&path, spec)?;
                    view.links
                        .entry(path.to_owned())
                        .or_default()
                        .insert(spec.to_owned(), target.to_owned());
                    pending.push(target);
                } else {
                    view.packages
                        .entry(spec.to_owned())
                        .or_default()
                        .extend(names.iter().cloned());
                }
            }
            view.modules.insert(path, unit);
        }
        if self.entry.ends_with(".vue") {
            view.packages
                .entry("vue".into())
                .or_default()
                .insert("createApp".into());
        }
        if self.entry.ends_with('x') || view.packages.contains_key("react-dom/client") {
            for (dep, name) in [
                ("react", "createElement"),
                ("react", "useSyncExternalStore"),
                ("react-dom", "flushSync"),
                ("react-dom/client", "createRoot"),
            ] {
                view.packages
                    .entry(dep.into())
                    .or_default()
                    .insert(name.into());
            }
        }
        self.cache.retain(|key, _| view.modules.contains_key(key));
        Ok(view)
    }
}
