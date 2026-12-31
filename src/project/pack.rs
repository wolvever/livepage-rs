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
    #[serde(skip)]
    production: Option<Arc<Production>>,
}

fn vite_manifest(root: &Path) -> Result<Vec<u8>> {
    fs::read(root.join("node_modules/vite/package.json"))
        .context("cache requires local Vite dependencies")
}

fn context_with_vite(vite: &[u8]) -> Result<String> {
    let mut hash = blake3::Hasher::new();
    hash.update(b"livepage-vite-pack-v1");
    hash.update(b"production-graph-v2");
    hash.update(include_bytes!("../../scripts/site.mjs"));
    hash.update(include_bytes!("../../scripts/incremental.mjs"));
    hash.update(include_bytes!("../../scripts/bindings.mjs"));
    hash.update(include_bytes!("../../scripts/precompile.mjs"));
    hash.update(include_bytes!("../../scripts/vite-api.mjs"));
    hash.update(include_bytes!("../../scripts/snapshot.mjs"));
    hash.update(vite);
    hash.update(&serde_json::to_vec(&(
        env::var("NODE_ENV").ok(),
        environment(),
    ))?);
    Ok(hash.finalize().to_string())
}

fn read(input: impl Read, pin: Option<blake3::Hash>) -> Result<([u8; 32], Vec<u8>)> {
    // Read a mounted header and the first block together, without a stat.
    read_sized(std::io::BufReader::with_capacity(64 << 10, input), pin, 0)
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

// LP3 stores two independently compressed blocks under the same digest.
// Local dev only needs the first. A new pool also needs the source graph.
// LP5 adds an optional production build to LP4. The preview and production
// output share a digest and checkout, never the same executable bytes.
// LP6 adds a separately compressed production dependency graph. Revision
// zero still decodes only the original, unmodified Vite output.
const LINKED: &[u8] = b"LP6\0";
fn built(bytes: &[u8]) -> bool {
    bytes.starts_with(BUILT) || bytes.starts_with(LINKED)
}
const BUILT: &[u8] = b"LP5\0";
const INDEXED: &[u8] = b"LP4\0";
const FORMAT: &[u8] = b"LP3\0";
type Page = (String, Site);
type Checkout = (String, Site, Arc<Site>, Vec<String>, objects::Index);

fn encode_pack(pack: &Pack) -> Result<Vec<u8>> {
    // Public bytes already exist in the checkout. Keep just their input paths.
    let paths = pack
        .assets
        .iter()
        .map(|(name, bytes)| {
            if pack.inputs.get(name) == Some(bytes) {
                return Ok(name.clone());
            }
            let path = format!("public/{name}");
            ensure!(pack.inputs.get(&path) == Some(bytes), "missing asset input");
            Ok(path)
        })
        .collect::<Result<Vec<_>>>()?;
    let page = postcard::to_stdvec(&pack.page)?;
    let files = postcard::to_stdvec(&(
        &pack.entry,
        &pack.sources,
        &pack.inputs,
        paths,
        &pack.objects,
    ))?;
    ensure!(
        u64::try_from(page.len() + files.len())? <= LIMIT,
        "cache exceeds 192 MiB"
    );
    // Keep source, environment and preview independently readable. Limit
    // parallelism even when the builder has many more cores than the pod.
    let page = compressed(&page);
    let files = lz4_flex::compress_prepend_size(&files);
    Ok(postcard::to_extend(
        &(&pack.context, page, files),
        INDEXED.to_vec(),
    )?)
}

fn compressed(page: &[u8]) -> Vec<Vec<u8>> {
    let size = page.len().div_ceil(4).max(4 << 20);
    page.chunks(size)
        .map(lz4_flex::compress_prepend_size)
        .collect()
}

// Store compressed chunks once per pool. A preview never expands the release.
pub(super) struct Production {
    original: Vec<Vec<u8>>,
    graph: Option<std::sync::Mutex<Dependencies>>,
}

// Promote small graphs once per pool. Drop the encoded copy on promotion.
// Large graphs and memory-constrained pods retain only the compressed bytes.
enum Dependencies {
    Packed(Vec<u8>),
    Ready(Arc<link::Graph>),
}

impl Dependencies {
    fn load(&mut self) -> Option<Arc<link::Graph>> {
        let bytes = match self {
            Self::Packed(bytes) => bytes,
            Self::Ready(graph) => return Some(Arc::clone(graph)),
        };
        let size = lz4_flex::block::uncompressed_size(bytes).ok()?.0;
        let graph = Arc::new(decode_block(bytes).ok()?);
        if size <= 4 << 20 && !crate::limits::pressure() {
            *self = Self::Ready(Arc::clone(&graph));
        }
        Some(graph)
    }
}

impl Production {
    pub(super) fn link(&self, project: &Project) -> Option<Site> {
        let (entry, module) = project.pending.as_ref()?.entry_module()?;
        let graph = self.graph.as_ref()?.lock().ok()?.load()?;
        let site = graph.link(project, entry, module)?;
        super::validate_output(&site).ok()?;
        if env::var_os("LIVEPAGE_PROFILE").is_some_and(|v| v == "1") {
            eprintln!("livepage production graph reused");
        }
        Some(site)
    }

    pub(super) fn site(&self) -> Result<Site> {
        let chunks = self.original.iter().map(Vec::as_slice).collect::<Vec<_>>();
        production_site(&chunks)
    }
}

fn production_site(chunks: &[&[u8]]) -> Result<Site> {
    let site = decode_site(chunks)?;
    super::validate_output(&site)?;
    Ok(site)
}

pub(crate) struct CachedPage {
    pub(super) digest: [u8; 32],
    pub(crate) site: Site,
    pub(super) production: Option<Arc<Production>>,
}

struct Index<'a> {
    context: &'a str,
    page: Vec<&'a [u8]>,
    files: &'a [u8],
    production: Vec<&'a [u8]>,
    graph: Option<&'a [u8]>,
}

