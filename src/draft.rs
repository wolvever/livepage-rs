use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

pub const MAX_BYTES: usize = 4 << 20;
// A shared checkout can span several files. Keep individual edits and
// streaming tails within the same limit as direct filesystem reads.
pub const MAX_SOURCE_BYTES: usize = 16 << 20;
pub const MAX_FILES: usize = 4096;

#[derive(Debug, Deserialize)]
pub struct Edit {
    pub base: u64,
    pub changes: BTreeMap<String, Option<Change>>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Change {
    Set(String),
    Replace {
        find: String,
        replace: String,
    },
    Append {
        append: String,
        #[serde(default)]
        tail: String,
    },
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
struct File {
    text: Arc<String>,
    tail: String,
    #[cfg(not(target_arch = "wasm32"))]
    #[serde(skip)]
    hash: std::sync::OnceLock<Arc<str>>,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Draft {
    pub revision: u64,
    // A missing key inherits the template. A tombstone hides a template file.
    base: Arc<BTreeMap<String, Option<File>>>,
    files: BTreeMap<String, Option<File>>,
    count: usize,
    bytes: usize,
}

pub fn valid_path(path: &str) -> bool {
    path.len() <= 256
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
        })
}

pub fn valid_name(path: &str) -> bool {
    valid_path(path)
        && !path.contains('@')
        && !path.ends_with(".d.mts")
        && (matches!(
            path.rsplit('.').next(),
            Some("tsx" | "jsx" | "js" | "ts" | "css" | "vue" | "html" | "htm" | "svg" | "mjs")
        ) || path.starts_with("src/")
            && matches!(
                path.rsplit('.').next(),
                Some("json" | "md" | "txt" | "csv" | "less" | "scss" | "mts")
            ))
}

fn check_size(bytes: usize, count: usize) -> Result<()> {
    ensure!(
        bytes <= MAX_SOURCE_BYTES && count <= MAX_FILES,
        "draft limit exceeded"
    );
    Ok(())
}

impl Draft {
    /// Adopt decoded source buffers at revision zero without an intermediate edit.
    pub fn from_sources(sources: BTreeMap<String, Arc<String>>) -> Result<Self> {
        let count = sources.len();
        let bytes = sources.values().map(|text| text.len()).sum();
        check_size(bytes, count)?;
        let mut files = BTreeMap::new();
        for (path, text) in sources {
            ensure!(text.len() <= MAX_BYTES, "file limit exceeded");
            ensure!(valid_name(&path), "invalid source path: {path}");
            files.insert(
                path,
                Some(File {
                    text,
                    ..File::default()
                }),
            );
        }
        Ok(Self {
            files,
            count,
            bytes,
            ..Self::default()
        })
    }

    pub(crate) fn freeze(&mut self) -> Result<()> {
        ensure!(
            self.base.is_empty() && !self.is_open(),
            "expected a complete, standalone draft"
        );
        self.base = Arc::new(std::mem::take(&mut self.files));
        Ok(())
    }

    pub(crate) fn inherits(&self, path: &str) -> bool {
        !self.files.contains_key(path)
    }

    fn file(&self, path: &str) -> Option<&File> {
        self.files
            .get(path)
            .or_else(|| self.base.get(path))?
            .as_ref()
    }

