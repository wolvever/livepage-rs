// A transferable Vite production graph. Keep the original Vite release
// intact. A second entry imports its dependencies in the same order, but
// exposes their bindings to a separately compiled application module.
// The build host pays for this once. The sandbox needs no compiler process.
mod root;
use super::{Project, Site, ViteConfig, sha256};
use std::{collections::BTreeSet, env, fmt::Write, sync::Arc};

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Graph {
    entry: String,
    root: Option<root::Root>,
    path: String,
    keys: BTreeSet<String>,
    files: Site,
}

fn graph_enabled() -> bool {
    !env::var("LIVEPAGE_BUILD_REUSE").is_ok_and(|v| v == "0")
}

// Use Vite's production values. Only carry client keys already referenced
// in the original entry. Dynamic lookups need the actual Vite transform.
fn environment(code: &str) -> Option<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    for tail in code.split("__env").skip(1) {
        let key = if let Some(rest) = tail.strip_prefix('.') {
            rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$')
                .next()?
        } else {
            let rest = tail.strip_prefix('[')?;
            let quote = rest.chars().next()?;
            if !matches!(quote, '\'' | '"') {
                return None;
            }
            let (key, suffix) = rest[1..].split_once(quote)?;
            if !suffix.starts_with(']') {
                return None;
            }
            key
        };
        if !matches!(key, "MODE" | "DEV" | "PROD" | "BASE_URL" | "SSR")
            && !(key.starts_with("VITE_")
                && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
        {
            return None;
        }
        keys.insert(key.to_owned());
    }
    Some(keys)
}

fn import_table(
    unit: &livepage_rs::Unit,
    calls: &livepage_rs::Imports,
    prefix: &str,
) -> Option<(String, String)> {
    let mut source = String::new();
    let mut fields = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for (i, id) in unit
        .static_imports()
        .iter()
        .map(String::as_str)
        .chain(["react", "react/jsx-runtime"])
        .enumerate()
    {
        if !seen.insert(id) {
            continue;
        }
        let key = serde_json::to_string(id).ok()?;
        let lib = matches!(id, "react" | "react/jsx-runtime");
        let names = unit.imports.get(id);
        if !lib && names?.is_empty() {
            writeln!(source, "import {key};").ok()?;
            write!(fields, "[{key}]:{{}},").ok()?;
            continue;
        }
        writeln!(source, "import * as {prefix}{i} from {key};").ok()?;
        if lib || names?.contains("*") {
            write!(fields, "[{key}]:{prefix}{i},").ok()?;
        } else {
            write!(fields, "[{key}]:{{__esModule:true,").ok()?;
            for symbol in names? {
                let name = serde_json::to_string(symbol).ok()?;
                if calls.get(id).is_some_and(|set| set.contains(symbol)) {
                    write!(
                        fields,
                        "[{name}](){{return {prefix}{i}[{name}](...arguments)}},"
                    )
                    .ok()?;
                } else {
                    write!(fields, "get [{name}](){{return {prefix}{i}[{name}]}},").ok()?;
                }
            }
            fields.push_str("},");
        }
    }
    Some((source, fields))
}

fn capture_source(
    unit: &livepage_rs::Unit,
    calls: &livepage_rs::Imports,
    capture: &str,
    keys: &BTreeSet<String>,
    component: Option<&livepage_rs::Unit>,
) -> Option<String> {
    let (mut source, fields) = import_table(unit, calls, "m")?;
    let mut values = String::new();
    for key in keys {
        write!(values, "{key}:import.meta.env.{key},").ok()?;
    }
    let mut sibling = String::new();
    if let Some(component) = component {
        let (imports, deps) = import_table(component, &livepage_rs::Imports::new(), "c")?;
        source.push_str(&imports);
        write!(sibling, ",{{{deps}}}").ok()?;
    }
    writeln!(source, "{capture}([{{{fields}}},{{{values}}}{sibling}]);").ok()?;
    Some(source)
}

pub(super) fn script(html: &str) -> Option<&str> {
    let lower = html.to_ascii_lowercase();
    if lower.contains("content-security-policy")
        || lower.contains("<base ")
        || lower.contains("integrity=")
    {
        return None;
    }
    let mut tags = html.split("<script ").skip(1).filter_map(|tail| {
        let tag = tail.split_once('>')?.0;
        tag.contains("type=\"module\"").then_some(tag)
    });
    let tag = tags.next()?;
    if tags.next().is_some() || tag.contains("async") {
        return None;
    }
    tag.split_once("src=\"")?.1.split_once('"').map(|p| p.0)
}

