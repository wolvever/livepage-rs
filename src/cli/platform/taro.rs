// Taro H5 can move tab images to static/images while keeping the original
// URL in the compiled tab config. Restore that URL from the SDK output only.
use super::*;

fn icon_url(field: &str) -> Option<&str> {
    let value = field
        .trim_start_matches(['"', '\''])
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    let quote @ ('"' | '\'') = value.chars().next()? else {
        return None;
    };
    let (url, _) = value[1..].split_once(quote)?;
    let url = url
        .strip_prefix("./")
        .or_else(|| url.strip_prefix('/'))
        .unwrap_or(url);
    (url.starts_with("assets/")
        && livepage_rs::valid_path(url)
        && crate::assets::mime(url).is_some_and(|mime| mime.starts_with("image/")))
    .then_some(url)
}

pub(super) fn restore_icons(dest: &Path, files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let images = dest.join("static/images");
    let mut added = Vec::new();
    if !images.is_dir() {
        return Ok(added);
    }
    // The caller has already rejected links and special files in the output.
    let scripts = dest.join("js");
    for file in files {
        if file.parent() != Some(scripts.as_path()) || file.extension().is_none_or(|e| e != "js") {
            continue;
        }
        let js = fs::read_to_string(file)?;
        for key in ["iconPath", "selectedIconPath"] {
            for (offset, _) in js.match_indices(key) {
                if js[..offset].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$')) {
                    continue;
                }
                let Some(url) = icon_url(&js[offset + key.len()..]) else {
                    continue;
                };
                let path = dest.join(url);
                let Some(name) = path.file_name() else {
                    continue;
                };
                let source = images.join(name);
                if source.is_file() && !path.exists() {
                    fs::create_dir_all(path.parent().context("missing icon directory")?)?;
                    fs::copy(source, &path)?;
                    added.push(path);
                }
            }
        }
    }
    Ok(added)
}
