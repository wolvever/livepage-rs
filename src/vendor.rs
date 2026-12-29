// Static package imports need just one bundle. Run the installed native
// executable directly instead of starting Node and a second child process.
use crate::volume as fs;
use anyhow::{Context, Result, ensure};
use livepage_rs::Imports;
use std::{
    collections::{BTreeMap, BTreeSet},
    env::consts::{ARCH, OS},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, LazyLock},
};

fn executable() -> Option<PathBuf> {
    let os = match OS {
        "macos" => "darwin",
        "linux" => "linux",
        "windows" => "win32",
        _ => return None,
    };
    let arch = match ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    let name = if cfg!(windows) {
        "esbuild.exe"
    } else {
        "bin/esbuild"
    };
    let path = Path::new(crate::tools::ROOT)
        .join("node_modules/@esbuild")
        .join(format!("{os}-{arch}"))
        .join(name);
    path.is_file().then_some(path)
}

// Match the module shape consumed by SWC's CommonJS transform. Named imports
// stay selective so an application using one utility need not ship its siblings.
fn entry(root: &Path, imports: &Imports) -> Option<String> {
    let mut source = String::new();
    let mut bindings = Vec::new();
    for (i, (id, names)) in imports.iter().enumerate() {
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        if id.starts_with(['.', '/'])
            || id.split('/').any(|part| {
                part.is_empty()
                    || part == ".."
                    || !part.bytes().all(|b| word(b) || b"-.@".contains(&b))
            })
        {
            return None;
        }
        if names.is_empty() {
            source.push_str(&format!("import '{id}';"));
        } else if names.contains("*") {
            source.push_str(&format!("import * as p{i} from '{id}';"));
            bindings.push(format!("'{id}':{{...p{i},__esModule:true}}"));
        } else {
            let icons = if id == "lucide-react" {
                lucide_icons(root, names)
            } else {
                None
            };
            let mut fields = Vec::new();
            for (j, name) in names.iter().enumerate() {
                if name.is_empty() || !name.bytes().all(|b| word(b) || b == b'$') {
                    return None;
                }
                if let Some(icon) = icons.as_ref().and_then(|map| map.get(name)) {
                    source.push_str(&format!(
                        "import p{i}_{j} from 'lucide-react/icons/{icon}';"
                    ));
                } else {
                    source.push_str(&format!("import {{{name} as p{i}_{j}}} from '{id}';"));
                }
                fields.push(format!("'{name}':p{i}_{j}"));
            }
            bindings.push(format!("'{id}':{{__esModule:true,{}}}", fields.join(",")));
        }
    }
    source.push_str(&format!(
        "globalThis.__packages={{{}}};",
        bindings.join(",")
    ));
    Some(source)
}

fn plain_resolution(root: &Path) -> Option<()> {
    let pkg: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("package.json")).ok()?).ok()?;
    if !pkg.is_object()
        || ["browser", "exports", "imports"]
            .iter()
            .any(|field| pkg.get(field).is_some())
    {
        return None;
    }
    // esbuild can pick up path mappings from a parent directory.
    for parent in root.ancestors() {
        for config in ["tsconfig.json", "jsconfig.json"] {
            if fs::try_exists(&parent.join(config)).ok()? {
                return None;
            }
        }
    }
    Some(())
}

// Lucide's ESM barrel can touch thousands of files for a single icon.
// Follow only its explicit default re-exports, including aliases. Unknown
// entries, custom exports and namespace imports use normal resolution.
fn lucide_icons(root: &Path, names: &BTreeSet<String>) -> Option<BTreeMap<String, String>> {
    plain_resolution(root)?;
    let dir = root.join("node_modules/lucide-react");
    let manifest = fs::cache_bytes(&dir.join("package.json"), 128 << 10)?;
    let pkg: serde_json::Value = serde_json::from_slice(&manifest).ok()?;
    let exports = pkg["exports"].as_object()?;
    let route = exports.get(".")?.as_object()?;
    let esm = "./dist/esm/lucide-react.mjs";
    if pkg["name"] != "lucide-react"
        || pkg["sideEffects"] != false
        || pkg.get("browser").is_some()
        || route.get("import")? != esm
        || route.get("module")? != esm
        || route.keys().any(|k| {
            !matches!(
                k.as_str(),
                "types" | "import" | "module" | "node" | "require" | "default"
            )
        })
        || exports
            .keys()
            .any(|k| k.starts_with("./icons/") && k != "./icons/*")
        || exports.get("./icons/*")?
            != &serde_json::json!({
                "types": "./dist/lucide-icon.d.mts", "default": "./dist/esm/icons/*.mjs"
            })
    {
        return None;
    }
    // serde_json::Value can sort keys. Only accept the standard first
    // root route and check its own condition order in the original text.
    let mut sections = std::str::from_utf8(&manifest).ok()?.split("\"exports\"");
    sections.next()?;
    let mut route = sections.next()?;
    if sections.next().is_some() {
        return None;
    }
    for token in [":", "{", "\".\"", ":", "{"] {
        route = route.trim_start().strip_prefix(token)?;
    }
    let (conditions, _) = route.split_once('}')?;
    if conditions.contains('\\')
        || !conditions
            .split_once("\"default\"")?
            .0
            .contains("\"import\"")
    {
        return None;
    }
    let barrel = fs::cache_bytes(&dir.join(esm), 1 << 20)?;
    let mut icons = BTreeMap::new();
    for line in std::str::from_utf8(&barrel).ok()?.lines() {
        if matches!(
            line,
            "" | "\"use strict\";"
                | "import * as index from './icons/index.mjs';"
                | "export { index as icons };"
                | "export { LucideProvider, useLucideContext } from './context.mjs';"
                | "export { default as createLucideIcon } from './createLucideIcon.mjs';"
                | "export { default as Icon } from './Icon.mjs';"
                | "//# sourceMappingURL=lucide-react.mjs.map"
        ) {
            continue;
        }
        let (fields, slug) = line
            .strip_prefix("export { ")?
            .strip_suffix(".mjs';")?
            .split_once(" } from './icons/")?;
        if slug.is_empty() || !slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        for field in fields.split(", ") {
            let name = field.strip_prefix("default as ")?;
            if !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
            if names.contains(name) && icons.insert(name.to_owned(), slug.to_owned()).is_some() {
                return None;
            }
        }
    }
    (icons.len() == names.len()).then_some(icons)
}