    // Validate the complete batch before changing any source. Tails never enter the append buffer.
    pub fn apply(&mut self, edit: &Edit) -> Result<()> {
        ensure!(edit.base == self.revision, "revision conflict");
        ensure!(!edit.changes.is_empty(), "empty edit");
        let (mut bytes, mut count) = (self.bytes, self.count);
        let mut replacements = BTreeMap::new();
        for (name, change) in &edit.changes {
            ensure!(valid_name(name), "invalid source path: {name}");
            let old = self.file(name);
            if let Some(f) = old {
                bytes -= f.text.len() + f.tail.len();
                count -= 1;
            }
            count += usize::from(change.is_some());
            let size = match change {
                Some(Change::Set(text)) => text.len(),
                Some(Change::Replace { find, replace }) => {
                    let Some(file) = old else {
                        anyhow::bail!("unknown file: {name}")
                    };
                    ensure!(file.tail.is_empty(), "finish the open tail in {name} first");
                    ensure!(!find.is_empty(), "empty search text");
                    let Some(at) = file.text.find(find) else {
                        anyhow::bail!("no match in {name}")
                    };
                    ensure!(
                        file.text.rfind(find) == Some(at),
                        "ambiguous match in {name}"
                    );
                    replacements.insert(name, at);
                    file.text.len() - find.len() + replace.len()
                }
                Some(Change::Append { append, tail }) => {
                    old.map_or(0, |f| f.text.len()) + append.len() + tail.len()
                }
                None => 0,
            };
            ensure!(size <= MAX_BYTES, "file limit exceeded");
            bytes += size;
        }
        check_size(bytes, count)?;
        for (path, change) in &edit.changes {
            match change {
                None => {
                    if self.base.contains_key(path) {
                        self.files.insert(path.to_owned(), None);
                    } else {
                        self.files.remove(path);
                    }
                }
                Some(Change::Set(text)) => {
                    self.files.insert(
                        path.to_owned(),
                        Some(File {
                            text: Arc::new(text.to_owned()),
                            ..File::default()
                        }),
                    );
                }
                Some(Change::Replace { find, replace }) => {
                    let at = replacements[path];
                    Arc::make_mut(&mut self.local(path).text)
                        .replace_range(at..at + find.len(), replace);
                }
                Some(Change::Append { append, tail }) => {
                    let file = self.local(path);
                    if let Some(text) = Arc::get_mut(&mut file.text) {
                        text.push_str(append);
                    } else if !append.is_empty() {
                        // A fork needs one allocation. Cloning then growing doubles the buffer.
                        let mut text = String::with_capacity(file.text.len() + append.len());
                        text.push_str(&file.text);
                        text.push_str(append);
                        file.text = Arc::new(text);
                    }
                    file.tail.clone_from(tail);
                }
            }
        }
        self.bytes = bytes;
        self.count = count;
        self.revision += 1;
        Ok(())
    }

    fn local(&mut self, path: &str) -> &mut File {
        let file = self
            .files
            .entry(path.to_owned())
            .or_insert_with(|| self.base.get(path).cloned().flatten())
            .get_or_insert_default();
        #[cfg(not(target_arch = "wasm32"))]
        file.hash.take();
        file
    }

    // Shared, immutable template files pay for the digest only on the first read.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sha256(&self, path: &str) -> Option<&str> {
        use sha2::{Digest, Sha256};
        let f = self.file(path)?;
        Some(f.hash.get_or_init(|| {
            let mut hasher = Sha256::new();
            hasher.update(f.text.as_bytes());
            hasher.update(f.tail.as_bytes());
            let digits = b"0123456789abcdef";
            let mut hex = String::with_capacity(64);
            for byte in hasher.finalize() {
                hex.push(char::from(digits[usize::from(byte >> 4)]));
                hex.push(char::from(digits[usize::from(byte & 15)]));
            }
            hex.into()
        }))
    }

    pub fn is_open(&self) -> bool {
        self.files.values().flatten().any(|f| !f.tail.is_empty())
    }

    pub fn text(&self, path: &str) -> Option<Cow<'_, str>> {
        let f = self.file(path)?;
        Some(if f.tail.is_empty() {
            Cow::Borrowed(&f.text)
        } else {
            Cow::Owned(format!("{}{}", f.text, f.tail))
        })
    }

    pub fn shared_text(&self, path: &str) -> Option<Arc<String>> {
        let f = self.file(path)?;
        Some(if f.tail.is_empty() {
            Arc::clone(&f.text)
        } else {
            Arc::new(format!("{}{}", f.text, f.tail))
        })
    }

    // Include tombstones. Enumerating the inherited template on each save
    // would make a one-file edit proportional to the checkout size.
    pub fn local_names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    pub fn template_text(&self, path: &str) -> Option<&str> {
        Some(self.base.get(path)?.as_ref()?.text.as_str())
    }

    pub fn contains(&self, path: &str) -> bool {
        self.file(path).is_some()
    }
    pub fn under<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> {
        let range = (
            std::ops::Bound::Included(prefix),
            std::ops::Bound::Unbounded,
        );
        self.base
            .range::<str, _>(range)
            .take_while(move |(k, _)| k.starts_with(prefix))
            .filter(|(k, _)| self.inherits(k))
            .chain(
                self.files
                    .range::<str, _>(range)
                    .take_while(move |(k, _)| k.starts_with(prefix)),
            )
            .filter_map(|(k, v)| v.as_ref().map(|_| k.as_str()))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.base
            .keys()
            .filter(|k| self.inherits(k))
            .chain(self.files.iter().filter_map(|(k, v)| v.as_ref().map(|_| k)))
            .map(String::as_str)
    }
}
