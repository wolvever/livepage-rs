// Trusted starters only. Keep all writable source and Vite caches private.
use anyhow::{Context, Result, ensure};
use std::{env, fs, path::Path};

fn sources(root: &Path, dest: &Path) -> Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let key = name.to_string_lossy();
        if matches!(
            key.as_ref(),
            ".git" | "node_modules" | "dist" | ".livepage" | ".livepage-cache"
        ) || key.starts_with(".env")
            || key == ".npmrc"
        {
            continue;
        }
        let target = dest.join(&name);
        let kind = entry.file_type()?;
        if kind.is_dir() {
            fs::create_dir(&target)?;
            sources(&entry.path(), &target)?;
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
    sources(root, path)?;
    #[cfg(unix)]
    {
        let deps = root.join("node_modules");
        if deps.is_dir() {
            packages(&deps, &path.join("node_modules"))?;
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
