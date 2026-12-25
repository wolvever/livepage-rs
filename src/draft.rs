use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};

pub const MAX_BYTES: usize = 4 << 20;
pub const MAX_FILES: usize = 4096;

#[derive(Debug, Deserialize)]
pub struct Edit {
    pub base: u64,
    pub changes: BTreeMap<String, Option<Change>>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Change {
    Set(String),
    Append {
        append: String,
        #[serde(default)]
        tail: String,
    },
}

#[derive(Default, Debug, Serialize, Deserialize)]
struct File {
    text: String,
    tail: String,
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Draft {
    pub revision: u64,
    files: BTreeMap<String, File>,
    bytes: usize,
}

pub fn valid_name(path: &str) -> bool {
    path.len() <= 256
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
        && matches!(
            path.rsplit('.').next(),
            Some("tsx" | "jsx" | "js" | "ts" | "css" | "vue")
        )
}

impl Draft {
    // Validate the complete batch before changing any source. Tails never enter the append buffer.
    pub fn apply(&mut self, edit: &Edit) -> Result<()> {
        ensure!(edit.base == self.revision, "revision conflict");
        ensure!(!edit.changes.is_empty(), "empty edit");
        let (mut bytes, mut count) = (self.bytes, self.files.len());
        for (name, change) in &edit.changes {
            ensure!(valid_name(name), "invalid source path: {name}");
            let old = self.files.get(name);
            if let Some(f) = old {
                bytes -= f.text.len() + f.tail.len();
                count -= 1;
            }
            count += usize::from(change.is_some());
            bytes += match change {
                Some(Change::Set(text)) => text.len(),
                Some(Change::Append { append, tail }) => {
                    old.map_or(0, |f| f.text.len()) + append.len() + tail.len()
                }
                None => 0,
            };
        }
        ensure!(
            bytes <= MAX_BYTES && count <= MAX_FILES,
            "draft limit exceeded"
        );
        for (path, change) in &edit.changes {
            match change {
                None => {
                    self.files.remove(path);
                }
                Some(Change::Set(text)) => {
                    self.files.insert(
                        path.to_owned(),
                        File {
                            text: text.to_owned(),
                            tail: String::new(),
                        },
                    );
                }
                Some(Change::Append { append, tail }) => {
                    let file = self.files.entry(path.to_owned()).or_default();
                    file.text.push_str(append);
                    file.tail.clone_from(tail);
                }
            }
        }
        self.bytes = bytes;
        self.revision += 1;
        Ok(())
    }

    pub fn is_open(&self) -> bool {
        self.files.values().any(|f| !f.tail.is_empty())
    }

    pub fn text(&self, path: &str) -> Option<Cow<'_, str>> {
        let f = self.files.get(path)?;
        Some(if f.tail.is_empty() {
            Cow::Borrowed(&f.text)
        } else {
            Cow::Owned(format!("{}{}", f.text, f.tail))
        })
    }

    pub fn contains(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }
}