impl<'a> Index<'a> {
    fn read(data: &'a [u8]) -> Result<Self> {
        let built = built(data);
        let linked = data.starts_with(LINKED);
        let data = data
            .strip_prefix(if linked {
                LINKED
            } else if built {
                BUILT
            } else {
                INDEXED
            })
            .context("invalid cache index")?;
        type Parts<'a> = (&'a str, Vec<&'a [u8]>, &'a [u8]);
        let ((context, page, files), tail): (Parts<'_>, _) = postcard::take_from_bytes(data)?;
        let (production, tail): (Vec<&[u8]>, _) = if built {
            postcard::take_from_bytes(tail)?
        } else {
            (Vec::new(), tail)
        };
        let (graph, tail) = if linked {
            let (bytes, tail): (&[u8], _) = postcard::take_from_bytes(tail)?;
            (Some(bytes), tail)
        } else {
            (None, tail)
        };
        ensure!(
            tail.is_empty()
                && (1..=4).contains(&page.len())
                && (!built || (1..=4).contains(&production.len())),
            "invalid cache index"
        );
        let mut total = 0u64;
        for part in page
            .iter()
            .chain(&production)
            .copied()
            .chain(graph)
            .chain([files])
        {
            total += u64::try_from(lz4_flex::block::uncompressed_size(part)?.0)?;
        }
        ensure!(total <= LIMIT, "cache exceeds 192 MiB");
        Ok(Self {
            context,
            page,
            files,
            production,
            graph,
        })
    }

    // A .ref can point to a valid pack for a different checkout. Verify its
    // inputs before using an embedded build or appending one to an old page.
    fn verify(&self, entry: &str, files: &Site, vite: &[u8]) -> Result<()> {
        ensure!(self.context == context_with_vite(vite)?, "stale Vite cache");
        let (stored, sources, inputs, _, objects): Checkout = decode_block(self.files)?;
        let mut checkout = Arc::unwrap_or_clone(inputs);
        checkout.extend(sources);
        if !objects.is_empty() {
            objects::Objects::new(objects)?.include(&mut checkout, "public/")?;
        }
        ensure!(entry == stored && files == &checkout, "stale checkout");
        Ok(())
    }

