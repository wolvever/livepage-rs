use anyhow::Result;
use axum::body::Bytes;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Cursor, Write},
    sync::{Arc, Mutex, OnceLock, Weak},
};
use tokio::sync::{Semaphore, SemaphorePermit};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(crate) enum BuildIntent {
    Export,
    Prepare,
}

#[derive(Clone)]
struct Asset {
    data: Arc<String>,
    bytes: usize,
    hash: OnceLock<String>,
}

impl Asset {
    // ZIP exports need sizes and CRCs. Compute a content hash only when a
    // caller needs one. Binary assets already have a hash of the decoded bytes.
    fn hash(&self) -> &str {
        self.hash
            .get_or_init(|| blake3::hash(self.data.as_bytes()).to_hex().to_string())
    }

    // SQLite deduplicates by the decoded content hash. The first file with
    // those bytes may have supplied either UTF-8 or Base64, even in old pins.
    fn restore(name: &str, hash: String, mut data: String) -> Result<Self> {
        let expected = blake3::Hash::from_hex(&hash)?;
        let binary = crate::assets::mime(name).is_some();
        let bytes;
        if blake3::hash(data.as_bytes()) == expected {
            bytes = data.len();
            if binary {
                data = STANDARD.encode(data);
            }
        } else {
            let raw = STANDARD.decode(&data)?;
            anyhow::ensure!(blake3::hash(&raw) == expected, "damaged pinned asset");
            bytes = raw.len();
            if !binary {
                data = String::from_utf8(raw)?;
            }
        }
        Ok(Self {
            data: Arc::new(data),
            bytes,
            hash: hash.into(),
        })
    }
}

type Assets = BTreeMap<String, Asset>;

// One budget for all revisions, base URLs and workspaces in a process.
static ZIP_BUDGET: Semaphore = Semaphore::const_new(4 << 20);

#[derive(Clone, Default)]
pub struct Release {
    files: Arc<Assets>,
    public: Option<Arc<Assets>>,
    public_archive: Option<Arc<Archive>>,
    archive: Arc<Archive>,
    native: Arc<Archive>,
}

#[derive(Default)]
struct Archive {
    in_flight: Mutex<Option<Weak<Vec<u8>>>>,
    bytes: OnceLock<(Bytes, SemaphorePermit<'static>)>,
}

// A live HTTP body owns the allocation even when it is too large to cache.
struct Transfer(Arc<Vec<u8>>);

impl AsRef<[u8]> for Transfer {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Archive {
    fn cached(&self) -> Option<Bytes> {
        self.bytes.get().map(|(bytes, _)| bytes.clone())
    }

    fn get_or_build(&self, build: impl FnOnce() -> Result<Vec<u8>>) -> Result<Bytes> {
        self.collect(BuildIntent::Export, build)
    }

    fn collect(
        &self,
        intent: BuildIntent,
        build: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<Bytes> {
        if let Some(bytes) = self.cached() {
            return Ok(bytes);
        }
        // Requests for one revision can arrive together. Only serialize
        // its cache misses. Other releases and warm readers stay independent.
        let mut in_flight = self
            .in_flight
            .lock()
            .map_err(|_| anyhow::anyhow!("archive unavailable"))?;
        if let Some(bytes) = self.cached() {
            return Ok(bytes);
        }
        let data = match in_flight.as_ref().and_then(Weak::upgrade) {
            Some(bytes) => bytes,
            None => Arc::new(build()?),
        };
        let repeated = in_flight.replace(Arc::downgrade(&data)).is_some();
        let size = data.capacity();
        let bytes = Bytes::from_owner(Transfer(data));
        // Charge retained output, including spare capacity. Ordinary first
        // exports stay transient. An explicit prebuild anticipates a reader.
        if (matches!(intent, BuildIntent::Prepare) || repeated)
            && !crate::limits::pressure()
            && let Ok(size) = u32::try_from(size)
            && let Ok(space) = ZIP_BUDGET.try_acquire_many(size)
        {
            let (bytes, _) = self.bytes.get_or_init(|| (bytes, space));
            return Ok(bytes.clone());
        }
        Ok(bytes)
    }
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
                let hash = old.map_or_else(OnceLock::new, |item| item.hash.to_owned());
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
        Self {
            files: Arc::new(files),
            ..Self::default()
        }
    }

