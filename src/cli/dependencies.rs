// An explicit cache request may run the package manager. Plain dev never installs.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

fn version(app: &Path, executable: &str) -> Result<Vec<u8>> {
    let result = Command::new(executable)
        .current_dir(app)
        .arg("--version")
        .output()
        .with_context(|| format!("cannot run {executable}"))?;
    ensure!(
        result.status.success(),
        "cannot identify {executable} version"
    );
    Ok(result.stdout)
}

// Only retry the manager's explicit manifest mismatch. Integrity, network,
// policy and lifecycle failures must propagate from the frozen install.
fn outdated(manager: &str, output: &std::process::Output) -> bool {
    [&output.stderr, &output.stdout].into_iter().any(|bytes| {
        let message = String::from_utf8_lossy(bytes);
        if manager == "npm" {
            message.contains("EUSAGE")
                && message.contains("can only install packages when your package.json")
                && message.contains("are in sync")
        } else {
            message.contains("ERR_PNPM_OUTDATED_LOCKFILE")
        }
    })
}

pub(super) fn prepare(app: &Path, store: &Path) -> Result<Value> {
    let npm = app.join("package-lock.json").is_file();
    ensure!(
        npm != app.join("pnpm-lock.yaml").is_file(),
        "expected one package-lock.json or pnpm-lock.yaml"
    );
    let (manager, lock) = if npm {
        ("npm", "package-lock.json")
    } else {
        ("pnpm", "pnpm-lock.yaml")
    };
    let package = fs::read(app.join("package.json"))?;
    let manifest: Value = serde_json::from_slice(&package)?;
    ensure!(
        manifest.get("workspaces").is_none()
            && ![
                "preinstall",
                "install",
                "postinstall",
                "prepare",
                "preprepare",
                "postprepare",
                "prepublish"
            ]
            .iter()
            .any(|k| manifest["scripts"].get(k).is_some())
            && !["dependencies", "devDependencies", "optionalDependencies"]
                .iter()
                .filter_map(|k| manifest[*k].as_object())
                .flat_map(|m| m.values())
                .filter_map(Value::as_str)
                .any(|s| ["file:", "link:", "workspace:", "./", "../", "/"]
                    .iter()
                    .any(|p| s.starts_with(p))),
        "use a private install for workspaces, local dependencies or project install scripts"
    );
    fs::create_dir_all(store)?;
    let store = store.canonicalize()?;
    ensure!(
        !store.starts_with(app),
        "choose a shared directory outside the project"
    );
    let mut inputs = vec![("package.json", package), (lock, fs::read(app.join(lock))?)];
    for name in [".npmrc", "pnpm-workspace.yaml"] {
        let path = app.join(name);
        if path.try_exists()? {
            inputs.push((name, fs::read(path)?));
        }
    }
    let mut hash = blake3::Hasher::new();
    hash.update(&serde_json::to_vec(&(
        "deps-v1",
        std::env::consts::OS,
        std::env::consts::ARCH,
        manager,
        version(app, "node")?,
        version(app, manager)?,
        std::env::var("NODE_ENV").ok(),
    ))?);
    for (name, data) in &inputs {
        hash.update(name.as_bytes())
            .update(&data.len().to_le_bytes())
            .update(data);
    }
    // Use separate cache roots for different trust domains. Account for
    // environment-specific install flags without writing their values to disk.
    let mut settings: Vec<_> = std::env::vars_os()
        .filter(|(k, _)| {
            let name = k.to_string_lossy().to_ascii_lowercase();
            name.starts_with("npm_config_") || name.starts_with("pnpm_config_")
        })
        .collect();
    settings.sort();
    for (k, v) in settings {
        hash.update(k.as_encoded_bytes())
            .update(&[0])
            .update(v.as_encoded_bytes())
            .update(&[0]);
    }
    let frozen = hash.finalize().to_hex();
    let resolved = hash.update(b"/reconciled-v1").finalize().to_hex();
    let dest = app.join("node_modules");
    let guard = fs::File::create(store.join(format!(".{frozen}.lock")))?;
    guard.lock()?;
    // Serialize both attempts on the input key. A non-frozen resolution
    // never occupies the frozen entry, even for concurrent checkouts.
    let attached = dest.try_exists()?;
    let mut reconciled = false;
    let (key, packages, hit) = loop {
        let key = if reconciled { &resolved } else { &frozen };
        let entry = store.join(key.as_str());
        let packages = entry.join("node_modules");
        if packages.is_dir() {
            break (key, packages, true);
        }
        if !reconciled && store.join(resolved.as_str()).is_dir() {
            reconciled = true;
            continue;
        }
        ensure!(
            !attached,
            "node_modules already exists or inputs changed. Move it aside before caching"
        );
        let stage = tempfile::tempdir_in(&store)?;
        for (name, data) in &inputs {
            fs::write(stage.path().join(name), data)?;
        }
        let mut cmd = Command::new(manager);
        if npm {
            cmd.args([if reconciled { "install" } else { "ci" }, "--no-fund"]);
        } else {
            // Override the CI preference, not an explicit frozen-lockfile policy.
            let mode = if reconciled {
                "--no-prefer-frozen-lockfile"
            } else {
                "--frozen-lockfile"
            };
            cmd.args(["install", mode]);
        }
        let result = cmd
            .arg("--prefer-offline")
            .current_dir(stage.path())
            .env_remove("LIVEPAGE_TOKEN")
            .env_remove("LIVEPAGE_URL")
            .stdin(Stdio::null())
            .output()?;
        if !result.status.success() && !reconciled && outdated(manager, &result) {
            reconciled = true;
            continue;
        }
        ensure!(
            result.status.success(),
            "{manager} install failed ({})\n{}\n{}",
            result.status,
            String::from_utf8_lossy(&result.stderr),
            String::from_utf8_lossy(&result.stdout)
        );
        ensure!(
            stage.path().join("node_modules").is_dir(),
            "{manager} did not install dependencies"
        );
        for (name, _) in &inputs {
            fs::remove_file(stage.path().join(name))?;
        }
        fs::rename(stage.path(), &entry)?;
        break (key, packages, false);
    };
    if attached {
        ensure!(
            !dest.is_symlink()
                && fs::read(dest.join(".livepage-deps"))
                    .is_ok_and(|data| data == packages.as_os_str().as_encoded_bytes()),
            "node_modules already exists or inputs changed. Move it aside before caching"
        );
    } else {
        let tmp = tempfile::tempdir_in(app)?;
        let links = tmp.path().join("node_modules");
        super::template::packages(&packages, &links)?;
        fs::write(
            links.join(".livepage-deps"),
            packages.as_os_str().as_encoded_bytes(),
        )?;
        fs::rename(links, dest)?;
    }
    Ok(json!({"manager":manager,"key":key.as_str(),"hit":hit,"reconciled":reconciled}))
}
