// Prepared checkouts still enumerate the live tree. Only regular files whose
// identity and timestamps match can skip open/read. A miss is local to one file.
use crate::{cache::Usage, project::Site};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::Path, sync::Arc};

#[derive(Default, Serialize, Deserialize)]
pub struct Manifest {
    stamps: BTreeMap<String, [u64; 7]>,
    contents: Site,
    #[serde(skip)]
    learning: bool,
    #[serde(skip)]
    changed: bool,
}

impl Manifest {
    pub fn open(root: &Path, usage: Option<&Usage>) -> Self {
        fn read(root: &Path) -> Option<Manifest> {
            let dir = root.join(".livepage-cache");
            let path = dir.join(".sources");
            let meta = path.symlink_metadata().ok()?;
            if dir.is_symlink() || !meta.is_file() || meta.len() > 80 << 20 {
                return None;
            }
            let bytes = fs::read(path).ok()?;
            let (sum, data) = bytes.split_at_checked(32)?;
            if sum != blake3::hash(data).as_bytes() {
                return None;
            }
            serde_json::from_slice(data).ok()
        }
        let mut cache = if usage == Some(&Usage::Refresh) {
            None
        } else {
            read(root)
        }
        .unwrap_or_default();
        cache.learning = usage.is_some();
        cache
    }

    pub fn get(
        &mut self,
        key: &str,
        meta: &fs::Metadata,
        load: impl FnOnce() -> std::io::Result<String>,
    ) -> Result<Arc<String>> {
        if let Some(stamp) = stamp(meta) {
            if self.stamps.get(key) == Some(&stamp)
                && let Some(data) = self.contents.get(key)
            {
                return Ok(Arc::clone(data));
            }
            if self.learning {
                let data = Arc::new(load()?);
                self.stamps.insert(key.into(), stamp);
                self.contents.insert(key.into(), Arc::clone(&data));
                self.changed = true;
                return Ok(data);
            }
        }
        Ok(Arc::new(load()?))
    }

    pub fn save(mut self, root: &Path, files: &Site) -> Result<()> {
        if !self.learning {
            return Ok(());
        }
        let old = self.stamps.len();
        self.stamps.retain(|key, _| files.contains_key(key));
        if !self.changed && old == self.stamps.len() {
            return Ok(());
        }
        self.contents.retain(|key, _| self.stamps.contains_key(key));
        let dir = root.join(".livepage-cache");
        ensure!(!dir.is_symlink(), "symlinked template cache");
        fs::create_dir_all(&dir)?;
        let bytes = serde_json::to_vec(&self)?;
        if bytes.len() <= 80 << 20 {
            let mut out = tempfile::NamedTempFile::new_in(&dir)?;
            out.write_all(blake3::hash(&bytes).as_bytes())?;
            out.write_all(&bytes)?;
            out.persist(dir.join(".sources"))?;
        }
        Ok(())
    }
}

fn stamp(meta: &fs::Metadata) -> Option<[u64; 7]> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some([
            meta.dev(),
            meta.ino(),
            meta.len(),
            meta.mtime().cast_unsigned(),
            meta.mtime_nsec().cast_unsigned(),
            meta.ctime().cast_unsigned(),
            meta.ctime_nsec().cast_unsigned(),
        ])
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}