pub(super) fn prepare(project: &Project, original: &Site) -> Option<Vec<u8>> {
    if crate::limits::pressure() {
        if env::var("LIVEPAGE_PROFILE").as_deref() == Ok("1") {
            eprintln!("livepage production graph skipped: memory pressure");
        }
        return None;
    }
    if !graph_enabled()
        || project.inputs.iter().any(|(name, src)| {
            name.starts_with("vite.config.")
                && !name.contains(".dev.")
                && !livepage_rs::Rules::supports_linked_react(src)
        })
    {
        return None;
    }
    let draft = &project.graph.draft;
    let html = project
        .inputs
        .get("index.html")
        .map(|s| std::borrow::Cow::Borrowed(s.as_str()))
        .or_else(|| draft.text("index.html"))?;
    let name = script(&html)?
        .trim_start_matches("./")
        .trim_start_matches('/');
    if (project.graph.entry != "index.html" && name != project.graph.entry)
        || !name.starts_with("src/")
        || !(name.ends_with(".tsx") || name.ends_with(".jsx"))
    {
        return None;
    }
    let text = draft.text(name)?;
    let mut unit = livepage_rs::compile(name, &text).ok()?;
    let calls = crate::prepared::namespace::narrow(&mut unit, &text);
    if unit.vite
        || !unit.imports.contains_key("react-dom/client")
        || unit.imports.len() > 64
        || unit.code.contains("import(")
        || unit.code.contains("exports.")
        || text.contains("@jsx")
    {
        return None;
    }
    let mut files = project.checkout();
    if files
        .keys()
        .any(|p| p.ends_with(".html") && p != "index.html" && !p.starts_with("public/"))
    {
        return None;
    }
    let globs = super::globs::Globs::read(&files)?;
    let (root, component) = root::prepare(&files, name, &unit).unzip();
    if !globs.excludes(name) && root.as_ref().is_none_or(|r| !globs.excludes(&r.name)) {
        return None;
    }
    let capture = format!("__bind_v2_{}", &sha256(&text)[..24]);
    let keys = environment(&unit.code)?;
    let mut table = capture_source(&unit, &calls, &capture, &keys, component.as_ref())?;
    // File-based CSS scanners must still see the original candidates.
    // The comment never executes. Verify the resulting styles below.
    table.push_str("/*\n");
    table.push_str(&text.replace("*/", "* /"));
    table.push_str("\n*/");
    files.insert(name.into(), Arc::new(table));
    let mut graph = project
        .vite_with_files("./", ViteConfig::Project, files)
        .ok()?;
    // A public HTML asset is copied verbatim. An additional Vite HTML
    // entry can mount the same graph differently and must be rebuilt.
    if [original, &graph].iter().any(|site| {
        site.keys()
            .any(|p| p.ends_with(".html") && p != "index.html" && !project.assets.contains_key(p))
    }) {
        return None;
    }
    // Replacing the root must not change the stylesheet scan.
    let css = |s: &Site| {
        s.iter()
            .filter(|(k, _)| k.ends_with(".css"))
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect::<Site>()
    };
    if css(&graph) != css(original) {
        if env::var("LIVEPAGE_PROFILE").as_deref() == Ok("1") {
            eprintln!("livepage production graph skipped: stylesheet changed");
        }
        return None;
    }
    let skip = |why: &str| {
        if env::var("LIVEPAGE_PROFILE").as_deref() == Ok("1") {
            eprintln!("livepage production graph skipped: {why}");
        }
        None
    };
    let Some(path) = graph
        .get("index.html")
        .and_then(|doc| script(doc))
        .and_then(|p| p.strip_prefix("./"))
        .map(str::to_owned)
    else {
        return skip("custom entry");
    };
    if !path.ends_with(".js") || graph.keys().any(|k| k.ends_with(".map")) {
        return skip("entry format");
    }
    let Some(chunk) = graph.get(&path) else {
        return skip("missing entry");
    };
    if chunk.matches(&capture).count() != 1 || !chunk.contains(&format!("{capture}(")) {
        return skip("transformed binding");
    }
    // A shared or lazy chunk can import symbols from the entry. Preserve
    // Vite's paths and exports, even in a cycle. The versioned call above
    // is part of the chunk's hash. Bump its version with this footer.
    if !path.starts_with("assets/")
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._/".contains(&b))
        || chunk.contains("__livepage_bindings")
    {
        return skip("custom chunk");
    }
    let exports = format!(
        "{chunk}\nvar {capture}_table;function {capture}(v){{{capture}_table=v}}export{{{capture}_table as __livepage_bindings}};"
    );
    graph.insert(path.clone(), Arc::new(exports));
    let raw = postcard::to_stdvec(&Graph {
        entry: name.into(),
        root,
        path,
        keys,
        files: graph,
    })
    .ok()?;
    (raw.len() <= 16 << 20).then(|| lz4_flex::compress_prepend_size(&raw))
}