    fn production(&self) -> Option<Arc<Production>> {
        (!self.production.is_empty()).then(|| {
            Arc::new(Production {
                original: self.production.iter().map(|b| b.to_vec()).collect(),
                graph: self
                    .graph
                    .map(|s| std::sync::Mutex::new(Dependencies::Packed(s.to_vec()))),
            })
        })
    }

    fn preview(self) -> Result<Pack> {
        // Media-heavy checkouts can be larger than the entire page. Decode
        // them alongside the preview, sharing the existing worker budget.
        let workers = decode_workers();
        let (page, files) = if workers > 1 && self.files.len() >= 512 * 1024 {
            std::thread::scope(|scope| -> Result<_> {
                let job = std::thread::Builder::new()
                    .spawn_scoped(scope, || decode_block::<Checkout>(self.files))?;
                let page = decode_chunks(&self.page, workers - 1)?;
                Ok((
                    page,
                    job.join()
                        .map_err(|_| anyhow::anyhow!("cache decode failed"))??,
                ))
            })?
        } else {
            (
                decode_chunks(&self.page, workers)?,
                decode_block(self.files)?,
            )
        };
        self.into_pack(page, files)
    }

    fn checkout(self) -> Result<Pack> {
        let files = decode_block(self.files)?;
        self.into_pack(Site::new(), files)
    }

    fn into_pack(self, page: Site, files: Checkout) -> Result<Pack> {
        let mut pack = assemble(self.context.to_owned(), page, files)?;
        pack.production = self.production();
        Ok(pack)
    }
}

fn decode_workers() -> usize {
    if crate::limits::pressure() {
        1
    } else {
        crate::limits::workers()
    }
}

fn decode_site(blocks: &[&[u8]]) -> Result<Site> {
    decode_chunks(blocks, decode_workers())
}

fn decode_chunks(blocks: &[&[u8]], threads: usize) -> Result<Site> {
    if blocks.len() == 1 {
        return decode_block(blocks[0]);
    }
    let chunks = blocks
        .iter()
        .map(|block| lz4_flex::block::uncompressed_size(block))
        .collect::<Result<Vec<_>, _>>()?;
    let mut data = vec![0; chunks.iter().map(|(len, _)| len).sum()];
    // Decode into disjoint slices. One group runs on the caller.
    std::thread::scope(|scope| -> Result<()> {
        let mut dest = data.as_mut_slice();
        let mut jobs = Vec::new();
        for group in chunks.chunks(chunks.len().div_ceil(threads)) {
            let (buf, rest) = dest.split_at_mut(group.iter().map(|(len, _)| len).sum());
            dest = rest;
            let run = move || -> Result<()> {
                let mut buf = buf;
                for &(size, input) in group {
                    let (out, next) = buf.split_at_mut(size);
                    ensure!(
                        lz4_flex::decompress_into(input, out)? == size,
                        "invalid cache size"
                    );
                    buf = next;
                }
                Ok(())
            };
            if dest.is_empty() {
                run()?;
            } else {
                jobs.push(std::thread::Builder::new().spawn_scoped(scope, run)?);
            }
        }
        for job in jobs {
            job.join()
                .map_err(|_| anyhow::anyhow!("cache decode failed"))??;
        }
        Ok(())
    })?;
    let (page, tail) = postcard::take_from_bytes(&data)?;
    ensure!(tail.is_empty(), "trailing cache data");
    Ok(page)
}

fn blocks(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let (len, data) = bytes
        .strip_prefix(FORMAT)
        .and_then(|b| b.split_at_checked(4))
        .context("short cache")?;
    let len = usize::try_from(u32::from_le_bytes(len.try_into()?))?;
    let (page, files) = data.split_at_checked(len).context("invalid cache offset")?;
    let total = u64::try_from(lz4_flex::block::uncompressed_size(page)?.0)?
        + u64::try_from(lz4_flex::block::uncompressed_size(files)?.0)?;
    ensure!(total <= LIMIT, "cache exceeds 192 MiB");
    Ok((page, files))
}

