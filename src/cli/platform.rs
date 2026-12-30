// SDK builds are explicit, local CLI operations on a completed checkout.
// The web service never accepts a command line, script name or SDK path.
mod taro;
use super::*;

pub(super) fn build(project: &Path, target: &str, out: &str) -> Result<Value> {
    ensure!(
        matches!(
            target,
            "web"
                | "game"
                | "expo"
                | "expo-web"
                | "expo-android"
                | "expo-ios"
                | "taro"
                | "taro-h5"
                | "taro-weapp"
                | "cocos"
                | "android"
                | "ios"
                | "native"
        ),
        "unknown build target {target}"
    );
    let manifest: Value = serde_json::from_slice(
        &fs::read(project.join("package.json")).context("platform builds require package.json")?,
    )?;
    let script = format!("build:{target}");
    let dest = project.join(out);
    ensure!(
        !dest.is_symlink() && (!dest.exists() || fs::read_dir(&dest)?.next().is_none()),
        "choose a new or empty output directory"
    );
    let cache = sdk_cache::Cache::open(project, target, out);
    let hit = cache
        .as_ref()
        .map(|c| c.restore(&dest))
        .transpose()?
        .unwrap_or(false);
    if !hit {
        let mut cmd = if manifest["scripts"][&script].is_string() {
            let mut cmd = Command::new("npm");
            cmd.args(["--offline", "--ignore-scripts", "run", &script]);
            cmd
        } else if target.starts_with("expo") {
            let mut cmd = Command::new(project.join("node_modules/.bin/expo"));
            cmd.args([
                "export",
                "--platform",
                target.strip_prefix("expo-").unwrap_or("all"),
                "--max-workers",
                &crate::limits::workers().to_string(),
                "--output-dir",
            ])
            .arg(&dest);
            cmd
        } else if target.starts_with("taro") {
            ensure!(
                out == "dist",
                "use build:{target} to set a custom Taro output path"
            );
            let mut cmd = Command::new(project.join("node_modules/.bin/taro"));
            cmd.args([
                "build",
                "--type",
                target.strip_prefix("taro-").unwrap_or("h5"),
            ]);
            cmd
        } else {
            bail!("define {script} in package.json and write artifacts to LIVEPAGE_OUT_DIR")
        };
        let status = cmd
            .current_dir(project)
            .env_remove("LIVEPAGE_TOKEN")
            .env_remove("LIVEPAGE_URL")
            .env("LIVEPAGE_OUT_DIR", &dest)
            .env("LIVEPAGE_TARGET", target)
            .env("RAYON_NUM_THREADS", crate::limits::workers().to_string())
            .env("GOMAXPROCS", crate::limits::workers().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::from(io::stderr()))
            .status()
            .with_context(|| format!("install the {target} SDK or define {script}"))?;
        ensure!(status.success(), "{target} build failed ({status})");
    }
    let restore_icons = !hit && matches!(target, "taro" | "taro-h5");
    let mut artifacts = Vec::new();
    let mut pending = vec![dest.clone()];
    let mut count = 0;
    let mut bytes = 0;
    while let Some(dir) = pending.pop() {
        if !dir.exists() {
            break;
        }
        ensure!(!dir.is_symlink(), "unexpected symlink in artifacts");
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let kind = item.file_type()?;
            if kind.is_dir() {
                pending.push(item.path());
            } else if kind.is_file() {
                if restore_icons || (!hit && cache.is_some()) {
                    artifacts.push(item.path());
                }
                count += 1;
                bytes += item.metadata()?.len();
            } else {
                bail!("unsupported artifact type")
            }
        }
    }
    if restore_icons {
        for path in taro::restore_icons(&dest, &artifacts)? {
            bytes += fs::metadata(&path)?.len();
            count += 1;
            artifacts.push(path);
        }
    }
    ensure!(count > 0, "no artifacts for {target} in {out}");
    if !hit
        && bytes <= 32 << 20
        && let Some(cache) = cache
        && let Err(e) = cache.save(&dest, artifacts)
    {
        eprintln!("SDK cache: {e}");
    }
    let source = if hit { "sdk-cache" } else { "sdk" };
    Ok(
        json!({"target":target,"output":out,"bytes":bytes,"files":count,"changed":count,"source":source}),
    )
}