    pub fn site(files: &crate::project::Site) -> Result<Self> {
        let mut release = Self::default();
        release.add_assets(files)?;
        Ok(release)
    }

    pub fn add_assets(&mut self, assets: &crate::project::Site) -> Result<()> {
        if assets.is_empty() {
            return Ok(());
        }
        self.archive = Arc::default();
        self.native = Arc::default();
        let files = Arc::make_mut(&mut self.files);
        for (name, data) in assets {
            if self
                .public
                .as_ref()
                .is_some_and(|map| map.contains_key(name))
            {
                continue;
            }
            let std::collections::btree_map::Entry::Vacant(slot) = files.entry(name.clone()) else {
                continue;
            };
            let (bytes, hash) = if crate::assets::mime(name).is_some() {
                // Keep memory bounded when hashing video and other large downloads.
                let mut raw = base64::read::DecoderReader::new(data.as_bytes(), &STANDARD);
                let mut hasher = blake3::Hasher::new();
                let bytes = std::io::copy(&mut raw, &mut hasher)?;
                (
                    usize::try_from(bytes)?,
                    OnceLock::from(hasher.finalize().to_hex().to_string()),
                )
            } else {
                (data.len(), OnceLock::new())
            };
            slot.insert(Asset {
                data: Arc::clone(data),
                hash,
                bytes,
            });
        }
        Ok(())
    }

    pub fn add_public(&mut self, public: &Self) {
        self.archive = Arc::default();
        self.native = Arc::default();
        if self.public.is_none() && public.public.is_none() {
            self.public = Some(Arc::clone(&public.files));
            self.public_archive = Some(Arc::clone(&public.archive));
            return;
        }
        for (name, asset) in public.entries() {
            if self.lookup(name).is_none() {
                Arc::make_mut(&mut self.files).insert(name.clone(), asset.clone());
            }
        }
    }

    fn lookup(&self, name: &str) -> Option<&Asset> {
        self.files
            .get(name)
            .or_else(|| self.public.as_ref()?.get(name))
    }

    // Merge sorted maps without copying public paths or hashes into every
    // edited workspace. Generated files win ties, including index.html.
    fn entries(&self) -> impl Iterator<Item = (&String, &Asset)> {
        let mut local = self.files.iter().peekable();
        let mut public = self.public.iter().flat_map(|map| map.iter()).peekable();
        std::iter::from_fn(move || match (local.peek(), public.peek()) {
            (Some((a, _)), Some((b, _))) if a == b => {
                public.next()?;
                local.next()
            }
            (Some((a, _)), Some((b, _))) if a < b => local.next(),
            (_, Some(_)) => public.next(),
            _ => local.next(),
        })
    }

    pub fn shared_files(&self) -> crate::project::Site {
        self.entries()
            .map(|(k, v)| (k.clone(), Arc::clone(&v.data)))
            .collect()
    }
    pub fn hash(&self, name: &str) -> Result<&str> {
        self.lookup(name)
            .map(Asset::hash)
            .ok_or_else(|| anyhow::anyhow!("missing asset {name}"))
    }

    pub fn asset(&self, name: &str) -> Option<&Arc<String>> {
        self.lookup(name).map(|asset| &asset.data)
    }

    pub fn manifest(&self) -> Value {
        self.entries()
            .map(|(name, asset)| (name, json!({"bytes":asset.bytes,"hash":asset.hash()})))
            .collect()
    }

    pub fn delta(&self, known: &BTreeMap<String, String>) -> BTreeMap<&str, &str> {
        self.entries()
            .filter(|(name, asset)| known.get(*name).is_none_or(|hash| hash != asset.hash()))
            .map(|(name, asset)| (name.as_str(), asset.data.as_str()))
            .collect()
    }

