// One immutable source tree per template. A lease keeps its absolute root
// stable for Vite's optimizer. Only one workspace owns a live graph at a time.
use crate::project::Site;
use anyhow::Result;
use once_cell::sync::OnceCell;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use tempfile::TempDir;

pub type Overlay = BTreeMap<String, Option<Arc<String>>>;

// A missing entry inherits the read-only layer. An explicit None deletes it.
fn lookup<'a>(base: Option<&'a Layers>, files: &'a Overlay, name: &str) -> Option<&'a Arc<String>> {
    match files.get(name) {
        Some(value) => value.as_ref(),
        None => base?.files.get(name),
    }
}

pub fn delta(base: Option<&Layers>, before: &Overlay, after: &Overlay) -> (Value, Vec<String>) {
    let mut changes = serde_json::Map::new();
    let mut added = Vec::new();
    for name in after
        .keys()
        .chain(before.keys().filter(|p| !after.contains_key(*p)))
    {
        let old = lookup(base, before, name);
        let new = lookup(base, after, name);
        if matches!((old,new),(Some(a),Some(b)) if Arc::ptr_eq(a,b)) || old == new {
            continue;
        }
        if old.is_none() {
            added.push(name.clone());
        }
        changes.insert(name.clone(), serde_json::json!(new));
    }
    (Value::Object(changes), added)
}

pub struct Layers {
    pub files: Site,
    objects: Arc<crate::project::objects::Objects>,
    documents: Site,
    pub routes: Vec<String>,
    globs: OnceCell<Option<crate::project::globs::Globs>>,
    lower: OnceCell<TempDir>,
    free: Mutex<Vec<TempDir>>,
}

impl Layers {
    pub fn new(files: Site, objects: Arc<crate::project::objects::Objects>) -> Self {
        let documents = files
            .iter()
            .filter(|(k, _)| crate::assets::document(k) && !k.starts_with("public/"))
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect();
        let routes = files
            .iter()
            .filter(|(path, text)| {
                livepage_rs::valid_name(path)
                    && !path.starts_with("public/")
                    && crate::project::history(path, text)
            })
            .map(|(k, _)| k.clone())
            .collect();
        Self {
            objects,
            documents,
            routes,
            files,
            globs: OnceCell::new(),
            lower: OnceCell::new(),
            free: Mutex::default(),
        }
    }

    pub fn disjoint(&self, draft: &livepage_rs::Draft) -> bool {
        self.globs
            .get_or_init(|| crate::project::globs::Globs::read(&self.files))
            .as_ref()
            .is_some_and(|globs| draft.local_names().all(|path| globs.excludes(path)))
    }

    pub fn documents(&self, edits: &Overlay) -> Site {
        let mut docs = self.documents.clone();
        for (name, text) in edits {
            if crate::assets::document(name) && !name.starts_with("public/") {
                if let Some(value) = text {
                    docs.insert(name.clone(), Arc::clone(value));
                } else {
                    docs.remove(name);
                }
            }
        }
        docs
    }

    pub fn lease(&self, input: &mut Value) -> Result<Slot<'_>> {
        let lower = self.lower.get_or_try_init(|| -> Result<_> {
            let dir = tempfile::Builder::new().prefix("lp-layer-").tempdir()?;
            crate::prepared::materialize(dir.path(), &self.files)?;
            let mut objects = Site::new();
            self.objects.include(&mut objects, "public/")?;
            crate::prepared::materialize(dir.path(), &objects)?;
            Ok(dir)
        })?;
        let slot = self
            .free
            .lock()
            .map_err(|_| anyhow::anyhow!("Vite slots unavailable"))?
            .pop();
        let dir = match slot {
            Some(dir) => dir,
            None => tempfile::Builder::new().prefix("lp-worker-").tempdir()?,
        };
        input["layer"] = serde_json::to_value(lower.path())?;
        input["slot"] = serde_json::to_value(dir.path())?;
        Ok(Slot {
            layers: self,
            dir: Some(dir),
        })
    }
}

pub struct Slot<'a> {
    layers: &'a Layers,
    dir: Option<TempDir>,
}
impl Slot<'_> {
    // Only recycle a fully shut down worker. A crash drops the entire slot.
    pub fn recycle(mut self) {
        if let Some(dir) = self.dir.take()
            && !dir.path().join("app").exists()
            && let Ok(mut free) = self.layers.free.lock()
        {
            free.push(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlay_tracks_add_edit_delete_and_reset() {
        let layer = Layers::new(
            Site::from([
                ("src/a.js".into(), "old".to_owned().into()),
                ("src/b.js".into(), "second".to_owned().into()),
            ]),
            Arc::default(),
        );
        let dirty = Overlay::from([
            ("src/a.js".into(), Some("new".to_owned().into())),
            ("src/b.js".into(), None),
            ("src/c.js".into(), Some("extra".to_owned().into())),
        ]);
        let clean = Overlay::new();
        let (changes, added) = delta(Some(&layer), &clean, &dirty);
        assert_eq!(
            changes,
            serde_json::json!({"src/a.js":"new","src/b.js":null,"src/c.js":"extra"})
        );
        assert_eq!(added, ["src/c.js"]);
        let (changes, added) = delta(Some(&layer), &dirty, &clean);
        assert_eq!(
            changes,
            serde_json::json!({"src/a.js":"old","src/b.js":"second","src/c.js":null})
        );
        assert_eq!(added, ["src/b.js"]);
        assert_eq!(delta(Some(&layer), &dirty, &dirty).0, serde_json::json!({}));
    }
}
