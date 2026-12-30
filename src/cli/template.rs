// Trusted starters only. Keep all writable source and Vite caches private.
use crate::inputs::dotenv;
use anyhow::{Context, Result, ensure};
use std::{env, fs, path::Path};

fn sources(root: &Path, dest: &Path, top: &Path) -> Result<()> {
    let client = std::cell::LazyCell::new(|| {
        let path = root.join("package.json");
        if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return dotenv::Client::Vite;
        }
        if fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|pkg| {
                ["dependencies", "devDependencies"]
                    .iter()
                    .any(|&key| pkg[key]["@tarojs/taro"].is_string())
            })
        {
            dotenv::Client::Taro
        } else {
            dotenv::Client::Vite
        }
    });
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let key = name.to_string_lossy();
        if key.starts_with(".env") {
            if root == top
                && dotenv::FILES.contains(&key.as_ref())
                && let Some(public) = dotenv::read(&entry.path(), &key, *client)?
            {
                fs::write(dest.join(&name), public)?;
            }
            continue;
        }
        if matches!(
            key.as_ref(),
            ".git" | "node_modules" | "dist" | ".livepage" | ".livepage-cache"
        ) || key == ".npmrc"
        {
            continue;
        }
        let target = dest.join(&name);
        let kind = entry.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&target)?;
            sources(&entry.path(), &target, top)?;
        } else {
            ensure!(kind.is_file(), "unsupported template entry {key}");
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn packages(root: &Path, dest: &Path) -> Result<()> {
    fs::create_dir(dest)?;
    for item in fs::read_dir(root)? {
        let item = item?;
        let name = item.file_name();
        let key = name.to_string_lossy();
        if key.starts_with('.') && key != ".bin" {
            continue;
        }
        let target = dest.join(&name);
        if (key.starts_with('@') || key == ".bin") && item.file_type()?.is_dir() {
            packages(&item.path(), &target)?;
        } else {
            std::os::unix::fs::symlink(item.path(), target)?;
        }
    }
    Ok(())
}

pub(super) fn create(name: &str, dest: &str) -> Result<()> {
    let mut root = Path::new(name).to_path_buf();
    if root.components().count() == 1
        && !root.exists()
        && let Some(dir) = env::var_os("LIVEPAGE_TEMPLATES")
    {
        root = Path::new(&dir).join(name);
    }
    let root = root
        .canonicalize()
        .context("template directory not found")?;
    ensure!(root.is_dir(), "expected a template directory");
    let path = Path::new(dest);
    let parent = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    ensure!(
        !parent.starts_with(&root),
        "choose a destination outside the template"
    );
    fs::create_dir(path).context("choose an unused project path")?;
    let result = populate(&root, path);
    if result.is_err()
        && let Err(error) = fs::remove_dir_all(path)
    {
        return result.with_context(|| {
            format!(
                "could not remove partial project {}: {error}",
                path.display()
            )
        });
    }
    result
}
fn populate(root: &Path, path: &Path) -> Result<()> {
    sources(root, path, root)?;
    #[cfg(unix)]
    {
        let deps = root.join("node_modules");
        if deps.is_dir() {
            let target = path.join("node_modules");
            packages(&deps, &target)?;
            // Keep the managed install identity without sharing writable metadata.
            let marker = deps.join(".livepage-deps");
            if marker.symlink_metadata().is_ok_and(|m| m.is_file()) {
                fs::copy(marker, target.join(".livepage-deps"))?;
            }
        }
        if root.join(".livepage/cache").is_dir() {
            fs::create_dir(path.join(".livepage"))?;
            fs::write(
                path.join(".livepage/starter"),
                root.to_str().context("expected UTF-8 template path")?,
            )?;
        }
    }
    Ok(())
}
