// Binary assets are immutable for a session. Keep one shared map outside the draft.
use crate::project::Site;
use crate::volume as fs;
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{borrow::Cow, path::Path, sync::Arc};

pub fn mime(name: &str) -> Option<&'static str> {
    Some(match name.rsplit('.').next()? {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

pub fn document(name: &str) -> bool {
    name.ends_with(".html") || name.ends_with(".htm")
}

pub fn text_mime(name: &str) -> Option<&'static str> {
    Some(match name.rsplit('.').next()? {
        "html" | "htm" => "text/html; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "webmanifest" => "application/manifest+json",
        "json" => "application/json",
        "csv" => "text/csv",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "js" | "mjs" => "text/javascript",
        _ => return None,
    })
}

pub fn bytes<'a>(name: &str, data: &'a str) -> Result<Cow<'a, [u8]>> {
    if mime(name).is_some() {
        return Ok(Cow::Owned(STANDARD.decode(data)?));
    }
    Ok(Cow::Borrowed(data.as_bytes()))
}

pub fn load(
    root: &Path,
    entry: &str,
    index: &mut crate::manifest::Manifest,
) -> Result<(Site, Site)> {
    fn scan(
        root: &Path,
        dir: &Path,
        files: &mut Site,
        total: &mut u64,
        index: &mut crate::manifest::Manifest,
    ) -> Result<()> {
        if fs::is_symlink(dir) || !fs::is_dir(dir) {
            return Ok(());
        }
        for child in index.entries(dir)? {
            let (file_name, kind) = child?;
            let Some(name) = file_name.to_str() else {
                continue;
            };
            if name.starts_with('.')
                || matches!(name, "target" | "dist" | "node_modules" | "public")
            {
                continue;
            }
            let path = dir.join(&file_name);
            if kind.is_dir() {
                if !index.is_output(root, &path) {
                    scan(root, &path, files, total, index)?;
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let binary = mime(name).is_some();
            if !(binary || root.ends_with("public") && text_mime(name).is_some()) {
                continue;
            }
            let meta = fs::symlink_metadata(&path)?;
            if !meta.is_file() {
                continue;
            }
            *total += meta.len();
            ensure!(*total <= 64 << 20, "public assets exceed 64 MiB");
            let key = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            let name = if root.ends_with("public") {
                format!("public/{key}")
            } else {
                key.clone()
            };
            let content = index.get(&name, &meta, || {
                if binary {
                    fs::read(&path).map(|bytes| STANDARD.encode(bytes))
                } else {
                    fs::read_to_string(&path)
                }
            })?;
            files.insert(key, content);
        }
        Ok(())
    }
    let mut files = Site::new();
    let mut size = 0;
    let dir = root.join("public");
    scan(&dir, &dir, &mut files, &mut size, index)?;
    let mut inputs: Site = files
        .iter()
        .map(|(path, data)| (format!("public/{path}"), Arc::clone(data)))
        .collect();
    if document(entry) {
        let mut local = Site::new();
        scan(root, root, &mut local, &mut size, index)?;
        files.extend(local.clone());
        inputs.extend(local);
    }
    Ok((files, inputs))
}
