// The checkout stays on the builder. Transfer a single immutable object to
// a pod that already has the matching dependency image on local storage.
use super::*;
use anyhow::Context;
use std::io::Read;

const LIMIT: u64 = 192 << 20;

#[derive(serde::Serialize, serde::Deserialize)]
struct Pack {
    context: String,
    entry: String,
    sources: Site,
    inputs: Arc<Site>,
    assets: Arc<Site>,
    page: Site,
    #[serde(default)]
    objects: objects::Index,
}

fn context(root: &Path) -> Result<String> {
    let mut hash = blake3::Hasher::new();
    hash.update(b"livepage-vite-pack-v1");
    hash.update(include_bytes!("../../scripts/site.mjs"));
    hash.update(include_bytes!("../../scripts/bindings.mjs"));
    hash.update(include_bytes!("../../scripts/vite-api.mjs"));
    hash.update(include_bytes!("../../scripts/snapshot.mjs"));
    hash.update(
        &fs::read(root.join("node_modules/vite/package.json"))
            .context("cache requires local Vite dependencies")?,
    );
    hash.update(&serde_json::to_vec(&(
        env::var("NODE_ENV").ok(),
        environment(),
    ))?);
    Ok(hash.finalize().to_string())
}

fn read(input: impl Read, pin: Option<blake3::Hash>) -> Result<([u8; 32], Vec<u8>)> {
    read_sized(input, pin, 0)
}

fn read_sized(
    mut input: impl Read,
    pin: Option<blake3::Hash>,
    capacity: usize,
) -> Result<([u8; 32], Vec<u8>)> {
    let mut expected = [0; 32];
    input.read_exact(&mut expected).context("short cache")?;
    if let Some(pin) = pin {
        ensure!(pin.as_bytes() == &expected, "unexpected cache digest");
    }
    let mut bytes = Vec::with_capacity(capacity);
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        u64::try_from(bytes.len())? <= LIMIT && blake3::hash(&bytes).as_bytes() == &expected,
        "damaged or oversized cache"
    );
    Ok((expected, bytes))
}

// The digest covers the format tag, decoded length and compressed payload.
// Postcard uses field order. Bump the tag if the schema changes.
const FORMAT: &[u8] = b"LP2\0";

fn encode_pack(pack: &Pack) -> Result<Vec<u8>> {
    let data = postcard::to_stdvec(pack)?;
    ensure!(u64::try_from(data.len())? <= LIMIT, "cache exceeds 192 MiB");
    let mut bytes = lz4_flex::compress_prepend_size(&data);
    bytes.splice(..0, FORMAT.iter().copied());
    Ok(bytes)
}

fn parse(bytes: &[u8]) -> Result<Pack> {
    let Some(block) = bytes.strip_prefix(FORMAT) else {
        return serde_json::from_slice(bytes).context("invalid cache");
    };
    let (size, input) = lz4_flex::block::uncompressed_size(block)?;
    ensure!(u64::try_from(size)? <= LIMIT, "cache exceeds 192 MiB");
    let data = lz4_flex::decompress(input, size).context("invalid cache")?;
    ensure!(data.len() == size, "invalid cache size");
    let (pack, tail) = postcard::take_from_bytes(&data).context("invalid cache")?;
    ensure!(tail.is_empty(), "trailing cache data");
    Ok(pack)
}

fn pin() -> Result<Option<blake3::Hash>> {
    env::var("LIVEPAGE_CACHE_DIGEST")
        .ok()
        .map(blake3::Hash::from_hex)
        .transpose()
        .context("invalid LIVEPAGE_CACHE_DIGEST")
}

fn cached(dir: &Path, digest: blake3::Hash) -> Option<Vec<u8>> {
    let local = dir.join(format!("{digest}.lp"));
    if fs::is_symlink(dir) {
        return None;
    }
    let meta = fs::symlink_metadata(&local).ok()?;
    let len = meta.len().checked_sub(32)?;
    if !meta.is_file() || len > LIMIT {
        return None;
    }
    // Leave room for the EOF probe without another growth allocation.
    let capacity = usize::try_from(len + 1).ok()?;
    Some(
        read_sized(fs::open(&local).ok()?, Some(digest), capacity)
            .ok()?
            .1,
    )
}

fn store(dir: &Path, digest: blake3::Hash, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(dir)?;
    ensure!(!fs::is_symlink(dir), "symlinked cache directory");
    fs::publish(
        &dir.join(format!("{digest}.lp")),
        &[digest.as_bytes(), bytes],
        fs::Publish::Cache,
    )?;
    Ok(())
}

