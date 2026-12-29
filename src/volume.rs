// Checkout reads and cache publication share the same storage boundary.
// Journal and session writes must bypass the cache.
mod checkout;
pub use checkout::Checkout;
pub use std::fs::{File, FileType, Metadata, copy};
#[cfg(not(feature = "bench-nfs"))]
pub use std::fs::{
    canonicalize, create_dir_all, metadata, read, read_dir, read_to_string, remove_file, rename,
    symlink_metadata, write,
};
use std::{
    io::{self, Write},
    path::Path,
};

#[cfg(feature = "bench-nfs")]
pub use crate::nfs::{
    canonicalize, create_dir_all, metadata, read, read_dir, read_to_string, remove_file, rename,
    symlink_metadata, try_exists, write,
};

#[cfg(not(feature = "bench-nfs"))]
pub fn try_exists(path: &Path) -> io::Result<bool> {
    path.try_exists()
}

pub fn is_file(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|m| m.is_file())
}
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|m| m.is_dir())
}
pub fn is_symlink(path: impl AsRef<Path>) -> bool {
    symlink_metadata(path).is_ok_and(|m| m.is_symlink())
}
pub fn present(path: &Path) -> bool {
    try_exists(path).unwrap_or(false)
}

// Cache files are replaceable. Treat a missing, oversized or non-regular
// entry as a miss. Each consumer still verifies its own digest and format.
pub fn cache_bytes(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let meta = symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    read(path).ok()
}

pub fn open(path: &Path) -> io::Result<impl io::Read + '_> {
    #[cfg(feature = "bench-nfs")]
    crate::nfs::meta(path, "open");
    let file = File::open(path)?;
    #[cfg(feature = "bench-nfs")]
    let file = crate::nfs::Reader(file, path);
    Ok(file)
}

// Rebuildable caches may replace an entry. Published snapshots must be
// durable before publication and must never replace an existing object.
pub enum Publish {
    Cache,
    New,
}
pub fn publish(path: &Path, parts: &[&[u8]], policy: Publish) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    #[cfg(feature = "bench-nfs")]
    crate::nfs::meta(path, "create");
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    for data in parts {
        file.write_all(data)?;
        #[cfg(feature = "bench-nfs")]
        crate::nfs::transfer(path, crate::nfs::Direction::Write, data.len());
    }
    if matches!(policy, Publish::New) {
        #[cfg(feature = "bench-nfs")]
        crate::nfs::meta(path, "sync");
        file.as_file().sync_all()?;
    }
    #[cfg(feature = "bench-nfs")]
    crate::nfs::meta(path, "publish");
    match policy {
        Publish::New => file.persist_noclobber(path),
        Publish::Cache => file.persist(path),
    }
    .map_err(|e| e.error)?;
    Ok(())
}