#[derive(serde::Deserialize)]
struct Runtime {
    runtime: String,
    files: BTreeMap<String, String>,
    bindings: Imports,
}

// Different package trees can contain byte-identical framework installs.
// Verify every input before using a prepared runtime. A version or lockfile
// alone cannot identify a patched module or a nested dependency.
fn verified(root: &Path, imports: &Imports, proof: &Runtime) -> Option<()> {
    if proof.files.is_empty()
        || imports.iter().any(|(id, names)| {
            !proof.bindings.get(id).is_some_and(|exports| {
                names
                    .iter()
                    .all(|name| name == "*" || exports.contains(name))
            })
        })
    {
        return None;
    }
    let modules = fs::canonicalize(root.join("node_modules")).ok()?;
    plain_resolution(root)?;
    let mut dirs = BTreeSet::new();
    for (name, digest) in &proof.files {
        if !Path::new(name)
            .components()
            .all(|p| matches!(p, std::path::Component::Normal(_)))
        {
            return None;
        }
        for relative in Path::new(name)
            .ancestors()
            .skip(1)
            .take_while(|p| !p.as_os_str().is_empty())
        {
            if !dirs.insert(relative) {
                break;
            }
            let dir = modules.join(relative);
            let manifest = format!("{}/package.json", relative.to_str()?);
            if !fs::symlink_metadata(&dir).ok()?.is_dir()
                || fs::try_exists(&dir.join("node_modules")).ok()?
                || (!proof.files.contains_key(&manifest)
                    && fs::try_exists(&dir.join("package.json")).ok()?)
            {
                return None;
            }
        }
        let bytes = fs::cache_bytes(&modules.join(name), 2 << 20)?;
        if crate::project::sha256(std::str::from_utf8(&bytes).ok()?) != *digest {
            return None;
        }
    }
    Some(())
}

pub const REACT_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/react.js"));
pub const VUE_JS: &str = include_str!(concat!(env!("OUT_DIR"), "/vue.js"));
pub static REACT: LazyLock<Arc<String>> = LazyLock::new(|| Arc::new(REACT_JS.to_owned()));
pub static VUE: LazyLock<Arc<String>> = LazyLock::new(|| Arc::new(VUE_JS.to_owned()));

fn shared_runtime(root: &Path, imports: &Imports) -> Option<Arc<String>> {
    let (code, metadata) = if imports.len() == 1 && imports.contains_key("vue") {
        (&VUE, include_str!(concat!(env!("OUT_DIR"), "/vue.js.json")))
    } else if imports.contains_key("react-dom/client") && imports.len() <= 4 {
        (
            &REACT,
            include_str!(concat!(env!("OUT_DIR"), "/react.js.json")),
        )
    } else {
        return None;
    };
    // Regular installations may be on a remote filesystem. Keep the
    // verification reads on the shared mount behind an explicit link.
    if metadata.is_empty() || !fs::is_symlink(root.join("node_modules")) {
        return None;
    }
    let proof: Runtime = serde_json::from_str(metadata).ok()?;
    verified(root, imports, &proof)?;
    (crate::project::sha256(code) == proof.runtime).then(|| Arc::clone(code))
}

