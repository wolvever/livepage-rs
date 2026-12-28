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
            .context("snapshot requires local Vite dependencies")?,
    );
    hash.update(&serde_json::to_vec(&(
        env::var("NODE_ENV").ok(),
        environment(),
    ))?);
    Ok(hash.finalize().to_string())
}

fn read(mut input: impl Read, pin: Option<blake3::Hash>) -> Result<([u8; 32], Vec<u8>)> {
    let mut expected = [0; 32];
    input.read_exact(&mut expected).context("short snapshot")?;
    if let Some(pin) = pin {
        ensure!(pin.as_bytes() == &expected, "unexpected snapshot digest");
    }
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        u64::try_from(bytes.len())? <= LIMIT && blake3::hash(&bytes).as_bytes() == &expected,
        "damaged or oversized snapshot"
    );
    Ok((expected, bytes))
}

// The digest covers the format tag, decoded length and compressed payload.
// Postcard uses field order. Bump the tag if the schema changes.
const FORMAT: &[u8] = b"LP2\0";

fn encode_pack(pack: &Pack) -> Result<Vec<u8>> {
    let data = postcard::to_stdvec(pack)?;
    ensure!(
        u64::try_from(data.len())? <= LIMIT,
        "snapshot exceeds 192 MiB"
    );
    let mut bytes = lz4_flex::compress_prepend_size(&data);
    bytes.splice(..0, FORMAT.iter().copied());
    Ok(bytes)
}

fn parse(bytes: &[u8]) -> Result<Pack> {
    let Some(block) = bytes.strip_prefix(FORMAT) else {
        return serde_json::from_slice(bytes).context("invalid snapshot");
    };
    let (size, input) = lz4_flex::block::uncompressed_size(block)?;
    ensure!(u64::try_from(size)? <= LIMIT, "snapshot exceeds 192 MiB");
    let data = lz4_flex::decompress(input, size).context("invalid snapshot")?;
    ensure!(data.len() == size, "invalid snapshot size");
    let (pack, tail) = postcard::take_from_bytes(&data).context("invalid snapshot")?;
    ensure!(tail.is_empty(), "trailing snapshot data");
    Ok(pack)
}

fn pin() -> Result<Option<blake3::Hash>> {
    env::var("LIVEPAGE_SNAPSHOT_DIGEST")
        .ok()
        .map(blake3::Hash::from_hex)
        .transpose()
        .context("invalid LIVEPAGE_SNAPSHOT_DIGEST")
}

fn cached(dir: &Path, digest: blake3::Hash) -> Option<Vec<u8>> {
    let local = dir.join(format!("{digest}.lp"));
    if fs::is_symlink(dir) || !fs::symlink_metadata(&local).ok()?.is_file() {
        return None;
    }
    Some(read(fs::open(&local).ok()?, Some(digest)).ok()?.1)
}

fn store(dir: &Path, digest: blake3::Hash, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(dir)?;
    ensure!(!fs::is_symlink(dir), "symlinked snapshot cache");
    fs::publish(
        &dir.join(format!("{digest}.lp")),
        &[digest.as_bytes(), bytes],
        fs::Publish::Cache,
    )?;
    Ok(())
}

fn fetch(path: &str, pin: Option<blake3::Hash>) -> Result<([u8; 32], Vec<u8>)> {
    if path == "-" {
        return read(std::io::stdin().lock(), pin);
    }
    read(
        fs::open(Path::new(path)).with_context(|| format!("open snapshot {path}"))?,
        pin,
    )
}