fn decode_block<T: serde::de::DeserializeOwned>(block: &[u8]) -> Result<T> {
    let (size, input) = lz4_flex::block::uncompressed_size(block)?;
    ensure!(u64::try_from(size)? <= LIMIT, "cache exceeds 192 MiB");
    let data = lz4_flex::decompress(input, size).context("invalid cache")?;
    ensure!(data.len() == size, "invalid cache size");
    let (value, tail) = postcard::take_from_bytes(&data).context("invalid cache")?;
    ensure!(tail.is_empty(), "trailing cache data");
    Ok(value)
}

fn parse(bytes: &[u8]) -> Result<Pack> {
    if bytes.starts_with(INDEXED) || built(bytes) {
        return Index::read(bytes)?.preview();
    }
    if let Some(block) = bytes.strip_prefix(b"LP2\0") {
        return decode_block(block);
    }
    if !bytes.starts_with(FORMAT) {
        return serde_json::from_slice(bytes).context("invalid cache");
    }
    let (page, files) = blocks(bytes)?;
    let ((context, page), checkout): (Page, Checkout) = if page.len().min(files.len()) >= 512 * 1024
        && crate::limits::workers() > 1
        && !crate::limits::pressure()
    {
        std::thread::scope(|scope| -> Result<_> {
            let job =
                std::thread::Builder::new().spawn_scoped(scope, || decode_block::<Page>(page))?;
            let checkout = decode_block(files);
            Ok((
                job.join()
                    .map_err(|_| anyhow::anyhow!("cache decode failed"))??,
                checkout?,
            ))
        })?
    } else {
        (decode_block(page)?, decode_block(files)?)
    };
    assemble(context, page, checkout)
}

