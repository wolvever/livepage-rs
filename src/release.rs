use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
    sync::Arc,
};
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Serialize)]
struct Asset {
    #[serde(skip)]
    data: Arc<String>,
    bytes: usize,
    hash: String,
}

pub struct Release {
    files: BTreeMap<&'static str, Asset>,
}

impl Release {
    pub fn new(files: BTreeMap<&'static str, Arc<String>>, previous: Option<&Self>) -> Self {
        let files = files
            .into_iter()
            .map(|(name, data)| {
                // Vendor and CSS can be much larger than the changed app module.
                let old = previous
                    .and_then(|release| release.files.get(name))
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

    pub fn manifest(&self) -> Value {
        json!(self.files)
    }

    pub fn delta(&self, known: &BTreeMap<String, String>) -> BTreeMap<&'static str, &str> {
        self.files
            .iter()
            .filter(|(name, asset)| known.get(**name) != Some(&asset.hash))
            .map(|(name, asset)| (*name, asset.data.as_str()))
            .collect()
    }

    // Never retain a second copy of large npm bundles inside a cached ZIP.
    pub fn archive(&self) -> Result<Vec<u8>> {
        let capacity: usize = self.files.values().map(|v| v.bytes + 256).sum();
        let mut writer = ZipWriter::new(Cursor::new(Vec::with_capacity(capacity)));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, asset) in &self.files {
            writer.start_file(name, options)?;
            writer.write_all(asset.data.as_bytes())?;
        }
        Ok(writer.finish()?.into_inner())
    }
}