// CLI only. The configured storage client owns authentication and endpoints.
// Never pass object names to a shell or mix progress output into CLI JSON.
fn download(path: &str, target: &Path) -> Result<()> {
    use std::process::{Command, Stdio};
    let (client, scheme, key) = if let Some(key) = path.strip_prefix("s3://") {
        ("aws", "s3", key)
    } else if let Some(key) = path.strip_prefix("bos:/") {
        ("bcecmd", "bos", key.strip_prefix('/').unwrap_or(key))
    } else {
        anyhow::bail!("use s3://bucket/key, bos://bucket/key or a mounted file");
    };
    ensure!(
        key.contains('/')
            && !key.contains(['*', '?', '#', '\\', '\n', '\r'])
            && key.split('/').all(|s| !matches!(s, "" | "." | "..")),
        "expected one bucket and cache object"
    );
    let address = if scheme == "bos" {
        format!("bos:/{key}")
    } else {
        path.to_owned()
    };
    let status = Command::new(client)
        .args([scheme, "cp", &address])
        .arg(target)
        .env_remove("LIVEPAGE_TOKEN")
        .env_remove("LIVEPAGE_URL")
        .stdin(Stdio::null())
        .stdout(Stdio::from(std::io::stderr()))
        .status()
        .with_context(|| format!("start {client} to download the cache"))?;
    ensure!(status.success(), "{client} could not download the cache");
    Ok(())
}

fn fetch(path: &str, pin: Option<blake3::Hash>) -> Result<([u8; 32], Vec<u8>)> {
    if path == "-" {
        return read(std::io::stdin().lock(), pin);
    }
    if path.contains("://") || path.starts_with("bos:/") {
        let temp = tempfile::tempdir()?;
        let target = temp.path().join("download.lp");
        download(path, &target)?;
        return read(fs::open(&target)?, pin);
    }
    read(
        fs::open(Path::new(path)).with_context(|| format!("open cache {path}"))?,
        pin,
    )
}

fn load(path: &str) -> Result<([u8; 32], Vec<u8>)> {
    let pin = pin()?;
    let Some((digest, dir)) =
        pin.zip(env::var_os("LIVEPAGE_CACHE_DIR").filter(|p| path != "-" && !p.is_empty()))
    else {
        return fetch(path, pin);
    };
    let dir = PathBuf::from(dir);
    if let Some(bytes) = cached(&dir, digest) {
        return Ok((*digest.as_bytes(), bytes));
    }
    let (expected, bytes) = fetch(path, pin)?;
    if let Err(error) = store(&dir, digest, &bytes) {
        eprintln!("cache write: {error}");
    }
    Ok((expected, bytes))
}

enum CacheResult {
    Created,
    Reused,
}

impl CacheResult {
    fn report(self, dir: &Path, digest: blake3::Hash, size: usize) -> serde_json::Value {
        json!({"path":dir.join(format!("{digest}.lp")), "digest":digest.to_string(),
               "bytes":size + 32, "hit":matches!(self,Self::Reused)})
    }
}

fn install(dir: &Path, digest: blake3::Hash, bytes: &[u8]) -> Result<serde_json::Value> {
    let state = if cached(dir, digest).is_some() {
        CacheResult::Reused
    } else {
        store(dir, digest, bytes)?;
        CacheResult::Created
    };
    Ok(state.report(dir, digest, bytes.len()))
}

fn reference(index: &Path) -> Option<blake3::Hash> {
    let meta = fs::symlink_metadata(index).ok()?;
    if !meta.is_file() || meta.len() != 32 {
        return None;
    }
    Some(blake3::Hash::from_bytes(
        fs::read(index).ok()?.try_into().ok()?,
    ))
}

impl Project {
    // Both the editable checkout and the pinned runtime consume the same file.
    pub fn cached_page(root: &Path, dir: &Path, files: &Site) -> Option<([u8; 32], Site)> {
        let id = crate::prepared::key(root, files)?;
        let digest = reference(&dir.join(format!(".{id}.ref")))?;
        let pack = parse(&cached(dir, digest)?).ok()?;
        (pack.context == context(root).ok()?).then_some((*digest.as_bytes(), pack.page))
    }

    pub fn cache_checkout(
        &self,
        dir: &Path,
        usage: Usage,
        layer: Option<&Path>,
    ) -> Result<serde_json::Value> {
        let files = self.checkout();
        let id = crate::prepared::key(&self.root, &files)
            .context("cache requires installed dependencies and an app lockfile")?;
        let index = dir.join(format!(".{id}.ref"));
        if let Some(path) = layer {
            crate::prepared::write_layer(path, &files)?;
        }
        if usage == Usage::Reuse
            && env::var_os("LIVEPAGE_OBJECTS").is_none()
            && let Some(digest) = reference(&index)
            && let Some(bytes) = cached(dir, digest)
        {
            let mut result = CacheResult::Reused.report(dir, digest, bytes.len());
            result["vendor"] = json!("vite");
            return Ok(result);
        }
        if usage == Usage::Refresh && fs::try_exists(&dir.join("vite-release"))? {
            fs::remove_file(dir.join("vite-release"))?;
        }
        let page = self.vite("/site/", ViteConfig::Prepared)?;
        let context = context(&self.root)?;
        let mut inputs = Arc::clone(&self.inputs);
        let mut assets = Arc::clone(&self.assets);
        let objects = objects::split(Arc::make_mut(&mut inputs), Arc::make_mut(&mut assets))?;
        let object_count = objects.len();
        let bytes = encode_pack(&Pack {
            context,
            entry: self.graph.entry.clone(),
            sources: self.sources(),
            inputs,
            assets,
            objects,
            page,
        })?;
        ensure!(
            u64::try_from(bytes.len())? <= LIMIT,
            "cache exceeds 192 MiB"
        );
        let digest = blake3::hash(&bytes);
        let mut result = install(dir, digest, &bytes)?;
        result["vendor"] = json!("vite");
        if object_count > 0 {
            result["objects"] = json!(object_count);
        }
        fs::publish(&index, &[digest.as_bytes()], fs::Publish::Cache)?;
        Ok(result)
    }