    // Preserve the exact sorted layout, even when a generated file shadows
    // a public name. Merge only when all public paths form a single run.
    fn public_zip(&self) -> Result<Option<(&String, Bytes)>> {
        let (Some(files), Some(archive)) = (&self.public, &self.public_archive) else {
            return Ok(None);
        };
        let (Some((first, _)), Some((last, _))) = (files.first_key_value(), files.last_key_value())
        else {
            return Ok(None);
        };
        if self.files.range::<String, _>(first..=last).next().is_some() {
            return Ok(None);
        }
        if let Some(bytes) = archive.cached() {
            return Ok(Some((first, bytes)));
        }
        let size: usize = files.values().map(|a| a.bytes + 256).sum();
        if size < 128 * 1024 || size > ZIP_BUDGET.available_permits() || crate::limits::pressure() {
            return Ok(None);
        }
        // First export streams directly into the final ZIP. An empty weak
        // reference counts this use without holding the generated output.
        {
            let mut prior = archive
                .in_flight
                .lock()
                .map_err(|_| anyhow::anyhow!("archive unavailable"))?;
            if prior.is_none() {
                *prior = Some(Weak::new());
                return Ok(None);
            }
        }
        let bytes = archive.get_or_build(|| {
            Self::zip_entries(
                files.iter().map(|(k, v)| (k.as_str(), v.data.as_str())),
                size,
            )
        })?;
        Ok(Some((first, bytes)))
    }

    pub fn archive(&self) -> Result<Bytes> {
        self.pack(BuildIntent::Export)
    }

    // While under memory pressure, allow one bounded transfer from a
    // completed release. A slow HTTP client owns the permit until it drains.
    pub(crate) fn bounded_archive(&self, available_mib: u64) -> Result<Option<Bytes>> {
        if let Some(bytes) = self.archive.cached() {
            return Ok(Some(bytes));
        }
        static SLOT: Semaphore = Semaphore::const_new(1);
        struct Body {
            bytes: Bytes,
            _slot: SemaphorePermit<'static>,
        }
        impl AsRef<[u8]> for Body {
            fn as_ref(&self) -> &[u8] {
                &self.bytes
            }
        }
        let limit = usize::try_from((available_mib / 4).min(16))? << 20;
        if self.archive_capacity() > limit {
            return Ok(None);
        }
        let Ok(slot) = SLOT.try_acquire() else {
            return Ok(None);
        };
        Ok(Some(Bytes::from_owner(Body {
            bytes: self.archive()?,
            _slot: slot,
        })))
    }

    fn archive_capacity(&self) -> usize {
        // Stored ZIPs include each name in both the local and central headers.
        self.entries()
            .map(|(name, a)| a.bytes + 256.max(128 + 2 * name.len()))
            .sum()
    }

    pub(crate) fn prepare_zip(&self) -> Result<()> {
        let available = ZIP_BUDGET.available_permits();
        if !crate::limits::pressure() && self.archive_capacity() <= available {
            self.pack(BuildIntent::Prepare)?;
        }
        Ok(())
    }

    fn pack(&self, intent: BuildIntent) -> Result<Bytes> {
        self.archive.collect(intent, || {
            let capacity = self.archive_capacity();
            if let Some((first, public)) = self.public_zip()? {
                let mut writer = ZipWriter::new(Cursor::new(Vec::with_capacity(capacity)));
                Self::write_entries(
                    &mut writer,
                    self.files
                        .iter()
                        .take_while(|(k, _)| *k < first)
                        .map(|(k, v)| (k.as_str(), v.data.as_str())),
                )?;
                writer.merge_archive(zip::ZipArchive::new(Cursor::new(public))?)?;
                Self::write_entries(
                    &mut writer,
                    self.files
                        .iter()
                        .skip_while(|(k, _)| *k < first)
                        .map(|(k, v)| (k.as_str(), v.data.as_str())),
                )?;
                return Ok(writer.finish()?.into_inner());
            }
            Self::zip_entries(self.files(), capacity)
        })
    }

