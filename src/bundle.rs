// Keep file writes in the CLI. The preview server returns a single immutable archive.
use crate::{
    project::{Project, ViteConfig},
    release::Release,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use zip::ZipArchive;

pub fn archive(project: &mut Project, options: &Value) -> Result<Vec<u8>> {
    let base = options["baseUrl"].as_str().unwrap_or("./");
    ensure!(
        (base.starts_with('/')
            || base.starts_with("./")
            || base.starts_with("https://")
            || base.starts_with("http://"))
            && !base.contains(['"', '\'', '<', '>', '?', '#', '\\'])
            && !base.contains(char::is_whitespace),
        "use a path or HTTP URL for --base"
    );
    let base = if base.ends_with('/') {
        base.to_owned()
    } else {
        format!("{base}/")
    };
    let rev = project.graph.draft.revision;
    if options["vite"] == true
        || options["web"] == true
        || project.frame.as_ref().is_some_and(|f| f.vite)
    {
        ensure!(
            options["vite"] != true || options["web"] != true,
            "choose web or vite"
        );
        return project
            .vite_release(
                &base,
                if options["web"] == true {
                    ViteConfig::Web
                } else {
                    ViteConfig::Project
                },
            )?
            .archive();
    }
    let output = project.output(rev, "client")?;
    let native = project.frame.as_ref().is_some_and(|f| f.site.is_none());
    if !native && base == "./" {
        return output.archive();
    }
    let mut files = output.shared_files();
    let mut html = files.remove("index.html").context("missing index.html")?;
    if native {
        for (name, stem, ext) in [
            ("vendor.js", "vendor", "js"),
            ("app.js", "app", "js"),
            ("style.css", "style", "css"),
        ] {
            let file = files.remove(name).context("missing application asset")?;
            let path = format!("assets/{stem}-{}.{ext}", &output.hash(name)?[..16]);
            *Arc::make_mut(&mut html) =
                html.replace(&format!("./{name}"), &format!("{base}{path}"));
            ensure!(
                files.insert(path, file).is_none(),
                "conflicting public asset"
            );
        }
    } else {
        let tag = format!(r#"<base href="{base}">"#);
        let source = if html.contains("<head>") {
            html.replacen("<head>", &format!("<head>{tag}"), 1)
        } else {
            format!("{tag}{html}")
        };
        html = Arc::new(source);
    }
    files.insert("index.html".into(), html);
    Release::zip(&files)
}

fn write(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(data)?;
    tmp.persist(path)?;
    Ok(())
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Target {
    Directory,
    Zip,
}

// Track custom in-project outputs outside the deployment tree. One marker per
// path lets separate CLI processes register different outputs concurrently.
fn marker(project: &Path, relative: &Path) -> PathBuf {
    let key = blake3::hash(relative.as_os_str().as_encoded_bytes());
    project
        .join(".livepage/outputs")
        .join(key.to_hex().as_str())
}

pub fn is_output(project: &Path, dir: &Path) -> bool {
    dir.strip_prefix(project)
        .is_ok_and(|p| !p.as_os_str().is_empty() && marker(project, p).is_file())
}

fn register(project: &Path, out: &Path) -> Result<()> {
    let Ok(relative) = out.strip_prefix(project) else {
        return Ok(());
    };
    ensure!(
        !relative.as_os_str().is_empty()
            && relative != Path::new("src")
            && !["public", "node_modules", ".livepage", ".livepage-cache"]
                .iter()
                .any(|p| relative.starts_with(p)),
        "choose a separate output directory"
    );
    if relative.starts_with("dist") || relative.starts_with("target") || is_output(project, out) {
        return Ok(());
    }
    let dir = project.join(".livepage");
    ensure!(
        !dir.is_symlink() && !dir.join("outputs").is_symlink(),
        "symlink in output registry"
    );
    write(
        &marker(project, relative),
        relative.as_os_str().as_encoded_bytes(),
    )
}

pub fn save(data: Vec<u8>, project: &Path, out: &Path, target: Target) -> Result<Value> {
    if target == Target::Zip {
        ensure!(
            out.extension().is_some_and(|e| e == "zip"),
            "--zip needs a .zip file"
        );
        write(out, &data)?;
        return Ok(json!({"output":out,"bytes":data.len(),"changed":1}));
    }
    ensure!(!out.is_symlink(), "output directory is a symlink");
    fs::create_dir_all(out)?;
    let root = out.canonicalize()?;
    ensure!(
        root != std::env::current_dir()?,
        "choose a separate output directory"
    );
    let mut archive = ZipArchive::new(Cursor::new(data))?;
    register(project, &root)?;
    let mut changed = 0;
    let mut total = 0usize;
    // Write the HTML last so its asset URLs are ready when the document changes.
    let mut names: Vec<_> = archive
        .file_names()
        .map(|s| s.map(|name| name.into_owned()))
        .collect::<zip::result::ZipResult<_>>()?;
    names.sort_by_key(|name| name == "index.html");
    for name in &names {
        let entry = archive.by_name(name)?;
        let relative = entry.enclosed_name().context("unsafe bundle path")?;
        ensure!(
            relative
                .components()
                .all(|p| matches!(p, std::path::Component::Normal(_))),
            "unsafe bundle path"
        );
        let mut path = root.clone();
        for part in relative.components() {
            path.push(part);
            ensure!(!path.is_symlink(), "symlink in output path");
        }
        let mut bytes = Vec::new();
        entry.take((128 << 20) + 1).read_to_end(&mut bytes)?;
        total += bytes.len();
        ensure!(total <= 128 << 20, "bundle exceeds 128 MiB");
        if fs::read(&path).is_ok_and(|old| old == bytes) {
            continue;
        }
        write(&path, &bytes)?;
        changed += 1;
    }
    Ok(json!({"output":out,"files":names.len(),"bytes":total,"changed":changed}))
}
