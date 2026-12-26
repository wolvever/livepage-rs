use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
    sync::Arc,
};
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Serialize)]
struct Asset {
    #[serde(skip)]
    data: Arc<String>,
    bytes: usize,
    hash: String,
}

#[derive(Clone)]
pub struct Release {
    files: BTreeMap<String, Asset>,
}

impl Release {
    pub fn new(files: BTreeMap<String, Arc<String>>, previous: Option<&Self>) -> Self {
        let files = files
            .into_iter()
            .map(|(name, data)| {
                // Vendor and CSS can be much larger than the changed app module.
                let old = previous
                    .and_then(|release| release.files.get(&name))
                    .filter(|item| Arc::ptr_eq(&item.data, &data));
                let hash = old.map_or_else(
                    || blake3::hash(data.as_bytes()).to_hex().to_string(),
                    |item| item.hash.to_owned(),
                );
                (
                    name,
                    Asset {
                        bytes: data.len(),
                        hash,
                        data,
                    },
                )
            })
            .collect();
        Self { files }
    }

    pub fn site(files: &crate::project::Site) -> Result<Self> {
        let mut release = Self {
            files: BTreeMap::new(),
        };
        release.add_assets(files)?;
        Ok(release)
    }

    pub fn add_assets(&mut self, assets: &crate::project::Site) -> Result<()> {
        for (name, data) in assets {
            let raw = crate::assets::bytes(name, data)?;
            self.files.entry(name.clone()).or_insert_with(|| Asset {
                data: Arc::clone(data),
                hash: blake3::hash(&raw).to_hex().to_string(),
                bytes: raw.len(),
            });
        }
        Ok(())
    }
    pub fn shared_files(&self) -> crate::project::Site {
        self.files
            .iter()
            .map(|(k, v)| (k.clone(), Arc::clone(&v.data)))
            .collect()
    }
    pub fn hash(&self, name: &str) -> Result<&str> {
        self.files
            .get(name)
            .map(|v| v.hash.as_str())
            .ok_or_else(|| anyhow::anyhow!("missing asset {name}"))
    }

    pub fn asset(&self, name: &str) -> Option<&Arc<String>> {
        self.files.get(name).map(|asset| &asset.data)
    }

    pub fn manifest(&self) -> Value {
        json!(self.files)
    }

    pub fn delta(&self, known: &BTreeMap<String, String>) -> BTreeMap<&str, &str> {
        self.files
            .iter()
            .filter(|(name, asset)| known.get(*name) != Some(&asset.hash))
            .map(|(name, asset)| (name.as_str(), asset.data.as_str()))
            .collect()
    }

    // Never retain a second copy of large npm bundles inside a cached ZIP.
    pub fn archive(&self) -> Result<Vec<u8>> {
        Self::zip(&self.shared_files())
    }
    pub fn zip(files: &crate::project::Site) -> Result<Vec<u8>> {
        let capacity: usize = files.values().map(|v| v.len() + 256).sum();
        let mut writer = ZipWriter::new(Cursor::new(Vec::with_capacity(capacity)));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, asset) in files {
            writer.start_file(name, options)?;
            writer.write_all(&crate::assets::bytes(name, asset)?)?;
        }
        Ok(writer.finish()?.into_inner())
    }
}

use crate::store::{Database, lock};
use rusqlite::{OptionalExtension, params};
type Index = BTreeMap<String, String>;

impl Release {
    pub fn write(&self, out: &std::path::Path) -> Result<()> {
        std::fs::create_dir_all(out)?;
        anyhow::ensure!(
            std::fs::read_dir(out)?.next().is_none(),
            "choose an empty output directory"
        );
        for (name, content) in self.files() {
            let path = out.join(name);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, crate::assets::bytes(name, content)?)?;
        }
        Ok(())
    }

    pub fn files(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files
            .iter()
            .map(|(name, file)| (name.as_str(), file.data.as_str()))
    }

    pub fn pin(&self, db: &Database, id: &str, rev: u64, mode: &str) -> Result<()> {
        let index: Index = self
            .files
            .iter()
            .map(|(k, v)| (k.clone(), v.hash.clone()))
            .collect();
        let manifest = serde_json::to_string(&index)?;
        let mut conn = lock(db)?;
        let tx = conn.transaction()?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO pins VALUES(?,?,?,?)",
            params![id, rev, mode, manifest],
        )?;
        if inserted == 1 {
            let mut insert = tx.prepare_cached("INSERT OR IGNORE INTO assets VALUES(?,?)")?;
            for asset in self.files.values() {
                insert.execute(params![asset.hash, asset.data.as_str()])?;
            }
        } else {
            let existing: String = tx.query_row(
                "SELECT manifest FROM pins WHERE id=? AND rev=? AND mode=?",
                params![id, rev, mode],
                |r| r.get(0),
            )?;
            anyhow::ensure!(
                existing == manifest,
                "revision already pinned with different content"
            );
        }
        tx.commit()?;
        Ok(())
    }

    pub fn index(db: &Database, id: &str, rev: u64, mode: &str) -> Result<Index> {
        let manifest: String = lock(db)?
            .query_row(
                "SELECT manifest FROM pins WHERE id=? AND rev=? AND mode=?",
                params![id, rev, mode],
                |r| r.get(0),
            )
            .map_err(|_| anyhow::anyhow!("unknown build ID"))?;
        Ok(serde_json::from_str(&manifest)?)
    }

    pub fn pinned(
        db: &Database,
        id: &str,
        rev: u64,
        mode: &str,
        only: Option<&str>,
    ) -> Result<Option<Self>> {
        let conn = lock(db)?;
        let manifest: Option<String> = conn
            .query_row(
                "SELECT manifest FROM pins WHERE id=? AND rev=? AND mode=?",
                params![id, rev, mode],
                |r| r.get(0),
            )
            .optional()?;
        let Some(manifest) = manifest else {
            return Ok(None);
        };
        let mut files = BTreeMap::new();
        for (name, hash) in serde_json::from_str::<Index>(&manifest)? {
            if only.is_some_and(|requested| name != requested) {
                continue;
            }
            let data: String =
                conn.query_row("SELECT content FROM assets WHERE hash=?", [&hash], |r| {
                    r.get(0)
                })?;
            files.insert(
                name,
                Asset {
                    bytes: data.len(),
                    hash,
                    data: Arc::new(data),
                },
            );
        }
        Ok(Some(Self { files }))
    }
}