    pub fn import_cache(root: PathBuf, dir: &Path, path: &str) -> Result<serde_json::Value> {
        let pin = pin()?;
        let hit = pin
            .filter(|_| path != "-")
            .and_then(|digest| cached(dir, digest).map(|bytes| (digest, bytes)));
        let (digest, bytes, state) = if let Some((digest, bytes)) = hit {
            (digest, bytes, CacheResult::Reused)
        } else {
            let (expected, bytes) = fetch(path, pin)?;
            (
                blake3::Hash::from_bytes(expected),
                bytes,
                CacheResult::Created,
            )
        };
        let project = Self::decode(root, *digest.as_bytes(), parse(&bytes)?)?;
        let result = match state {
            CacheResult::Reused => state.report(dir, digest, bytes.len()),
            CacheResult::Created => install(dir, digest, &bytes)?,
        };
        // Key the reference by the downloaded sources. The dev server keys
        // its lookup by the actual checkout, so local edits always win.
        if let Some(id) = crate::prepared::key(&project.root, &project.checkout()) {
            let index = dir.join(format!(".{id}.ref"));
            if reference(&index) != Some(digest) {
                fs::publish(&index, &[digest.as_bytes()], fs::Publish::Cache)?;
            }
        }
        Ok(result)
    }

    pub fn unpack(root: PathBuf, path: &str) -> Result<Self> {
        let mut profile = crate::profile::Startup::start();
        let (expected, bytes) = load(path)?;
        profile.mark("cache-read");
        let pack = parse(&bytes)?;
        drop(bytes);
        profile.mark("cache-parse");
        let project = Self::decode(root, expected, pack)?.freeze_vite()?;
        profile.mark("cache-graph");
        Ok(project)
    }

    fn decode(root: PathBuf, expected: [u8; 32], pack: Pack) -> Result<Self> {
        ensure!(
            pack.context == context(&root)?,
            "cache environment or Vite version changed"
        );
        ensure!(
            valid_name(&pack.entry)
                && pack.sources.contains_key(&pack.entry)
                && pack.page.contains_key("index.html")
                && pack.page.keys().all(|k| livepage_rs::valid_path(k))
                && pack
                    .inputs
                    .keys()
                    .chain(pack.assets.keys())
                    .all(|k| !k.contains(['\\', '\0', ':'])
                        && k.split('/')
                            .all(|p| !p.is_empty() && !p.starts_with('.') && p != "node_modules")),
            "invalid cache path"
        );
        for lock in [
            "package-lock.json",
            "pnpm-lock.yaml",
            "bun.lock",
            "yarn.lock",
        ] {
            if let Some(data) = pack.inputs.get(lock) {
                match fs::read(root.join(lock)) {
                    Ok(bytes) => ensure!(bytes == data.as_bytes(), "cache lockfile mismatch"),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        let mut graph = Graph::new(pack.entry);
        graph.draft = livepage_rs::Draft::from_sources(pack.sources)?;
        let mut project = Self::from_parts(root, graph, pack.inputs, pack.assets);
        project.objects = Arc::new(objects::Objects::new(pack.objects)?);
        project.cache_digest = Some(expected);
        project.site(Backend::Prepared(Arc::new(pack.page)))?;
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_codec() -> Result<()> {
        let legacy = br#"{"context":"env","entry":"app.ts","sources":{"app.ts":"const x = 42"},"inputs":{},"assets":{},"page":{"index.html":"Hello"}}"#;
        let old = parse(legacy)?;
        let encoded = encode_pack(&old)?;
        assert!(encoded.starts_with(b"LP2\0"));
        let decoded = parse(&encoded)?;
        assert_eq!(old.sources, decoded.sources);
        assert_eq!(old.page, decoded.page);
        assert!(parse(b"LP2\0\xff\xff\xff\xff").is_err());
        assert!(parse(&encoded[..encoded.len() - 1]).is_err());
        Ok(())
    }
}
