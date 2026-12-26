// Non-editable inputs belong to the template. Keep them out of the public site.
use crate::{assets, project::Site};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{fs, path::Path, sync::Arc};

pub fn project_file(name: &str) -> bool {
    matches!(
        name,
        "package.json"
            | "package-lock.json"
            | "yarn.lock"
            | "pnpm-lock.yaml"
            | "pnpm-workspace.yaml"
            | "bun.lock"
            | "components.json"
            | "biome.json"
    ) || name.starts_with("tsconfig") && name.ends_with(".json")
        || [
            "vite.config.",
            "tailwind.config.",
            "postcss.config.",
            "eslint.config.",
        ]
        .iter()
        .any(|p| name.starts_with(p))
            && matches!(
                name.rsplit('.').next(),
                Some("js" | "ts" | "mjs" | "cjs" | "mts" | "cts")
            )
}

pub enum Scope {
    Graph,
    Checkout,
}

pub fn capture(root: &Path, entry: &str, scope: Scope) -> Result<Site> {
    fn read(root: &Path, dir: &Path, entry: &str, files: &mut Site, size: &mut u64) -> Result<()> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            let name = item.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') {
                continue;
            }
            let kind = item.file_type()?;
            if kind.is_dir()
                && (root != dir || name == "src")
                && !matches!(name, "node_modules" | "dist" | "target" | "public")
            {
                read(root, &path, entry, files, size)?;
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let binary = assets::mime(name).is_some();
            let include = if dir == root {
                project_file(name) || entry.starts_with("src/") && assets::document(name)
            } else {
                binary
                    || matches!(
                        name.rsplit('.').next(),
                        Some("json" | "scss" | "sass" | "less" | "mdx" | "mts" | "cjs")
                    )
                    || name.ends_with(".d.ts")
            };
            if !include {
                continue;
            }
            *size += item.metadata()?.len();
            ensure!(
                *size <= 64 << 20 && files.len() < 16384,
                "project input limit exceeded"
            );
            let key = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            let data = if binary {
                STANDARD.encode(fs::read(&path)?)
            } else {
                fs::read_to_string(&path)?
            };
            files.insert(key, Arc::new(data));
        }
        Ok(())
    }
    let mut files = Site::new();
    // Keep a graph-only build independent of the checkout's file count.
    if matches!(scope, Scope::Graph) {
        for ext in ["js", "mjs", "cjs", "ts", "mts", "cts"] {
            let name = format!("vite.config.{ext}");
            let path = root.join(&name);
            if !path.is_symlink() && path.is_file() {
                ensure!(
                    path.metadata()?.len() <= 4 << 20,
                    "Vite config exceeds 4 MiB"
                );
                files.insert(name, Arc::new(fs::read_to_string(path)?));
                break;
            }
        }
    } else {
        read(root, root, entry, &mut files, &mut 0)?;
    }
    Ok(files)
}

pub fn configured(files: &Site) -> bool {
    files.iter().any(|(name, text)| {
        name.starts_with("vite.config.")
            && !name.contains(".dev.")
            && (text
                .match_indices("define")
                .any(|(i, _)| text[i + 6..].trim_start().starts_with(':'))
                || text.contains("rolldownOptions")
                || text.contains("rollupOptions")
                || text.contains("transformIndexHtml")
                || text.contains("resolveId("))
    })
}
