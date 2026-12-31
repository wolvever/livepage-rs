// Keep file writes in the CLI. The preview server returns a single immutable archive.
use crate::{
    project::{Project, ViteConfig},
    release::Release,
};
use anyhow::{Context, Result, ensure};
use axum::body::Bytes;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use zip::ZipArchive;

fn target(project: &Project, options: &Value) -> Result<(String, Option<ViteConfig>)> {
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
    if options["vite"] == true
        || options["web"] == true
        || project.frame.as_ref().is_some_and(|f| f.vite)
    {
        ensure!(
            options["vite"] != true || options["web"] != true,
            "choose web or vite"
        );
        let preset = if options["web"] == true {
            ViteConfig::Web
        } else {
            ViteConfig::Project
        };
        return Ok((base, Some(preset)));
    }
    Ok((base, None))
}

// A read-only lookup must never wait for or initiate a compiler.
pub(crate) fn existing(project: &Project, options: &Value) -> Result<Option<Arc<Release>>> {
    let (base, preset) = target(project, options)?;
    Ok(project
        .frame
        .as_ref()
        .filter(|frame| frame.revision == project.graph.draft.revision && !frame.incomplete)
        .and_then(|frame| frame.built(&base, preset?)))
}

pub fn archive(project: &mut Project, options: &Value) -> Result<Bytes> {
    let (base, preset) = target(project, options)?;
    if let Some(preset) = preset {
        return project.vite_release(&base, preset)?.archive();
    }
    let rev = project.graph.draft.revision;
    let output = project.output_at(rev, "client", &base)?;
    let native = project.frame.as_ref().is_some_and(|f| f.site.is_none());
    if !native && base == "./" {
        return output.archive();
    }
    let deployment = || -> Result<Vec<u8>> {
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
                html = Arc::new(html.replace(&format!("./{name}"), &format!("{base}{path}")));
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
    };
    if native {
        output.native_archive(deployment)
    } else {
        deployment().map(Bytes::from)
    }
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
        .is_ok_and(|p| !p.as_os_str().is_empty() && crate::volume::is_file(marker(project, p)))
}

