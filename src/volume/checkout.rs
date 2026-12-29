// Prepared checkouts still enumerate the live tree. Only regular files whose
// identity and timestamps match can skip open/read. A miss is local to one file.
use crate::volume as fs;
use crate::{cache::Usage, project::Site};
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, sync::Arc};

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
    loads: usize,
    reused: usize,
    reads: usize,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Checkout {
    stamps: BTreeMap<String, [u64; 7]>,
    contents: Site,
    #[serde(skip)]
    changed: bool,
    #[serde(skip)]
    scan: Scan,
}

impl Checkout {
    pub fn open(dir: &Path, usage: Option<&Usage>) -> Self {
        fn read(dir: &Path) -> Option<Checkout> {
            let path = dir.join(".sources");
            let bytes = fs::cache_bytes(&path, 80 << 20)?;
            let (sum, data) = bytes.split_at_checked(32)?;
            if sum != blake3::hash(data).as_bytes() {
                return None;
            }
            postcard::from_bytes(data).ok()
        }
        if usage == Some(&Usage::Refresh) {
            None
        } else {
            read(dir)
        }
        .unwrap_or_default()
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
            .or_insert_with(|| fs::is_dir(root.join(".livepage/outputs")));
        exists && crate::bundle::is_output(root, path)
    }

    pub fn profile(&self) {
        if std::env::var_os("LIVEPAGE_PROFILE").as_deref() == Some("1".as_ref()) {
            eprintln!(
                "livepage checkout read={} reused={}",
                self.scan.loads, self.scan.reused
            );
            eprintln!(
                "livepage directories read={} reused={}",
                self.scan.reads, self.scan.hits
            );
        }
    }

    pub fn read(&mut self, path: &Path, key: &str, meta: &fs::Metadata) -> Result<Arc<String>> {
        let stamp = stamp(meta);
        if let Some(id) = stamp
            && self.stamps.get(key) == Some(&id)
            && let Some(data) = self.contents.get(key)
        {
            self.scan.reused += 1;
            return Ok(Arc::clone(data));
        }
        self.scan.loads += 1;
        let data = Arc::new(if crate::assets::mime(key).is_some() {
            STANDARD.encode(fs::read(path)?)
        } else {
            fs::read_to_string(path)?
        });
        if let Some(id) = stamp {
            self.stamps.insert(key.into(), id);
            self.contents.insert(key.into(), Arc::clone(&data));
            self.changed = true;
        }
        Ok(data)
    }

    pub fn save(mut self, dir: &Path, contains: impl Fn(&str) -> bool) -> Result<bool> {
        let old = self.stamps.len();
        self.stamps.retain(|key, _| contains(key));
        if !self.changed && old == self.stamps.len() {
            return Ok(old > 0);
        }
        self.contents.retain(|key, _| self.stamps.contains_key(key));
        fs::create_dir_all(dir)?;
        let bytes = postcard::to_stdvec(&self)?;
        if bytes.len() <= 80 << 20 {
            fs::publish(
                &dir.join(".sources"),
                &[blake3::hash(&bytes).as_bytes(), &bytes],
                fs::Publish::Cache,
            )?;
        }
        Ok(false)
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
