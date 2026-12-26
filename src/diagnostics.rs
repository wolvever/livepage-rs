use crate::{
    project::Project,
    tools::{ROOT, Tools},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{Mutex, OnceLock},
};

// Checks are independent of the transform worker and never hold the workspace lock.
static CHECK: Mutex<()> = Mutex::new(());
static PAGE: Mutex<()> = Mutex::new(());

pub fn page(input: Value) -> Result<Value> {
    let _slot = PAGE
        .try_lock()
        .map_err(|_| anyhow::anyhow!("browser busy"))?;
    #[cfg(unix)]
    if input["query"]["screenshot"] != true
        && let Some(result) = crate::inspector::inspect(&input)
    {
        return result;
    }
    static BROWSER: OnceLock<Tools> = OnceLock::new();
    let worker = BROWSER.get_or_init(|| Tools::worker(Path::new(ROOT), "page.mjs"));
    Ok(serde_json::from_str(&worker.run(input)?)?)
}

// External project checkers need normal paths for imports and globs. Only a changed
// pooled revision needs this short-lived directory, and it shares dependencies.
fn snapshot(project: &Project, query: &Value) -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    // Write all editable files before adding any links to the read-only tree.
    for (name, text) in project.sources() {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().context("missing source parent")?)?;
        fs::write(path, text.as_bytes())?;
    }
    let requested = query["config"].as_object();
    for item in fs::read_dir(&project.root)? {
        let item = item?;
        let name = item.file_name();
        let path = item.path();
        let Some(key) = name.to_str() else { continue };
        if !matches!(
            key,
            "node_modules"
                | ".rules"
                | "rules"
                | "package.json"
                | "sgconfig.yml"
                | "sgconfig.yaml"
                | "biome.json"
                | "biome.jsonc"
        ) && !key.starts_with("tsconfig")
            && !key.starts_with("eslint.config.")
            && !key.starts_with(".eslintrc.")
            && !requested.is_some_and(|files| {
                files
                    .values()
                    .filter_map(Value::as_str)
                    .any(|name| Path::new(name).starts_with(key))
            })
        {
            continue;
        }
        let dest = dir.path().join(key);
        if dest.exists() {
            continue;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(path, dest)?;
        #[cfg(windows)]
        if path.is_dir() {
            std::os::windows::fs::symlink_dir(path, dest)?;
        } else {
            std::os::windows::fs::symlink_file(path, dest)?;
        }
    }
    Ok(dir)
}

// Resolve defaults for every request so new rules take effect without a restart.
fn rules(root: &Path) -> Value {
    let paths: &[(&str, &[&str])] = &[
        ("biome", &["biome.json", "biome.jsonc"]),
        (
            "eslint",
            &[
                "eslint.config.js",
                "eslint.config.mjs",
                "eslint.config.cjs",
                "eslint.config.ts",
                ".eslintrc.json",
                ".eslintrc.cjs",
                ".eslintrc.js",
            ],
        ),
        (
            "typescript",
            &["tsconfig.check.json", "tsconfig.app.json", "tsconfig.json"],
        ),
        ("ast-grep", &["sgconfig.yml", "sgconfig.yaml"]),
    ];
    let mut configs = json!({});
    for &(name, choices) in paths {
        configs[name] = json!(choices.iter().find(|p| root.join(p).exists()));
    }
    configs
}

pub fn check(root: &Path, overlay: Option<&Project>, query: &Value) -> Result<Value> {
    let _slot = CHECK.try_lock().map_err(|_| anyhow::anyhow!("lint busy"))?;
    static ADAPTER: OnceLock<Tools> = OnceLock::new();
    let configs = rules(root);
    let automatic = query["tools"].is_null()
        && query["config"]
            .as_object()
            .is_none_or(serde_json::Map::is_empty);
    let mut report = if automatic
        && configs
            .as_object()
            .is_none_or(|m| m.values().all(Value::is_null))
    {
        json!({"run":[],"failures":[{"message":"No tools selected or project rule files found"}],"issues":[]})
    } else {
        let dir = overlay.map(|p| snapshot(p, query)).transpose()?;
        let cwd = dir.as_ref().map_or(root, |d| d.path());
        let adapter = ADAPTER.get_or_init(|| Tools::worker(Path::new(ROOT), "check.mjs"));
        serde_json::from_str(
            &adapter.run(json!({"query":query,"project":root,"cwd":cwd,"configs":configs}))?,
        )?
    };
    let ignore: Vec<String> =
        serde_json::from_value(query.get("ignore").cloned().unwrap_or(json!([])))?;
    let limit = query["limit"].as_u64().unwrap_or(50).min(500);
    let severity = query["severity"].as_str().unwrap_or("all");
    ensure!(
        matches!(severity, "all" | "error" | "warning"),
        "invalid severity"
    );
    let failed = report["failures"].as_array().is_some_and(|v| !v.is_empty());
    let issues = report["issues"]
        .as_array_mut()
        .context("invalid checker output")?;
    let total = issues.len();
    let error = |item: &Value| matches!(item["severity"].as_str(), Some("error" | "fatal"));
    issues.retain(|d| {
        let keep = match severity {
            "error" => error(d),
            "warning" => error(d) || d["severity"] == "warning",
            _ => true,
        };
        keep && !ignore.iter().any(|id| {
            d["rule"] == *id
                || id
                    .split_once(':')
                    .is_some_and(|(tool, rule)| d["tool"] == tool && d["rule"] == rule)
        })
    });
    let errors = issues.iter().filter(|d| error(d)).count();
    let visible = issues.len();
    issues.truncate(usize::try_from(limit)?);
    let truncated = visible - issues.len();
    report["ok"] = json!(!failed && errors == 0);
    report["summary"] =
        json!({"total":total,"filtered":total-visible,"errors":errors,"truncated":truncated});
    Ok(report)
}

pub fn query(args: &[String]) -> Result<Value> {
    let mut input = json!({});
    for pair in args.chunks(2) {
        let value = pair.get(1).context("missing check option value")?;
        match pair[0].as_str() {
            "--tool" | "--ignore" => {
                let key = if pair[0] == "--tool" {
                    "tools"
                } else {
                    "ignore"
                };
                if input[key].is_null() {
                    input[key] = json!([]);
                }
                input[key]
                    .as_array_mut()
                    .context("invalid filter")?
                    .push(json!(value));
            }
            "--config" => {
                let (tool, path) = value.split_once('=').context("use --config tool=path")?;
                input["config"][tool] = json!(path);
            }
            "--path" => input["path"] = json!(value),
            "--severity" => input["severity"] = json!(value),
            "--limit" => input["limit"] = json!(value.parse::<u64>()?),
            _ => anyhow::bail!("unknown check option {}", pair[0]),
        }
    }
    Ok(input)
}
