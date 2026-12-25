use anyhow::Result;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
    sync::Arc,
};
use zip::{ZipWriter, write::SimpleFileOptions};

pub struct Release {
    pub files: BTreeMap<&'static str, Arc<String>>,
}

impl Release {
    pub fn manifest(&self) -> Value {
        let files:BTreeMap<_,_> = self.files.iter().map(|(name,data)| {
            (*name, json!({"bytes":data.len(),"hash":blake3::hash(data.as_bytes()).to_hex().as_str()}))
        }).collect();
        json!(files)
    }

    pub fn archive(&self) -> Result<Vec<u8>> {
        let capacity: usize = self.files.values().map(|v| v.len() + 256).sum();
        let mut writer = ZipWriter::new(Cursor::new(Vec::with_capacity(capacity)));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, content) in &self.files {
            writer.start_file(name, options)?;
            writer.write_all(content.as_bytes())?;
        }
        Ok(writer.finish()?.into_inner())
    }
}