fn register(project: &Path, out: &Path) -> Result<()> {
    let Ok(relative) = out.strip_prefix(project) else {
        return Ok(());
    };
    ensure!(
        !relative.as_os_str().is_empty()
            && relative != Path::new("src")
            && !["public", "node_modules", ".livepage"]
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

// Compare actual bytes rather than trusting an old ZIP index or timestamps.
// Bound memory even if a previous output is much larger than its replacement.
fn unchanged(path: &Path, data: &[u8], meta: Option<&fs::Metadata>) -> bool {
    if !meta.is_some_and(|m| m.is_file() && m.len() == data.len() as u64) {
        return false;
    }
    let Ok(mut file) = crate::volume::open(path) else {
        return false;
    };
    let mut buf = [0; 32768];
    data.chunks(buf.len()).all(|chunk| {
        let old = &mut buf[..chunk.len()];
        file.read_exact(old).is_ok() && old == chunk
    }) && matches!(file.read(&mut buf[..1]), Ok(0))
}

pub fn save(data: Bytes, project: &Path, out: &Path, target: Target) -> Result<Value> {
    if target == Target::Zip {
        ensure!(
            out.extension().is_some_and(|e| e == "zip"),
            "--zip needs a .zip file"
        );
        let meta = crate::volume::symlink_metadata(out).ok();
        let changed = !unchanged(out, &data, meta.as_ref());
        if changed {
            write(out, &data)?;
        }
        return Ok(json!({"output":out,"bytes":data.len(),"changed":usize::from(changed)}));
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
    let mut bytes = Vec::new();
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
        let mut meta = None;
        for part in relative.components() {
            path.push(part);
            meta = crate::volume::symlink_metadata(&path).ok();
            ensure!(
                !meta.as_ref().is_some_and(fs::Metadata::is_symlink),
                "symlink in output path"
            );
        }
        bytes.clear();
        entry.take((128 << 20) + 1).read_to_end(&mut bytes)?;
        total += bytes.len();
        ensure!(total <= 128 << 20, "bundle exceeds 128 MiB");
        if unchanged(&path, &bytes, meta.as_ref()) {
            continue;
        }
        write(&path, &bytes)?;
        changed += 1;
    }
    Ok(json!({"output":out,"files":names.len(),"bytes":total,"changed":changed}))
}

// The project's build tool already decided which bytes to deploy. Stream them
// to a sibling temporary file, then publish the complete central directory.
pub fn pack(dir: &Path, out: &Path) -> Result<Value> {
    use std::io::{self, BufWriter};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    ensure!(
        out.extension().is_some_and(|ext| ext == "zip"),
        "--zip needs a .zip file"
    );
    let root = dir.canonicalize()?;
    ensure!(
        root.is_dir() && !dir.is_symlink(),
        "choose an output directory without links"
    );
    let parent = out.parent().context("missing output parent")?;
    fs::create_dir_all(parent)?;
    ensure!(
        !parent.canonicalize()?.starts_with(&root),
        "write the ZIP outside the build directory"
    );
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    let mut buffer = BufWriter::with_capacity(256 << 10, tmp.as_file_mut());
    let mut archive = ZipWriter::new_stream(&mut buffer);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut count = 0;
    let mut stack = vec![root.clone()];
    while let Some(path) = stack.pop() {
        let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_unstable_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                stack.push(path);
                continue;
            }
            let relative = path.strip_prefix(&root)?;
            let name = relative.to_str().context("non-UTF-8 output path")?;
            ensure!(
                !name.contains(':') && (cfg!(windows) || !name.contains('\\')),
                "invalid ZIP path"
            );
            // Nitro and Vercel emit relative links between bundled packages.
            // Preserve their identity, but never follow links while archiving.
            if kind.is_symlink() {
                let target = fs::read_link(&path)?;
                ensure!(
                    target.is_relative() && path.canonicalize().is_ok_and(|p| p.starts_with(&root)),
                    "link outside build output"
                );
                let dest = target.to_str().context("non-UTF-8 link")?;
                ensure!(!dest.contains([':', '\\']), "invalid link");
                archive.add_symlink(name, dest, options)?;
                count += 1;
                continue;
            }
            ensure!(kind.is_file(), "special file in build output");
            let mut src = fs::File::open(&path)?;
            #[cfg(unix)]
            let options = {
                use std::os::unix::fs::PermissionsExt;
                options.unix_permissions(src.metadata()?.permissions().mode() & 0o777)
            };
            archive.start_file_from_path(
                relative,
                options.large_file(src.metadata()?.len() >= u64::from(u32::MAX)),
            )?;
            io::copy(&mut src, &mut archive)?;
            count += 1;
        }
    }
    ensure!(count > 0, "empty build output");
    archive.finish()?;
    buffer.flush()?;
    drop(buffer);
    let bytes = tmp.as_file().metadata()?.len();
    tmp.persist(out)?;
    Ok(json!({"output":out,"bytes":bytes,"source":"dist","changed":count}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_export_requires_the_current_release_and_exact_target() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::write(root.join("index.html"), "<p>ready</p>")?;
        let mut project = Project::open(root, "index.html".into())?;
        project.render()?;
        // Use the current HTML as a completed Vite site without invoking Node.
        Arc::get_mut(project.frame.as_mut().unwrap()).unwrap().vite = true;
        let options = json!({"vite": true});
        assert!(existing(&project, &options)?.is_none());
        let release = project.vite_release("./", ViteConfig::Project)?;
        assert!(Arc::ptr_eq(
            &release,
            &existing(&project, &options)?.unwrap()
        ));
        assert!(existing(&project, &json!({"baseUrl":"/other"}))?.is_none());
        assert!(existing(&project, &json!({"web":true}))?.is_none());
        project.graph.draft.revision += 1;
        assert!(existing(&project, &options)?.is_none());
        Ok(())
    }

    #[test]
    fn native_archive_reuses_complete_output_until_base_or_revision_changes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        fs::create_dir(root.join("public"))?;
        fs::create_dir(root.join("tasks"))?;
        fs::write(root.join("public/icon.png"), [0, 255, 1])?;
        fs::write(root.join("tasks/report.html"), "before")?;
        fs::write(root.join("main.js"), "document.title='main'")?;
        let mut project = Project::open(root, "main.js".into())?;
        project.render()?;
        let options = json!({"baseUrl": "/one"});
        let first = archive(&mut project, &options)?;
        let repeated = archive(&mut project, &options)?;
        assert_eq!(first, repeated);
        assert_eq!(repeated.as_ptr(), archive(&mut project, &options)?.as_ptr());

        // Plain downloads keep their original asset names.
        let revision = project.graph.draft.revision;
        let plain = project.output_at(revision, "client", "/one/")?.archive()?;
        let mut raw = ZipArchive::new(Cursor::new(plain))?;
        assert!(raw.by_name("app.js").is_ok());
        let mut zip = ZipArchive::new(Cursor::new(first))?;
        assert!(zip.by_name("app.js").is_err());
        let mut icon = Vec::new();
        zip.by_name("icon.png")?.read_to_end(&mut icon)?;
        assert_eq!(icon, [0, 255, 1]);
        let mut html = String::new();
        zip.by_name("index.html")?.read_to_string(&mut html)?;
        assert!(html.contains("/one/assets/app-"));
        let other = archive(&mut project, &json!({"baseUrl": "/two"}))?;
        let mut zip = ZipArchive::new(Cursor::new(other))?;
        html.clear();
        zip.by_name("index.html")?.read_to_string(&mut html)?;
        assert!(html.contains("/two/assets/app-"));

        project.graph.apply(&serde_json::from_value(json!({
            "base": revision, "changes": {"tasks/report.html": "after"}
        }))?)?;
        project.render()?;
        let mut updated = ZipArchive::new(Cursor::new(archive(&mut project, &options)?))?;
        let mut task = String::new();
        updated.by_name("report.html")?.read_to_string(&mut task)?;
        assert_eq!(task, "after");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn directory_rechecks_files_and_rejects_a_symlink_to_same_bytes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let out = dir.path().join("dist");
        let bytes = Bytes::from(Release::zip(&std::collections::BTreeMap::from([(
            "assets/app.js".into(),
            Arc::new("alpha".into()),
        )]))?);
        let publish = || save(bytes.clone(), dir.path(), &out, Target::Directory);
        assert_eq!(publish()?["changed"], 1);
        assert_eq!(publish()?["changed"], 0);
        let script = out.join("assets/app.js");
        fs::write(&script, "bravo")?;
        assert_eq!(publish()?["changed"], 1);
        let outside = dir.path().join("original.js");
        fs::rename(&script, &outside)?;
        std::os::unix::fs::symlink(&outside, &script)?;
        assert!(publish().is_err());
        assert_eq!(fs::read_to_string(outside)?, "alpha");
        Ok(())
    }

    #[test]
    fn identical_zip_skips_write_but_same_length_damage_is_repaired() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let out = dir.path().join("release.zip");
        let data = Release::zip(&std::collections::BTreeMap::from([(
            "index.html".into(),
            Arc::new("a".repeat(100_000)),
        )]))?;
        let publish = || save(data.clone().into(), dir.path(), &out, Target::Zip);
        assert_eq!(publish()?["changed"], 1);
        assert_eq!(publish()?["changed"], 0);
        let mut damaged = data.clone();
        damaged[90_000] = b'b';
        fs::write(&out, damaged)?;
        assert_eq!(publish()?["changed"], 1);
        assert_eq!(fs::read(out)?, data);
        Ok(())
    }
}
