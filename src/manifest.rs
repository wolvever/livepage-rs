// Prepared checkouts still enumerate the live tree. Only regular files whose
// identity and timestamps match can skip open/read. A miss is local to one file.
use crate::{cache::Usage, project::Site};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::Path, sync::Arc};

type Entry = (std::ffi::OsString, fs::FileType);
type Listing = Box<dyn Iterator<Item = std::io::Result<Entry>>>;

// Source, input and asset discovery overlap. Retain names and types only
// for this scan, without keeping a descriptor open for each directory.
#[derive(Default)]
struct Scan {
    directories: BTreeMap<std::path::PathBuf, Arc<Vec<Entry>>>,
    outputs: BTreeMap<std::path::PathBuf, bool>,
    count: usize,
    hits: usize,
    reads: usize,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Manifest {
    stamps: BTreeMap<String, [u64; 7]>,
    contents: Site,
    #[serde(skip)]
    learning: bool,
    #[serde(skip)]
    changed: bool,
    #[serde(skip)]
    scan: Scan,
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

    pub fn entries(&mut self, dir: &Path) -> std::io::Result<Listing> {
        let scan = &mut self.scan;
        let items = if let Some(items) = scan.directories.get(dir) {
            scan.hits += 1;
            Arc::clone(items)
        } else {
            scan.reads += 1;
            let mut stream = fs::read_dir(dir)?.map(|item| {
                let item = item?;
                Ok((item.file_name(), item.file_type()?))
            });
            let budget = 32768usize.saturating_sub(scan.count);
            if budget == 0 {
                return Ok(Box::new(stream));
            }
            let entries = stream
                .by_ref()
                .take(budget)
                .collect::<std::io::Result<Vec<_>>>()?;
            if entries.len() == budget {
                return Ok(Box::new(entries.into_iter().map(Ok).chain(stream)));
            }
            scan.count += entries.len() + 1;
            let items = Arc::new(entries);
            scan.directories.insert(dir.to_owned(), Arc::clone(&items));
            items
        };
        Ok(Box::new(
            (0..items.len()).map(move |i| Ok(items[i].clone())),
        ))
    }

    pub fn is_output(&mut self, root: &Path, path: &Path) -> bool {
        // An absent output registry is common on a read-only template.
        // Check once per root instead of probing a marker for every folder.
        let exists = *self
            .scan
            .outputs
            .entry(root.to_owned())
            .or_insert_with(|| root.join(".livepage/outputs").is_dir());
        exists && crate::bundle::is_output(root, path)
    }

    pub fn profile(&self) {
        if std::env::var_os("LIVEPAGE_PROFILE").as_deref() == Some("1".as_ref()) {
            eprintln!(
                "livepage directories read={} reused={}",
                self.scan.reads, self.scan.hits
            );
        }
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
