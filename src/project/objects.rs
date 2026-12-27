// Only public binary assets can be fetched late. Application modules, build
// inputs and the index stay in the authenticated snapshot.
use super::*;
use anyhow::Context;
use axum::body::Bytes;
use base64::{Engine, engine::general_purpose::STANDARD};
use once_cell::sync::OnceCell;
use std::io::{Read, Write};

pub type Index = BTreeMap<String, (String, u64)>;

pub fn split(inputs: &mut Site, assets: &mut Site) -> Result<Index> {
    let mut objects = Index::new();
    let Some(dir) = env::var_os("LIVEPAGE_OBJECTS").map(PathBuf::from) else {
        return Ok(objects);
    };
    fs::create_dir_all(&dir)?;
    for (name, data) in assets.iter() {
        let source = format!("public/{name}");
        if data.len() < 256 * 1024
            || crate::assets::mime(name).is_none()
            || inputs.get(&source) != Some(data)
            || inputs.contains_key(name)
        {
            continue;
        }
        let raw = STANDARD.decode(data.as_bytes())?;
        let id = blake3::hash(&raw).to_string();
        let path = dir.join(&id);
        if !path.try_exists()? {
            let mut file = tempfile::NamedTempFile::new_in(&dir)?;
            file.write_all(&raw)?;
            file.as_file().sync_all()?;
            if let Err(e) = file.persist_noclobber(&path)
                && e.error.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(e.into());
            }
        }
        ensure!(
            read(&path, &id, u64::try_from(raw.len())?)? == raw,
            "object mismatch"
        );
        objects.insert(name.clone(), (id, u64::try_from(raw.len())?));
        inputs.remove(&source);
    }
    assets.retain(|name, _| !objects.contains_key(name));
    Ok(objects)
}

fn read(path: &Path, id: &str, len: u64) -> Result<Bytes> {
    ensure!(path.symlink_metadata()?.is_file(), "invalid object");
    let mut raw = Vec::new();
    fs::File::open(path)?.take(len + 1).read_to_end(&mut raw)?;
    ensure!(
        u64::try_from(raw.len())? == len && blake3::hash(&raw).to_hex().as_str() == id,
        "damaged public object"
    );
    Ok(raw.into())
}

#[derive(Default)]
pub struct Objects {
    dir: PathBuf,
    index: Index,
    cache: BTreeMap<String, OnceCell<Bytes>>,
}

impl Objects {
    pub fn new(index: Index) -> Result<Self> {
        if index.is_empty() {
            return Ok(Self::default());
        }
        let dir = env::var_os("LIVEPAGE_OBJECTS")
            .context("snapshot requires LIVEPAGE_OBJECTS")?
            .into();
        let mut total = 0u64;
        let mut cache = BTreeMap::new();
        for (name, (id, len)) in &index {
            total = total.saturating_add(*len);
            ensure!(
                total <= 64 << 20
                    && livepage_rs::valid_path(name)
                    && crate::assets::mime(name).is_some()
                    && blake3::Hash::from_hex(id).is_ok(),
                "invalid public object"
            );
            cache.entry(id.clone()).or_insert_with(OnceCell::new);
        }
        Ok(Self { dir, index, cache })
    }
    pub fn contains(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }
    pub fn get(&self, name: &str) -> Result<Bytes> {
        let (id, len) = self.index.get(name).context("unknown public asset")?;
        let value = self.cache[id].get_or_try_init(|| read(&self.dir.join(id), id, *len))?;
        ensure!(u64::try_from(value.len())? == *len, "object size mismatch");
        Ok(value.clone())
    }
    pub fn include(&self, files: &mut Site, prefix: &str) -> Result<()> {
        for name in self.index.keys() {
            files.insert(
                format!("{prefix}{name}"),
                Arc::new(STANDARD.encode(self.get(name)?)),
            );
        }
        Ok(())
    }
}
