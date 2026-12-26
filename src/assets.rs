// Binary assets are immutable for a session. Keep one shared map outside the draft.
use crate::project::Site;
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{borrow::Cow, fs, path::Path, sync::Arc};

pub fn mime(name: &str) -> Option<&'static str> {
    Some(match name.rsplit('.').next()? {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

pub fn bytes<'a>(name: &str, data: &'a str) -> Result<Cow<'a, [u8]>> {
    if mime(name).is_some() {
        return Ok(Cow::Owned(STANDARD.decode(data)?));
    }
    Ok(Cow::Borrowed(data.as_bytes()))
}

pub fn load(root: &Path, entry: &str) -> Result<Site> {
    fn scan(root: &Path, dir: &Path, files: &mut Site, total: &mut u64) -> Result<()> {
        if dir.is_symlink() || !dir.is_dir() {
            return Ok(());
        }
        for child in fs::read_dir(dir)? {
            let child = child?;
            let name = child.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.')
                || matches!(name, "target" | "dist" | "node_modules" | "public")
            {
                continue;
            }
            let path = child.path();
            if child.file_type()?.is_dir() {
                if !crate::bundle::is_output(root, &path) {
                    scan(root, &path, files, total)?;
                }
                continue;
            }
            if !child.file_type()?.is_file() {
                continue;
            }
            let binary = mime(name).is_some();
            if !(binary || root.ends_with("public") && name.ends_with(".svg")) {
                continue;
            }
            *total += child.metadata()?.len();
            ensure!(*total <= 64 << 20, "public assets exceed 64 MiB");
            let key = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            let content = if binary {
                STANDARD.encode(fs::read(&path)?)
            } else {
                fs::read_to_string(&path)?
            };
            files.insert(key, Arc::new(content));
        }
        Ok(())
    }
    let mut files = Site::new();
    let mut size = 0;
    let dir = root.join("public");
    scan(&dir, &dir, &mut files, &mut size)?;
    if entry.ends_with(".html") {
        scan(root, root, &mut files, &mut size)?;
    }
    Ok(files)
}