fn load(path: &str) -> Result<([u8; 32], Vec<u8>)> {
    let pin = pin()?;
    let Some((digest, dir)) =
        pin.zip(env::var_os("LIVEPAGE_SNAPSHOT_CACHE").filter(|p| path != "-" && !p.is_empty()))
    else {
        return fetch(path, pin);
    };
    let dir = PathBuf::from(dir);
    if let Some(bytes) = cached(&dir, digest) {
        return Ok((*digest.as_bytes(), bytes));
    }
    let (expected, bytes) = fetch(path, pin)?;
    if let Err(error) = store(&dir, digest, &bytes) {
        eprintln!("snapshot cache: {error}");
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
    pub fn pack(&self, path: &Path) -> Result<serde_json::Value> {
        ensure!(
            !fs::present(path) && !fs::is_symlink(path),
            "choose a new snapshot file"
        );
        let (digest, bytes, stats) = self.encode(context(&self.root)?)?;
        fs::publish(path, &[digest.as_bytes(), &bytes], fs::Publish::New)?;
        Ok(stats)
    }

    fn encode(&self, context: String) -> Result<(blake3::Hash, Vec<u8>, serde_json::Value)> {
        let cached = crate::prepared::read(&self.root, &self.checkout());
        let reused = cached.is_some();
        let page = match cached {
            Some(site) => site,
            None => self.vite("/site/", ViteConfig::Prepared)?,
        };
        let count = page.len();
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
            "snapshot exceeds 192 MiB"
        );
        let digest = blake3::hash(&bytes);
        let stats = json!({"compiled":if reused {0}else{count},"reused":if reused {count}else{0},
            "objects":object_count,"digest":digest.to_string(),"bytes":bytes.len()+32,"vendor":"vite","tailwind":"vite"});
        Ok((digest, bytes, stats))
    }

    // A checkout can change between preparations. Index its complete Vite
    // inputs separately from the digest of the immutable output.
    pub fn cache_checkout(root: PathBuf, dir: &Path) -> Result<serde_json::Value> {
        let project = Self::discover(root, None)?;
        let context = context(&project.root)?;
        let mut key = blake3::Hasher::new();
        key.update(context.as_bytes());
        key.update(project.graph.entry.as_bytes());
        let inputs = crate::prepared::key(&project.root, &project.checkout())
            .context("cache requires installed dependencies and an app lockfile")?;
        key.update(inputs.as_bytes());
        let index = dir.join(format!(".{}.ref", key.finalize()));
        // Detached objects have their own lifecycle. Recheck them on each
        // preparation instead of trusting a previous object directory.
        let indexed = env::var_os("LIVEPAGE_OBJECTS").is_none();
        if indexed
            && let Some(digest) = reference(&index)
            && let Some(bytes) = cached(dir, digest)
        {
            return Ok(CacheResult::Reused.report(dir, digest, bytes.len()));
        }
        let (digest, bytes, _) = project.encode(context)?;
        let result = install(dir, digest, &bytes)?;
        if indexed {
            fs::publish(&index, &[digest.as_bytes()], fs::Publish::Cache)?;
        }
        Ok(result)
    }

    pub fn cache_snapshot(root: PathBuf, dir: &Path, path: &str) -> Result<serde_json::Value> {
        let pin = pin()?;
        if path != "-"
            && let Some(digest) = pin
            && let Some(bytes) = cached(dir, digest)
        {
            Self::decode(root, *digest.as_bytes(), parse(&bytes)?)?;
            return Ok(CacheResult::Reused.report(dir, digest, bytes.len()));
        }
        let (expected, bytes) = fetch(path, pin)?;
        Self::decode(root, expected, parse(&bytes)?)?;
        let digest = blake3::Hash::from_bytes(expected);
        install(dir, digest, &bytes)
    }

    pub fn unpack(root: PathBuf, path: &str) -> Result<Self> {
        let mut profile = crate::profile::Startup::start();
        let (expected, bytes) = load(path)?;
        profile.mark("snapshot-read");
        let pack = parse(&bytes)?;
        drop(bytes);
        profile.mark("snapshot-parse");
        let project = Self::decode(root, expected, pack)?.vite_template()?;
        profile.mark("snapshot-graph");
        Ok(project)
    }

    fn decode(root: PathBuf, expected: [u8; 32], pack: Pack) -> Result<Self> {
        ensure!(
            pack.context == context(&root)?,
            "snapshot environment or Vite version changed"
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
            "invalid snapshot path"
        );
        for lock in [
            "package-lock.json",
            "pnpm-lock.yaml",
            "bun.lock",
            "yarn.lock",
        ] {
            if let Some(data) = pack.inputs.get(lock) {
                match fs::read(root.join(lock)) {
                    Ok(bytes) => ensure!(bytes == data.as_bytes(), "snapshot lockfile mismatch"),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        let mut graph = Graph::new(pack.entry);
        graph.apply(&Edit {
            base: 0,
            changes: pack
                .sources
                .into_iter()
                .map(|(name, text)| (name, Some(Change::Set(Arc::unwrap_or_clone(text)))))
                .collect(),
        })?;
        graph.draft.revision = 0;
        let mut project = Self::from_parts(root, graph, pack.inputs, pack.assets);
        project.objects = Arc::new(objects::Objects::new(pack.objects)?);
        project.snapshot_id = Some(expected);
        project.site(Backend::Prepared(pack.page))?;
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_codec() -> Result<()> {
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
