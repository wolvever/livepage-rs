// The checkout stays on the builder. Transfer a single immutable object to
// a pod that already has the matching dependency image on local storage.
use super::*;
use anyhow::Context;
use std::io::{Read, Write};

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

fn load(path: &str) -> Result<([u8; 32], Vec<u8>)> {
    let pin = env::var("LIVEPAGE_SNAPSHOT_DIGEST")
        .ok()
        .map(blake3::Hash::from_hex)
        .transpose()?;
    if path == "-" {
        return read(std::io::stdin().lock(), pin);
    }
    // A trusted revision lets a pod restart without even statting the
    // remote mount. Always verify the local bytes before deserializing.
    let Some((digest, dir)) =
        pin.zip(env::var_os("LIVEPAGE_SNAPSHOT_CACHE").filter(|p| !p.is_empty()))
    else {
        return read(fs::File::open(path)?, pin);
    };
    let dir = PathBuf::from(dir);
    let local = dir.join(format!("{digest}.lp"));
    if !dir.is_symlink()
        && local.symlink_metadata().is_ok_and(|m| m.is_file())
        && let Ok(file) = fs::File::open(&local)
        && let Ok(hit) = read(file, pin)
    {
        return Ok(hit);
    }
    let (expected, bytes) = read(fs::File::open(path)?, pin)?;
    let save = || -> Result<()> {
        fs::create_dir_all(&dir)?;
        ensure!(!dir.is_symlink(), "symlinked snapshot cache");
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        file.write_all(&expected)?;
        file.write_all(&bytes)?;
        file.persist(local)?;
        Ok(())
    };
    if let Err(error) = save() {
        eprintln!("snapshot cache: {error}");
    }
    Ok((expected, bytes))
}

impl Project {
    pub fn pack(&self, path: &Path) -> Result<serde_json::Value> {
        ensure!(
            !path.exists() && !path.is_symlink(),
            "choose a new snapshot file"
        );
        let context = context(&self.root)?;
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
        let bytes = serde_json::to_vec(&Pack {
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
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(digest.as_bytes())?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path)?;
        Ok(
            json!({"compiled":if reused {0}else{count},"reused":if reused {count}else{0},
            "objects":object_count,"digest":digest.to_string(),"bytes":bytes.len()+32,"vendor":"vite","tailwind":"vite"}),
        )
    }

    pub fn unpack(root: PathBuf, path: &str) -> Result<Self> {
        let (expected, bytes) = load(path)?;
        let pack: Pack = serde_json::from_slice(&bytes).context("invalid snapshot")?;
        drop(bytes);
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
        project.vite_template()
    }
}