impl Graph {
    pub(super) fn link(&self, project: &Project, entry: &str, module: &str) -> Option<Site> {
        let draft = &project.graph.draft;
        let component = self.root.as_ref().filter(|root| root.name == entry);
        let marker = if component.is_some() {
            crate::prepared::binding::SCRIPT
        } else {
            "__lp_entry.js"
        };
        if !graph_enabled()
            || self.entry != entry && component.is_none()
            || draft.is_open()
            || !project.layers.as_ref()?.disjoint(draft)
            || !project.frame.as_ref().is_some_and(|f| {
                f.revision == draft.revision
                    && f.dev_port.is_none()
                    && f.site
                        .as_ref()
                        .is_some_and(|site| site.contains_key(marker))
            })
        {
            return None;
        }
        for name in draft.local_names() {
            let s = draft.text(name)?;
            if s.contains("process.env") || s.contains("import.meta.glob") || s.contains("@jsx") {
                return None;
            }
            if name == entry {
                let classes =
                    |line: &&str| line.contains("className") || line.contains("classList");
                if !s
                    .lines()
                    .filter(classes)
                    .eq(draft.template_text(name)?.lines().filter(classes))
                    && (component.is_none() || !root::same_classes(draft.template_text(name)?, &s))
                {
                    return None;
                }
            } else if draft.template_text(name).is_some()
                || !matches!(name.rsplit_once('.')?.1, "ts" | "js")
                || crate::prepared::component::functions(&s).is_none()
            {
                return None;
            }
        }
        let bootstrap = if let Some(root) = component {
            root.bootstrap(module, &draft.text(entry)?)?
        } else {
            if !environment(module.split_once("__env")?.1)?.is_subset(&self.keys) {
                return None;
            }
            format!("({module})(id=>bindings[0][id],bindings[1]);")
        };
        let (dir, file) = self.path.rsplit_once('/')?;
        if !self.files.contains_key(&self.path) {
            return None;
        }
        let script =
            format!("import {{__livepage_bindings as bindings}} from './{file}';\n{bootstrap}");
        let path = format!("{dir}/entry-{}.js", &sha256(&script)[..20]);
        let html = self.files.get("index.html")?;
        let src = format!("src=\"./{}\"", self.path);
        if html.matches(&src).count() != 1 {
            return None;
        }
        let html = html.replace(&src, &format!("src=\"./{path}\""));
        let mut files = self.files.clone();
        if files.insert(path, Arc::new(script)).is_some() {
            return None;
        }
        files.insert("index.html".into(), Arc::new(html));
        Some(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_link_known_client_bindings() {
        let keys = environment("__env.MODE + __env['VITE_SITE'] + __env[\"DEV\"]");
        assert_eq!(
            keys,
            Some(BTreeSet::from([
                "MODE".into(),
                "VITE_SITE".into(),
                "DEV".into()
            ]))
        );
        for code in [
            "__env[name]",
            "__env.SECRET",
            "__env",
            "__env.PROD_MORE",
            "__env['VITE_A-b']",
        ] {
            assert!(environment(code).is_none());
        }
    }

    #[test]
    fn require_one_synchronous_module_entry() {
        let entry = r#"<script type="module" src="./main.js"></script>"#;
        assert_eq!(script(entry), Some("./main.js"));
        assert!(script(&entry.repeat(2)).is_none());
        for tag in ["integrity=\"abc\"", "async"] {
            assert!(script(&entry.replace(" src", &format!(" {tag} src"))).is_none());
        }
        assert!(script(&format!("<base href=\"/\">{entry}")).is_none());
    }
}