fn assemble(context: String, page: Site, checkout: Checkout) -> Result<Pack> {
    let (entry, sources, inputs, paths, objects) = checkout;
    let mut assets = Site::new();
    for path in paths {
        let value = inputs.get(&path).context("missing asset input")?;
        let key = path.strip_prefix("public/").unwrap_or(&path);
        ensure!(
            assets.insert(key.to_owned(), Arc::clone(value)).is_none(),
            "duplicate asset"
        );
    }
    Ok(Pack {
        context,
        entry,
        sources,
        inputs,
        assets: Arc::new(assets),
        page,
        objects,
        production: None,
    })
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

fn remote(path: &str) -> Result<Option<(&'static str, &'static str, String)>> {
    let (client, scheme, key) = if let Some(key) = path.strip_prefix("s3://") {
        ("aws", "s3", key)
    } else if let Some(key) = path.strip_prefix("bos:/") {
        ("bcecmd", "bos", key.strip_prefix('/').unwrap_or(key))
    } else if path.contains("://") {
        anyhow::bail!("use s3://bucket/key, bos://bucket/key or a mounted file");
    } else {
        return Ok(None);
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
    Ok(Some((client, scheme, address)))
}

// CLI only. The configured storage client owns authentication and endpoints.
// Never pass object names to a shell or mix progress output into CLI JSON.
fn download((client, scheme, address): (&str, &str, String), target: &Path) -> Result<()> {
    use std::process::{Command, Stdio};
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

struct Fetch {
    digest: blake3::Hash,
    bytes: Vec<u8>,
    hit: bool,
    stage: Option<tempfile::TempDir>,
    // Hold the per-digest lock until publication, including import validation.
    guard: Option<fs::File>,
}

fn guard(dir: &Path, digest: blake3::Hash) -> Result<fs::File> {
    fs::create_dir_all(dir)?;
    ensure!(!fs::is_symlink(dir), "symlinked cache directory");
    let mut options = fs::File::options();
    options.create(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = options.open(dir.join(format!(".{digest}.lock")))?;
    file.lock()?;
    Ok(file)
}

fn staging(dir: Option<&Path>) -> Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".lp-download-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    if let Some(dir) = dir
        && fs::create_dir_all(dir).is_ok()
        && !fs::is_symlink(dir)
        && let Ok(stage) = builder.tempdir_in(dir)
    {
        return Ok(stage);
    }
    Ok(builder.tempdir()?)
}

fn fetch(path: &str, pin: Option<blake3::Hash>, dir: Option<&Path>) -> Result<Fetch> {
    let client = remote(path)?;
    let mut lock = None;
    if let Some((dir, digest)) = dir.zip(pin).filter(|_| path != "-") {
        let hit = |bytes| Fetch {
            digest,
            bytes,
            hit: true,
            stage: None,
            guard: None,
        };
        if let Some(bytes) = cached(dir, digest) {
            return Ok(hit(bytes));
        }
        // Read-only caches can still be consumed. Always recheck after taking
        // a lock, as a separate process may already have filled this miss.
        if client.is_some()
            && let Ok(file) = guard(dir, digest)
        {
            if let Some(bytes) = cached(dir, digest) {
                return Ok(hit(bytes));
            }
            lock = Some(file);
        }
    }
    let mut stage = None;
    let (expected, bytes) = if path == "-" {
        read(std::io::stdin().lock(), pin)?
    } else if let Some(client) = client {
        let temp = staging(dir)?;
        let target = temp.path().join("download.lp");
        download(client, &target)?;
        let meta = fs::symlink_metadata(&target)?;
        ensure!(
            meta.is_file() && meta.len() <= LIMIT + 32,
            "invalid cache download"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600))?;
        }
        let result = read_sized(fs::open(&target)?, pin, usize::try_from(meta.len())?)?;
        stage = Some(temp);
        result
    } else {
        read(
            fs::open(Path::new(path)).with_context(|| format!("open cache {path}"))?,
            pin,
        )?
    };
    Ok(Fetch {
        digest: blake3::Hash::from_bytes(expected),
        bytes,
        hit: false,
        stage,
        guard: lock,
    })
}

impl Fetch {
    fn publish(&self, dir: &Path) -> Result<CacheResult> {
        if self.hit || self.guard.is_none() && cached(dir, self.digest).is_some() {
            return Ok(CacheResult::Reused);
        }
        if let Some(stage) = &self.stage
            && stage.path().parent() == Some(dir)
        {
            fs::rename(
                stage.path().join("download.lp"),
                dir.join(format!("{}.lp", self.digest)),
            )?;
        } else {
            store(dir, self.digest, &self.bytes)?;
        }
        Ok(CacheResult::Created)
    }
}

fn load(path: &str) -> Result<([u8; 32], Vec<u8>)> {
    let pin = pin()?;
    let dir = env::var_os("LIVEPAGE_CACHE_DIR")
        .filter(|p| pin.is_some() && path != "-" && !p.is_empty())
        .map(PathBuf::from);
    let fetch = fetch(path, pin, dir.as_deref())?;
    if let Some(dir) = dir
        && let Err(error) = fetch.publish(&dir)
    {
        eprintln!("cache write: {error}");
    }
    Ok((*fetch.digest.as_bytes(), fetch.bytes))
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
    Some(blake3::Hash::from_bytes(
        fs::cache_bytes(index, 32)?.try_into().ok()?,
    ))
}

impl Project {
    // Both the editable checkout and the pinned runtime consume the same file.
    pub(crate) fn cached_page(
        root: &Path,
        dir: &Path,
        entry: &str,
        files: &Site,
    ) -> Option<CachedPage> {
        let vite = fs::read(root.join("node_modules/vite/package.json")).ok()?;
        let id = crate::prepared::key_with_vite(root, entry, files, &vite)?;
        let digest = reference(&dir.join(format!(".{id}.ref")))?;
        let data = cached(dir, digest)?;
        let mut production = None;
        let (key, page): Page = if data.starts_with(INDEXED) || built(&data) {
            let index = Index::read(&data).ok()?;
            if !index.production.is_empty() {
                index.verify(entry, files, &vite).ok()?;
                production = index.production();
            }
            (index.context.to_owned(), decode_site(&index.page).ok()?)
        } else if data.starts_with(FORMAT) {
            decode_block(blocks(&data).ok()?.0).ok()?
        } else {
            let pack = parse(&data).ok()?;
            (pack.context, pack.page)
        };
        (key == context_with_vite(&vite).ok()?).then_some(CachedPage {
            digest: *digest.as_bytes(),
            site: page,
            production,
        })
    }

    pub(crate) fn cached_production(
        &self,
        dir: &Path,
        digest: [u8; 32],
        files: &Site,
        vite: &[u8],
    ) -> Option<Site> {
        let data = cached(dir, blake3::Hash::from_bytes(digest))?;
        let index = Index::read(&data).ok()?;
        if index.production.is_empty() {
            return None;
        }
        index.verify(&self.graph.entry, files, vite).ok()?;
        production_site(&index.production).ok()
    }

    pub fn cache_checkout(
        &self,
        dir: &Path,
        usage: Usage,
        layer: Option<&Path>,
        contents: CacheContents,
    ) -> Result<serde_json::Value> {
        let files = self.checkout();
        let requires = "cache requires installed dependencies and an app lockfile";
        let vite = fs::read(self.root.join("node_modules/vite/package.json")).context(requires)?;
        let id = crate::prepared::key_with_vite(&self.root, &self.graph.entry, &files, &vite)
            .context(requires)?;
        let index = dir.join(format!(".{id}.ref"));
        if let Some(path) = layer {
            crate::prepared::write_layer(path, &files)?;
        }
        if usage == Usage::Reuse
            && env::var_os("LIVEPAGE_OBJECTS").is_none()
            && let Some(digest) = reference(&index)
            && let Some(bytes) = cached(dir, digest)
            && (contents == CacheContents::Preview && !built(&bytes)
                || Index::read(&bytes)
                    .and_then(|header| header.verify(&self.graph.entry, &files, &vite))
                    .is_ok())
        {
            if contents == CacheContents::WithBuild && bytes.starts_with(INDEXED) {
                return self.publish_cache(dir, &index, bytes, contents, 0);
            }
            if contents == CacheContents::Preview || built(&bytes) {
                let mut result = CacheResult::Reused.report(dir, digest, bytes.len());
                result["vendor"] = json!("vite");
                if built(&bytes) {
                    result["build"] = json!(true);
                }
                return Ok(result);
            }
        }
        if usage == Usage::Refresh && fs::try_exists(&dir.join("vite-release"))? {
            fs::remove_file(dir.join("vite-release"))?;
        }
        let page = self.vite_with_files("/site/", ViteConfig::Prepared, files)?;
        let context = context_with_vite(&vite)?;
        let mut inputs = Arc::clone(&self.inputs);
        let mut assets = Arc::clone(&self.assets);
        let objects = objects::split(&mut inputs, &mut assets)?;
        let object_count = objects.len();
        let bytes = encode_pack(&Pack {
            context,
            entry: self.graph.entry.clone(),
            sources: self.sources(),
            inputs,
            assets,
            objects,
            page,
            production: None,
        })?;
        self.publish_cache(dir, &index, bytes, contents, object_count)
    }

    fn publish_cache(
        &self,
        dir: &Path,
        index: &Path,
        mut bytes: Vec<u8>,
        contents: CacheContents,
        object_count: usize,
    ) -> Result<serde_json::Value> {
        if contents == CacheContents::WithBuild {
            // A separate project build has no preview bindings or /site/ URLs.
            let site = self.vite_with_files("./", ViteConfig::Project, self.checkout())?;
            let raw = postcard::to_stdvec(&site)?;
            ensure!(u64::try_from(raw.len())? <= LIMIT, "cache exceeds 192 MiB");
            bytes[..4].copy_from_slice(BUILT);
            bytes = postcard::to_extend(&compressed(&raw), bytes)?;
            // An optional graph must never prevent a normal cache export.
            Index::read(&bytes)?;
            if let Some(graph) = link::prepare(self, &site) {
                let length = bytes.len();
                bytes[..4].copy_from_slice(LINKED);
                bytes = postcard::to_extend(&graph, bytes)?;
                if bytes.len() as u64 > LIMIT || Index::read(&bytes).is_err() {
                    bytes.truncate(length);
                    bytes[..4].copy_from_slice(BUILT);
                }
            }
        }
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
        if contents == CacheContents::WithBuild {
            result["build"] = json!(true);
        }
        fs::publish(index, &[digest.as_bytes()], fs::Publish::Cache)?;
        Ok(result)
    }

    pub fn import_cache(root: PathBuf, dir: &Path, path: &str) -> Result<serde_json::Value> {
        let fetch = fetch(path, pin()?, Some(dir))?;
        let digest = fetch.digest;
        let vite = vite_manifest(&root)?;
        let project = Self::decode(root, *digest.as_bytes(), parse(&fetch.bytes)?, &vite)?;
        let mut result = fetch.publish(dir)?.report(dir, digest, fetch.bytes.len());
        if project.production.is_some() {
            result["build"] = json!(true);
        }
        drop(fetch);
        // Key the reference by the downloaded sources. The dev server keys
        // its lookup by the actual checkout, so local edits always win.
        if let Some(id) = crate::prepared::key_with_vite(
            &project.root,
            &project.graph.entry,
            &project.checkout(),
            &vite,
        ) {
            let index = dir.join(format!(".{id}.ref"));
            if reference(&index) != Some(digest) {
                fs::publish(&index, &[digest.as_bytes()], fs::Publish::Cache)?;
            }
        }
        Ok(result)
    }

    pub fn unpack_build(root: PathBuf, path: &str) -> Result<Self> {
        let (expected, bytes) = load(path)?;
        let pack = if bytes.starts_with(INDEXED) || built(&bytes) {
            Index::read(&bytes)?.checkout()?
        } else {
            parse(&bytes)?
        };
        drop(bytes);
        let vite = vite_manifest(&root)?;
        Self::checkout_only(root, expected, pack, &vite)
    }

    pub fn unpack(root: PathBuf, path: &str) -> Result<Self> {
        let mut profile = crate::profile::Startup::start();
        let (expected, bytes) = load(path)?;
        profile.mark("cache-read");
        let pack = parse(&bytes)?;
        drop(bytes);
        profile.mark("cache-parse");
        let vite = vite_manifest(&root)?;
        let project = Self::decode(root, expected, pack, &vite)?.freeze_vite()?;
        profile.mark("cache-graph");
        Ok(project)
    }

    fn decode(root: PathBuf, expected: [u8; 32], mut pack: Pack, vite: &[u8]) -> Result<Self> {
        let page = std::mem::take(&mut pack.page);
        ensure!(
            page.contains_key("index.html") && page.keys().all(|k| livepage_rs::valid_path(k)),
            "invalid cache path"
        );
        let mut project = Self::checkout_only(root, expected, pack, vite)?;
        project.site(Backend::Prepared(Arc::new(page)))?;
        Ok(project)
    }

    fn checkout_only(root: PathBuf, expected: [u8; 32], pack: Pack, vite: &[u8]) -> Result<Self> {
        ensure!(
            pack.context == context_with_vite(vite)?,
            "cache environment or Vite version changed"
        );
        ensure!(
            valid_name(&pack.entry)
                && pack.sources.contains_key(&pack.entry)
                && pack
                    .inputs
                    .keys()
                    .filter(|name| !crate::inputs::dotenv::FILES.contains(&name.as_str()))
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
        project.production = pack.production;
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_mounted_pack_uses_one_data_read() -> Result<()> {
        struct Count<'a>(&'a [u8], usize);
        impl Read for Count<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.read(buf)?;
                self.1 += usize::from(n > 0);
                Ok(n)
            }
        }

        let body = vec![7; 4096];
        let digest = blake3::hash(&body);
        let bytes = [digest.as_bytes().as_slice(), &body].concat();
        let mut file = Count(&bytes, 0);
        assert_eq!(read(&mut file, Some(digest))?.1, body);
        assert_eq!(file.1, 1);
        Ok(())
    }

    #[test]
    fn large_checkout_decodes_with_the_preview() -> Result<()> {
        use std::fmt::Write;
        let mut data = String::new();
        for i in 0..200_000 {
            writeln!(&mut data, "{i}")?;
        }
        let pack = Pack {
            context: "test".into(),
            entry: "app.ts".into(),
            sources: Site::from([("app.ts".into(), Arc::new(data))]),
            page: Site::from([("index.html".into(), Arc::new("Hello".into()))]),
            inputs: Arc::default(),
            assets: Arc::default(),
            objects: Default::default(),
            production: None,
        };
        let encoded = encode_pack(&pack)?;
        assert!(Index::read(&encoded)?.files.len() >= 512 * 1024);
        let decoded = parse(&encoded)?;
        assert_eq!(decoded.sources, pack.sources);
        assert_eq!(decoded.page, pack.page);
        Ok(())
    }

    #[test]
    fn cache_codec() -> Result<()> {
        let legacy = br#"{"context":"env","entry":"app.ts","sources":{"app.ts":"const x = 42"},"inputs":{},"assets":{},"page":{"index.html":"Hello"}}"#;
        let old = parse(legacy)?;
        let encoded = encode_pack(&old)?;
        assert!(encoded.starts_with(INDEXED));
        let mut lp3 = FORMAT.to_vec();
        let page =
            lz4_flex::compress_prepend_size(&postcard::to_stdvec(&(&old.context, &old.page))?);
        lp3.extend_from_slice(&u32::try_from(page.len())?.to_le_bytes());
        lp3.extend_from_slice(&page);
        lp3.extend_from_slice(Index::read(&encoded)?.files);
        assert_eq!(parse(&lp3)?.page, old.page);
        let mut previous = b"LP2\0".to_vec();
        previous.extend(lz4_flex::compress_prepend_size(&postcard::to_stdvec(&old)?));
        assert_eq!(parse(&previous)?.sources, old.sources);
        let mut damaged = encoded.clone();
        damaged[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(&damaged).is_err());
        let decoded = parse(&encoded)?;
        assert_eq!(old.sources, decoded.sources);
        assert_eq!(old.page, decoded.page);
        let mut aliases = decoded;
        aliases.inputs = Arc::new(Site::from([(
            "public/logo.svg".into(),
            Arc::new("logo".into()),
        )]));
        aliases.assets = Arc::new(Site::from([(
            "logo.svg".into(),
            Arc::clone(&aliases.inputs["public/logo.svg"]),
        )]));
        let round_trip = parse(&encode_pack(&aliases)?)?;
        assert!(Arc::ptr_eq(
            &round_trip.assets["logo.svg"],
            &round_trip.inputs["public/logo.svg"]
        ));
        assert!(parse(b"LP2\0\xff\xff\xff\xff").is_err());
        assert!(parse(&encoded[..encoded.len() - 1]).is_err());
        aliases
            .page
            .insert("a.js".into(), Arc::new("abc".repeat(3 << 20)));
        let large = encode_pack(&aliases)?;
        let index = Index::read(&large)?;
        assert_eq!(index.page.len(), 3);
        assert_eq!(decode_site(&index.page)?, aliases.page);
        assert_eq!(decode_chunks(&index.page, 1)?, aliases.page);
        assert_eq!(decode_chunks(&index.page, 2)?, aliases.page);
        assert!(Index::read(&large)?.checkout()?.page.is_empty());
        let too_big =
            postcard::to_stdvec(&("x", vec![u32::MAX.to_le_bytes().to_vec()], index.files))?;
        assert!(Index::read(&[INDEXED, &too_big].concat()).is_err());
        Ok(())
    }
}
