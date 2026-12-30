// Non-editable inputs belong to the template. Keep them out of the public site.
pub mod dotenv;
use crate::volume as fs;
use crate::{assets, project::Site};
use anyhow::{Result, ensure};
use std::path::Path;

// Only the project root owns the public asset directory. A nested
// folder such as src/pages/public can contain ordinary source modules.
pub fn source_dir(name: &str) -> bool {
    !matches!(name, "node_modules" | "dist" | "target")
}

pub fn source_tree(path: &str) -> bool {
    !path.starts_with("public/") && path.split('/').all(source_dir)
}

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
            | "jsconfig.json"
    ) || name.starts_with("tsconfig") && name.ends_with(".json")
        || [
            "vite.config.",
            "uno.config.",
            "unocss.config.",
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

pub fn capture(
    root: &Path,
    entry: &str,
    scope: Scope,
    index: &mut crate::volume::Checkout,
) -> Result<Site> {
    fn read(
        root: &Path,
        dir: &Path,
        entry: &str,
        files: &mut Site,
        size: &mut u64,
        index: &mut crate::volume::Checkout,
    ) -> Result<()> {
        for item in index.entries(dir)? {
            let (name, kind) = item?;
            let path = dir.join(&name);
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') {
                if dir == root && kind.is_file() && dotenv::FILES.contains(&name) {
                    dotenv::capture(files, &path, name)?;
                }
                continue;
            }
            if kind.is_dir()
                && (root != dir || matches!(name, "src" | "vite" | "locales"))
                && source_dir(name)
            {
                read(root, &path, entry, files, size, index)?;
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let relative = path.strip_prefix(root)?;
            let binary = assets::mime(name).is_some();
            let include = if dir == root {
                project_file(name) || entry.starts_with("src/") && assets::document(name)
            } else {
                binary
                    || matches!(
                        name.rsplit('.').next(),
                        Some(
                            "json"
                                | "scss"
                                | "sass"
                                | "less"
                                | "md"
                                | "mdx"
                                | "mts"
                                | "cjs"
                                | "yml"
                                | "yaml"
                        )
                    )
                    || name.ends_with(".d.ts")
                    || matches!(
                        name.rsplit('.').next(),
                        Some("vue" | "ts" | "tsx" | "js" | "mjs" | "jsx")
                    ) && (relative.starts_with("vite")
                        || relative.starts_with("locales")
                        || !livepage_rs::valid_name(relative.to_str().unwrap_or("")))
            };
            if !include
                || relative.starts_with("src")
                    && livepage_rs::valid_name(relative.to_str().unwrap_or(""))
                    && !name.ends_with(".d.ts")
            {
                continue;
            }
            let meta = fs::symlink_metadata(&path)?;
            if !meta.is_file() {
                continue;
            }
            *size += meta.len();
            ensure!(
                *size <= 64 << 20 && files.len() < 16384,
                "project input limit exceeded"
            );
            let key = relative.to_string_lossy().replace('\\', "/");
            let data = index.read(&path, &key, &meta)?;
            files.insert(key, data);
        }
        Ok(())
    }
    let mut files = Site::new();
    // Keep a graph-only build independent of the checkout's file count.
    if matches!(scope, Scope::Graph) {
        for name in dotenv::FILES {
            dotenv::capture(&mut files, &root.join(name), name)?;
        }
        for name in ["tsconfig.json", "tsconfig.app.json", "jsconfig.json"] {
            let path = root.join(name);
            if let Ok(meta) = fs::symlink_metadata(&path)
                && meta.is_file()
                && meta.len() <= 4 << 20
            {
                files.insert(name.into(), index.read(&path, name, &meta)?);
            }
        }
        for tool in ["vite", "postcss"] {
            for ext in ["js", "mjs", "cjs", "ts", "mts", "cts"] {
                let name = format!("{tool}.config.{ext}");
                let path = root.join(&name);
                if let Ok(meta) = fs::symlink_metadata(&path)
                    && meta.is_file()
                {
                    ensure!(meta.len() <= 4 << 20, "{tool} config exceeds 4 MiB");
                    files.insert(name.clone(), index.read(&path, &name, &meta)?);
                    break;
                }
            }
        }
    } else {
        read(root, root, entry, &mut files, &mut 0, index)?;
    }
    Ok(files)
}

// Only deterministic local mappings are safe to resolve without the project toolchain.
pub fn aliases(files: &Site) -> (std::collections::BTreeMap<String, String>, bool) {
    let mut result = std::collections::BTreeMap::new();
    // Explicit Vite tsconfigPaths requires complete resolution. Keep the
    // compiler for inheritance, multiple configs and partial path matches.
    let configs = ["jsconfig.json", "tsconfig.json", "tsconfig.app.json"];
    let mut complete = configs
        .iter()
        .filter(|name| files.contains_key(**name))
        .count()
        == 1;
    for name in configs {
        let Some(config) = files
            .get(name)
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        else {
            continue;
        };
        let options = &config["compilerOptions"];
        let base = options["baseUrl"]
            .as_str()
            .unwrap_or(".")
            .trim_start_matches("./")
            .trim_end_matches('/');
        let Some(paths) = options["paths"].as_object() else {
            continue;
        };
        complete &= config.get("extends").is_none()
            && config.get("references").is_none()
            && config.get("include").is_none()
            && config.get("exclude").is_none()
            && config.get("files").is_none()
            && options.get("baseUrl").is_none();
        for (key, targets) in paths {
            let Some([target]) = targets.as_array().map(Vec::as_slice) else {
                continue;
            };
            let Some(target) = target.as_str() else {
                continue;
            };
            let mut value = target.trim_start_matches("./").to_owned();
            if !matches!(base, "" | ".") {
                value = format!("{base}/{value}");
            }
            if !value.starts_with('/') && !value.split('/').any(|p| p == "..") && key != "*" {
                let exact = !key.contains('*') && !value.contains('*');
                let prefix = key.ends_with("/*")
                    && value.ends_with("/*")
                    && key.matches('*').count() == 1
                    && value.matches('*').count() == 1;
                complete &= (exact || prefix) && !value.is_empty();
                result.insert(key.clone(), value);
            }
        }
        complete &= paths.len() == result.len();
    }
    complete &= !result.is_empty();
    (result, complete)
}

// Inspect configuration once per project. A prepared page can still use
// the fast component compiler when Vite only sets up assets or routing.
#[derive(Clone, Copy, Default)]
pub struct Transforms {
    pub project: bool,
    pub scripts: bool,
    pub prepared_react: bool,
    pub postcss: bool,
}

fn option(text: &str, key: &str) -> bool {
    text.match_indices(key).any(|(i, _)| {
        let before = &text[..i];
        let after = &text[i + key.len()..];
        let tail = match before.chars().next_back() {
            Some(quote @ ('"' | '\'')) => after.strip_prefix(quote).unwrap_or(""),
            Some(c) if c.is_alphanumeric() || c == '_' || c == '$' => return false,
            _ => after,
        };
        let tail = tail.trim_start();
        tail.starts_with(':')
            || matches!(
                key,
                "transform" | "load" | "resolveId" | "renderChunk" | "transformIndexHtml"
            ) && tail.starts_with('(')
    })
}

// Imported integrations can provide transforms without a literal hook in
// vite.config. Parse only configurations that actually register integrations.
fn custom_integration(name: &str, text: &str) -> bool {
    if !option(text, "plugins") {
        return false;
    }
    if text.contains("require(") || text.contains("import(") {
        return true;
    }
    livepage_rs::compile(name, text).map_or(true, |unit| {
        unit.imports.keys().any(|id| {
            !matches!(
                id.as_str(),
                "vite"
                    | "path"
                    | "url"
                    | "@vitejs/plugin-react"
                    | "@vitejs/plugin-vue"
                    | "@tailwindcss/vite"
            ) && !id.starts_with("node:")
        })
    })
}

pub fn transforms(files: &Site) -> Transforms {
    let mut result = Transforms::default();
    for (name, text) in files {
        if name.starts_with("postcss.config.") {
            result.postcss = true;
        }
        if !name.starts_with("vite.config.") || name.contains(".dev.") {
            continue;
        }
        result.scripts |= [
            "define",
            "transform",
            "load",
            "resolveId",
            "renderChunk",
            "jsxInject",
            "jsxFactory",
            "jsxImportSource",
            "jsxFragment",
            "oxc",
            "babel",
        ]
        .iter()
        .any(|key| option(text, key))
            || custom_integration(name, text);
        // A computed or shorthand alias can hide the literal "alias:" key.
        // Let the static rules parser prove that a resolver is safe to use.
        result.project |= result.scripts
            || option(text, "resolve")
            || option(text, "alias")
            || text.contains("@tailwindcss/vite")
            || text.contains("rolldownOptions")
            || text.contains("rollupOptions")
            || option(text, "transformIndexHtml");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn tsconfig_paths_must_be_static_and_complete() {
        let config = "export default {resolve:{tsconfigPaths:true}}";
        assert!(livepage_rs::Rules::parse(config).is_some_and(|r| r.tsconfig_paths));
        assert!(livepage_rs::Rules::parse(&config.replace("true", "enabled")).is_none());
        let mapping = |paths: &str| {
            aliases(&Site::from([(
                "tsconfig.json".into(),
                Arc::new(format!(r#"{{"compilerOptions":{{"paths":{{{paths}}}}}}}"#)),
            )]))
        };
        let (aliases, complete) = mapping(r#""@/*":["./src/*"]"#);
        assert!(complete);
        assert_eq!(aliases["@/*"], "src/*");
        for bad in [
            r#""@/*":["./src/*","./alt/*"]"#,
            r#""@/*":["../elsewhere/*"]"#,
            r#""@/*":["./src/*"],"other/*":["src"]"#,
        ] {
            assert!(!mapping(bad).1);
        }
    }

    #[test]
    fn computed_aliases_stay_with_vite() {
        for config in [
            "export default {resolve:{['alias']:getAliases()}}",
            "const alias=getAliases();export default {resolve:{alias}}",
        ] {
            let files = Site::from([("vite.config.ts".into(), Arc::new(config.into()))]);
            assert!(transforms(&files).project);
            assert!(livepage_rs::Rules::parse(config).is_none());
        }
    }

    #[test]
    fn script_transforms_require_project_compilation() {
        for config in [
            "{define: {N: 3}}",
            r#"{"define":{}}"#,
            "{transform (code) {}}",
            "{transform: rewrite}",
            "export default {plugins:[{resolveId (id){return id}}]}",
            "import local from './local';export default {plugins:[local()]}",
            "export default {plugins:[{load: read}]}",
            "export default {oxc:{jsx:{runtime:'classic'}}}",
        ] {
            let files = Site::from([("vite.config.ts".into(), Arc::new(config.into()))]);
            let flags = transforms(&files);
            assert!(flags.scripts && flags.project);
        }
        let flags = transforms(&Site::from([
            (
                "vite.config.js".into(),
                Arc::new(
                    "defineConfig({resolve:{alias:{}},redefine: true,esbuild:{jsx:'automatic'}})"
                        .into(),
                ),
            ),
            ("postcss.config.mjs".into(), Arc::default()),
        ]));
        assert!(flags.project && flags.postcss && !flags.scripts);
    }
}
