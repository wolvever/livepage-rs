// A first page is an immutable production build. The first source change switches
// to the live development server. Do not put /site/ URLs into a release archive.
use crate::project::{Project, Site, ViteConfig};
use anyhow::{Result, ensure};
use std::{fs, io::Write, path::Path};

const DIR: &str = ".livepage-cache";
const LIMIT: u64 = 64 << 20;

fn key(root: &Path, files: &Site) -> Option<blake3::Hash> {
    let mut hash = blake3::Hasher::new();
    hash.update(include_bytes!("../scripts/site.mjs"));
    hash.update(include_bytes!("../scripts/snapshot.mjs"));
    let deps = root.join("node_modules").canonicalize().ok()?;
    if !files.keys().any(|k| {
        matches!(
            k.as_str(),
            "pnpm-lock.yaml" | "package-lock.json" | "yarn.lock" | "bun.lock"
        )
    }) {
        return None;
    }
    hash.update(deps.as_os_str().as_encoded_bytes());
    hash.update(&serde_json::to_vec(&crate::project::environment()).ok()?);
    for (name, data) in files {
        for part in [name.as_bytes(), data.as_bytes()] {
            hash.update(&part.len().to_le_bytes()).update(part);
        }
    }
    Some(hash.finalize())
}

pub fn prepare(
    project: &Project,
    layer: Option<&Path>,
    usage: crate::cache::Usage,
) -> Result<(usize, usize)> {
    let dir = project.root.join(DIR);
    ensure!(!dir.is_symlink(), "symlinked template cache");
    let sources = project.checkout();
    if matches!(usage, crate::cache::Usage::Reuse)
        && let Some(page) = read(&project.root, &sources)
    {
        if let Some(path) = layer {
            write_layer(path, &sources)?;
        }
        return Ok((0, page.len()));
    }
    let id = key(&project.root, &sources).ok_or_else(|| {
        anyhow::anyhow!("prepare requires installed dependencies and an app lockfile")
    })?;
    let files = project.vite("/site/", ViteConfig::Project)?;
    let bytes = serde_json::to_vec(&files)?;
    ensure!(
        u64::try_from(bytes.len())? <= LIMIT,
        "prepared site exceeds 64 MiB"
    );
    fs::create_dir_all(&dir)?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    file.write_all(id.as_bytes())?;
    file.write_all(blake3::hash(&bytes).as_bytes())?;
    file.write_all(&bytes)?;
    if let Some(path) = layer {
        write_layer(path, &sources)?;
    }
    file.persist(dir.join("vite-page"))?;
    Ok((files.len(), 0))
}

fn write_layer(path: &Path, sources: &Site) -> Result<()> {
    // Prepare the lower tree once. The pod mounts one private writable
    // overlay per worker. Nothing in this tree points at a user's checkout.
    let parent = path
        .parent()
        .filter(|s| !s.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure!(
        !path.exists() && !path.is_symlink(),
        "choose a new layer path"
    );
    let staging = tempfile::tempdir_in(parent)?;
    let mut index = std::collections::BTreeMap::new();
    for (name, data) in sources {
        let bytes = crate::assets::bytes(name, data)?;
        let target = staging.path().join(name);
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir)?
        }
        fs::write(target, &bytes)?;
        index.insert(name, crate::project::sha256(data));
    }
    fs::write(
        staging.path().join(".livepage-layer"),
        serde_json::to_vec(&index)?,
    )?;
    fs::rename(staging.path(), path)?;
    Ok(())
}

pub fn read(root: &Path, files: &Site) -> Option<Site> {
    let dir = root.join(DIR);
    let path = dir.join("vite-page");
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > LIMIT + 64 || dir.is_symlink() {
        return None;
    }
    let data = fs::read(path).ok()?;
    let (header, bytes) = data.split_at_checked(64)?;
    if header[..32] != *key(root, files)?.as_bytes()
        || header[32..] != *blake3::hash(bytes).as_bytes()
    {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}