pub fn bundle(root: &Path, imports: &Imports) -> Result<Option<Arc<String>>> {
    // Bare projects may depend on the helper's fallback module search path.
    if !root.join("package.json").is_file() {
        return Ok(None);
    }
    if let Some(runtime) = shared_runtime(root, imports) {
        return Ok(Some(runtime));
    }
    let Some(program) = executable() else {
        return Ok(None);
    };
    let Some(source) = entry(root, imports) else {
        return Ok(None);
    };
    let mut child = Command::new(program)
        .args([
            "--bundle",
            "--minify",
            "--platform=browser",
            "--format=iife",
            "--log-level=error",
            "--define:process.env.NODE_ENV=\"production\"",
            "--define:__VUE_OPTIONS_API__=true",
            "--define:__VUE_PROD_DEVTOOLS__=false",
            "--define:__VUE_PROD_HYDRATION_MISMATCH_DETAILS__=false",
        ])
        .current_dir(root)
        .env("GOMAXPROCS", crate::limits::workers().to_string())
        .env_remove("LIVEPAGE_TOKEN")
        .env_remove("LIVEPAGE_URL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let input = child
        .stdin
        .take()
        .context("missing bundler input")?
        .write_all(source.as_bytes());
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    input?;
    Ok(Some(Arc::new(String::from_utf8(output.stdout)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_subpaths_require_unambiguous_reexports_and_resolution() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let pkg = root.join("node_modules/lucide-react");
        std::fs::create_dir_all(pkg.join("dist/esm"))?;
        std::fs::write(root.join("package.json"), "{}")?;
        let manifest = r#"{"name":"lucide-react","sideEffects":false,"exports":{
            ".":{"module":"./dist/esm/lucide-react.mjs","import":"./dist/esm/lucide-react.mjs","default":"./dist/cjs/lucide-react.js"},
            "./icons/*":{"types":"./dist/lucide-icon.d.mts","default":"./dist/esm/icons/*.mjs"}}}"#;
        let file = pkg.join("package.json");
        std::fs::write(&file, manifest)?;
        let barrel = pkg.join("dist/esm/lucide-react.mjs");
        let source = "export { default as Home, default as HouseIcon } from './icons/house.mjs';";
        std::fs::write(&barrel, source)?;
        let build = |name: &str| {
            entry(
                root,
                &Imports::from([("lucide-react".into(), BTreeSet::from([name.into()]))]),
            )
            .unwrap_or_default()
        };
        let code = build("HouseIcon");
        assert!(code.contains("from 'lucide-react/icons/house'"));
        assert!(code.contains("'lucide-react':{__esModule:true,'HouseIcon':"));
        for name in ["Missing", "*", "icons"] {
            assert!(build(name).contains("from 'lucide-react'"));
        }
        for changed in [
            format!("alert(1);\n{source}"),
            source.replace("house", "../outside"),
            format!("{source}\n{source}"),
        ] {
            std::fs::write(&barrel, changed)?;
            assert!(build("Home").contains("from 'lucide-react'"));
        }
        std::fs::write(&barrel, source)?;
        for changed in [
            manifest.replace("false", "true"),
            manifest.replace(
                r#"".":{"module":"#,
                r#""./other":{"import":"a"},".":{"module":"#,
            ),
            manifest.replace("icons/*.mjs", "other/*.mjs"),
            manifest.replace("\"module\":", "\"browser\":"),
        ] {
            std::fs::write(&file, changed)?;
            assert!(build("Home").contains("from 'lucide-react'"));
        }
        std::fs::write(&file, manifest)?;
        std::fs::write(root.join("tsconfig.json"), "{}")?;
        assert!(build("Home").contains("from 'lucide-react'"));
        Ok(())
    }

    #[test]
    fn runtime_requires_exact_sources_bindings_and_resolution() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let pkg = root.join("node_modules/vue");
        let dist = pkg.join("dist");
        std::fs::create_dir_all(&dist)?;
        std::fs::write(root.join("package.json"), "{}")?;
        std::fs::write(pkg.join("package.json"), "{}")?;
        std::fs::write(dist.join("main.js"), "original")?;
        let imports = Imports::from([("vue".into(), BTreeSet::from(["ref".into()]))]);
        let proof = Runtime {
            runtime: String::new(),
            bindings: imports.clone(),
            files: BTreeMap::from([
                ("vue/package.json".into(), crate::project::sha256("{}")),
                (
                    "vue/dist/main.js".into(),
                    crate::project::sha256("original"),
                ),
            ]),
        };
        assert!(verified(root, &imports, &proof).is_some());
        let missing = Imports::from([("vue".into(), BTreeSet::from(["missing".into()]))]);
        assert!(verified(root, &missing, &proof).is_none());
        for path in [root.join("tsconfig.json"), dist.join("package.json")] {
            std::fs::write(&path, "{}")?;
            assert!(verified(root, &imports, &proof).is_none());
            std::fs::remove_file(path)?;
        }
        std::fs::create_dir(pkg.join("node_modules"))?;
        assert!(verified(root, &imports, &proof).is_none());
        std::fs::remove_dir(pkg.join("node_modules"))?;
        std::fs::write(dist.join("main.js"), "modified")?;
        assert!(verified(root, &imports, &proof).is_none());
        std::fs::write(dist.join("main.js"), "original")?;
        std::fs::write(
            root.join("package.json"),
            r#"{"browser":{"vue":"./override.js"}}"#,
        )?;
        assert!(verified(root, &imports, &proof).is_none());
        Ok(())
    }
}