    // Native releases already belong to one revision and one base URL. The
    // deployable archive renames assets, unlike a plain release download.
    pub fn native_archive(&self, build: impl FnOnce() -> Result<Vec<u8>>) -> Result<Bytes> {
        self.native.get_or_build(build)
    }

    pub fn zip(files: &crate::project::Site) -> Result<Vec<u8>> {
        // Limit spare capacity to the ZIP headers. Binary inputs are Base64,
        // but only their decoded payload belongs in the output allocation.
        let capacity = files
            .iter()
            .map(|(name, value)| {
                let payload = if crate::assets::mime(name).is_some() {
                    value.len() / 4 * 3
                } else {
                    value.len()
                };
                payload + 256
            })
            .sum();
        Self::zip_entries(
            files.iter().map(|(k, v)| (k.as_str(), v.as_str())),
            capacity,
        )
    }

    fn zip_entries<'a>(
        files: impl Iterator<Item = (&'a str, &'a str)>,
        capacity: usize,
    ) -> Result<Vec<u8>> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::with_capacity(capacity)));
        Self::write_entries(&mut writer, files)?;
        Ok(writer.finish()?.into_inner())
    }

    fn write_entries<'a>(
        writer: &mut ZipWriter<Cursor<Vec<u8>>>,
        files: impl Iterator<Item = (&'a str, &'a str)>,
    ) -> Result<()> {
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, asset) in files {
            writer.start_file(name, options)?;
            if crate::assets::mime(name).is_some() {
                // Decode directly into the ZIP, keeping memory bounded even
                // when one public image accounts for most of the download.
                let mut raw = base64::read::DecoderReader::new(asset.as_bytes(), &STANDARD);
                std::io::copy(&mut raw, writer)?;
            } else {
                writer.write_all(asset.as_bytes())?;
            }
        }
        Ok(())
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

    // Public assets are held by the shared checkout. Only charge additional
    // output buffers to a speculative build, including spare capacity.
    pub(crate) fn retained_bytes(&self) -> usize {
        self.files.values().map(|asset| asset.data.capacity()).sum()
    }

    pub fn files(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries()
            .map(|(name, file)| (name.as_str(), file.data.as_str()))
    }

    pub fn pin(&self, db: &Database, id: &str, rev: u64, mode: &str) -> Result<()> {
        let index: BTreeMap<_, _> = self.entries().map(|(k, v)| (k, v.hash())).collect();
        let manifest = serde_json::to_string(&index)?;
        let mut conn = crate::store::build_lock(db)?;
        let tx = conn.transaction()?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO pins VALUES(?,?,?,?)",
            params![id, rev, mode, manifest],
        )?;
        if inserted == 1 {
            let mut insert = tx.prepare_cached("INSERT OR IGNORE INTO assets VALUES(?,?)")?;
            let mut stored = tx.prepare_cached("SELECT 1 FROM assets WHERE hash=?")?;
            for (_, asset) in self.entries() {
                // Binding a large value copies it even if SQLite ignores the insert.
                if asset.bytes >= 256 * 1024 && stored.exists([asset.hash()])? {
                    continue;
                }
                insert.execute(params![asset.hash(), asset.data.as_str()])?;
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
        let manifest: Option<String> = lock(db)?
            .query_row(
                "SELECT manifest FROM pins WHERE id=? AND rev=? AND mode=?",
                params![id, rev, mode],
                |r| r.get(0),
            )
            .optional()?;
        let Some(manifest) = manifest else {
            return Ok(None);
        };
        // A pin is immutable. Read each payload once per encoding, then
        // release the shared journal before validating and decoding large files.
        let mut paths = BTreeMap::<_, Vec<_>>::new();
        for (name, hash) in serde_json::from_str::<Index>(&manifest)? {
            if only.is_none_or(|requested| name == requested) {
                let binary = crate::assets::mime(&name).is_some();
                paths.entry((hash, binary)).or_default().push(name);
            }
        }
        let mut rows = Vec::with_capacity(paths.len());
        {
            let conn = lock(db)?;
            let mut read = conn.prepare_cached("SELECT content FROM assets WHERE hash=?")?;
            for ((hash, _), names) in paths {
                let data = read.query_row([&hash], |r| r.get(0))?;
                rows.push((names, hash, data));
            }
        }
        let mut files = BTreeMap::new();
        for (mut names, hash, data) in rows {
            let Some(name) = names.pop() else { continue };
            let asset = Asset::restore(&name, hash, data)?;
            for alias in names {
                files.insert(alias, asset.clone());
            }
            files.insert(name, asset);
        }
        Ok(Some(Self {
            files: Arc::new(files),
            ..Self::default()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_budget_excludes_shared_public_files_and_counts_capacity() -> Result<()> {
        let mut output = String::with_capacity(100_000);
        output.push_str("generated");
        let expected = output.capacity();
        let mut release =
            Release::site(&BTreeMap::from([("index.html".into(), Arc::new(output))]))?;
        let public = Release::site(&BTreeMap::from([(
            "large.js".into(),
            Arc::new("a".repeat(2 << 20)),
        )]))?;
        release.add_public(&public);
        assert_eq!(release.retained_bytes(), expected);
        Ok(())
    }

    #[test]
    fn public_files_reuse_decoded_lengths_without_replacing_generated_files() -> Result<()> {
        let mut release = Release::site(&BTreeMap::from([(
            "index.html".into(),
            Arc::new("generated".into()),
        )]))?;
        let public = Release::site(&BTreeMap::from([
            ("index.html".into(), Arc::new("original".into())),
            ("icon.png".into(), Arc::new("AQI=".into())),
        ]))?;
        release.add_public(&public);
        assert_eq!(release.files["index.html"].data.as_str(), "generated");
        assert_eq!(release.manifest()["icon.png"]["bytes"], 2);
        assert_eq!(release.files.len(), 1);
        assert!(
            release
                .public
                .as_ref()
                .is_some_and(|map| Arc::ptr_eq(map, &public.files))
        );
        assert_eq!(
            release.files().map(|(name, _)| name).collect::<Vec<_>>(),
            ["icon.png", "index.html"]
        );
        assert_eq!(release.hash("icon.png")?, public.hash("icon.png")?);
        assert_eq!(release.delta(&BTreeMap::new())["icon.png"], "AQI=");
        Ok(())
    }

    #[test]
    fn pins_restore_same_content_in_either_encoding_and_order() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        std::fs::write(root.join("index.html"), "app")?;
        let project = crate::project::Project::open(root, "index.html".into())?;
        let db = crate::store::open(&project, crate::store::Storage::Local)?;

        // Both text values also parse as Base64. Insertion order must not
        // decide the representation served for any particular path.
        let mut release = Release::site(&BTreeMap::from([
            ("a.png".into(), Arc::new(STANDARD.encode("YWJj"))),
            ("a.txt".into(), Arc::new("abcd".into())),
            ("b.txt".into(), Arc::new("abcd".into())),
            ("b.png".into(), Arc::new(STANDARD.encode("YWJj"))),
        ]))?;
        let public = Release::site(&BTreeMap::from([
            ("z.txt".into(), Arc::new("YWJj".into())),
            ("z.png".into(), Arc::new(STANDARD.encode("abcd"))),
            ("icon.png".into(), Arc::new(STANDARD.encode([0, 255]))),
        ]))?;
        release.add_public(&public);
        release.pin(&db, "w", 1, "client")?;
        let hashes = Release::index(&db, "w", 1, "client")?;
        assert_eq!(hashes["a.png"], hashes["z.txt"]);
        assert_eq!(hashes["a.txt"], hashes["z.png"]);
        let loaded = Release::pinned(&db, "w", 1, "client", None)?
            .ok_or_else(|| anyhow::anyhow!("missing pin"))?;
        assert_eq!(loaded.shared_files(), release.shared_files());
        for (a, b) in [("a.txt", "b.txt"), ("a.png", "b.png")] {
            assert!(Arc::ptr_eq(&loaded.files[a].data, &loaded.files[b].data));
        }
        assert_eq!(loaded.manifest(), release.manifest());
        assert_eq!(loaded.archive()?, release.archive()?);
        loaded.pin(&db, "w", 1, "client")?;
        let only = Release::pinned(&db, "w", 1, "client", Some("z.png"))?
            .ok_or_else(|| anyhow::anyhow!("missing pin"))?;
        assert_eq!(only.files().count(), 1);
        assert_eq!(only.asset("z.png"), public.asset("z.png"));
        assert_eq!(only.manifest()["z.png"]["bytes"], 4);
        Ok(())
    }

    #[test]
    fn public_zip_reuses_one_sorted_run_only_after_a_second_export() -> Result<()> {
        let public = Release::site(&BTreeMap::from([
            (
                "img/a.png".into(),
                Arc::new(STANDARD.encode(vec![7; 160 * 1024])),
            ),
            ("img/b.png".into(), Arc::new(STANDARD.encode([1, 2]))),
        ]))?;
        for i in 0..3 {
            let mut release = Release::site(&BTreeMap::from([
                ("assets/app.js".into(), Arc::new(format!("revision={i}"))),
                ("index.html".into(), Arc::new("home".into())),
            ]))?;
            release.add_public(&public);
            let bytes = release.archive()?;
            assert_eq!(bytes.as_ref(), Release::zip(&release.shared_files())?);
            assert_eq!(public.archive.cached().is_some(), i != 0);
        }
        for path in ["img/a.png", "img/ab.txt"] {
            let mut release =
                Release::site(&BTreeMap::from([(path.into(), Arc::new("AAAA".into()))]))?;
            release.add_public(&public);
            assert!(release.public_zip()?.is_none());
            assert_eq!(
                release.archive()?.as_ref(),
                Release::zip(&release.shared_files())?
            );
        }
        Ok(())
    }

    #[test]
    fn concurrent_downloads_share_the_repeated_build() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let archive = Archive::default();
        let builds = AtomicUsize::new(0);
        let downloaded = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let bytes = archive
                        .get_or_build(|| {
                            builds.fetch_add(1, Ordering::Relaxed);
                            Ok(vec![1, 2, 3])
                        })
                        .unwrap();
                    downloaded.wait();
                    assert_eq!(bytes.as_ref(), &[1, 2, 3]);
                });
            }
        });
        assert_eq!(builds.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn zip_defers_text_hashes_until_a_consumer_needs_them() -> Result<()> {
        let files = BTreeMap::from([
            (
                "app.js".into(),
                Arc::new("const message='🎨';".repeat(65536)),
            ),
            ("index.html".into(), Arc::new("hello".into())),
            ("icon.png".into(), Arc::new("AQI=".into())),
        ]);
        let release = Release::site(&files)?;
        assert_eq!(release.archive()?.as_ref(), Release::zip(&files)?);
        assert!(release.files["app.js"].hash.get().is_none());
        assert!(release.files["index.html"].hash.get().is_none());
        let expected = blake3::hash(files["app.js"].as_bytes())
            .to_hex()
            .to_string();
        assert_eq!(release.hash("app.js")?, expected);
        assert!(release.files["app.js"].hash.get().is_some());
        assert!(release.files["index.html"].hash.get().is_none());
        assert_eq!(release.manifest()["app.js"]["hash"], expected);
        assert_eq!(
            release.manifest()["icon.png"]["hash"],
            blake3::hash(&[1, 2]).to_hex().as_str()
        );
        let known = BTreeMap::from([("app.js".into(), expected)]);
        assert_eq!(release.delta(&known).len(), 2);
        Ok(())
    }

    #[test]
    fn zip_streams_large_binary_with_padding() -> Result<()> {
        let data = vec![0xab; (2 << 20) + 2];
        let files = BTreeMap::from([("media.png".into(), Arc::new(STANDARD.encode(&data)))]);
        let release = Release::site(&files)?;
        assert_eq!(release.files["media.png"].bytes, data.len());
        assert_eq!(
            release.files["media.png"].hash(),
            blake3::hash(&data).to_hex().as_str()
        );
        let mut zip = zip::ZipArchive::new(Cursor::new(Release::zip(&files)?))?;
        let mut decoded = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name("media.png")?, &mut decoded)?;
        assert_eq!(decoded, data);
        Ok(())
    }

    #[test]
    fn overlapping_large_transfers_share_only_in_flight_bytes() -> Result<()> {
        let archive = Archive::default();
        let first = archive.get_or_build(|| Ok(vec![9; (4 << 20) + 1]))?;
        let other = archive.get_or_build(|| anyhow::bail!("duplicate ZIP"))?;
        assert_eq!(first.as_ptr(), other.as_ptr());
        drop(first);
        drop(other);
        assert!(archive.bytes.get().is_none());
        assert_eq!(archive.get_or_build(|| Ok(vec![42]))?.as_ref(), [42]);
        Ok(())
    }

    #[test]
    fn prepared_zip_keeps_exact_bytes_within_the_shared_limit() -> Result<()> {
        let files = BTreeMap::from([("index.html".into(), Arc::new("ready".into()))]);
        let release = Release::site(&files)?;
        release.prepare_zip()?;
        let cached = release
            .archive
            .cached()
            .ok_or_else(|| anyhow::anyhow!("missing ZIP"))?;
        assert_eq!(cached.as_ptr(), release.archive()?.as_ptr());
        assert_eq!(cached.as_ref(), Release::zip(&files)?);
        Ok(())
    }

    #[test]
    fn pressure_limits_repacking_until_the_reader_drops() -> Result<()> {
        let files = BTreeMap::from([("large.js".into(), Arc::new("x".repeat(5 << 20)))]);
        let release = Release::site(&files)?;
        assert!(release.bounded_archive(16)?.is_none());
        let bytes = release.bounded_archive(64)?.expect("bounded download");
        assert_eq!(bytes.as_ref(), Release::zip(&files)?);
        assert!(release.bounded_archive(64)?.is_none());
        drop(bytes);
        assert!(release.bounded_archive(64)?.is_some());
        assert!(release.archive.cached().is_none());
        Ok(())
    }

    #[test]
    fn oversized_archives_stay_transient() -> Result<()> {
        let release = Release::site(&BTreeMap::from([(
            "large.js".into(),
            Arc::new("x".repeat(4 << 20)),
        )]))?;
        release.prepare_zip()?;
        assert!(
            release
                .archive
                .in_flight
                .lock()
                .is_ok_and(|slot| slot.is_none())
        );
        for _ in 0..2 {
            assert!(release.archive()?.len() > 4 << 20);
        }
        assert!(release.archive.bytes.get().is_none());
        Ok(())
    }

    #[test]
    fn repeated_zip_reuses_bytes_until_assets_change() -> Result<()> {
        let release = Release::site(&BTreeMap::from([(
            "index.html".into(),
            Arc::new("hello".into()),
        )]))?;
        let first = release.archive()?;
        assert!(release.archive.bytes.get().is_none());
        let repeated = release.archive()?;
        assert_eq!(first, repeated);
        assert_eq!(repeated.as_ptr(), release.archive()?.as_ptr());

        let mut extended = release.clone();
        extended.add_assets(&BTreeMap::from([(
            "icon.png".into(),
            Arc::new("AP8B".into()),
        )]))?;
        let next = extended.archive()?;
        assert_ne!(next, repeated);
        assert_eq!(repeated.as_ptr(), release.archive()?.as_ptr());
        let mut zip = zip::ZipArchive::new(Cursor::new(next))?;
        let mut icon = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name("icon.png")?, &mut icon)?;
        assert_eq!(icon, [0, 255, 1]);
        Ok(())
    }
}
