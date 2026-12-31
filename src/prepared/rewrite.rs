// A replacement React module can use the prepared Vite namespaces, new
// private React children, TS helpers and plain styles. Never evaluate arbitrary library code
// in the server or patch the original production files.
use super::binding;
use crate::project::{Site, sha256};
use livepage_rs::{Draft, Imports, Rules, Unit};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const INDEX: &str = "__lp_edit.json";
pub(crate) const ENTRY_TAG: &str = r#"<script src="/site/__lp_entry.js"></script>"#;

#[derive(Deserialize)]
struct Catalog {
    alias: bool,
    tailwind: bool,
    modules: BTreeSet<String>,
}

// A watcher may deliver helpers before their importer. Only hold a prepared
// frame if none of the original files could resolve to the new paths.
pub(crate) fn unreferenced(draft: &Draft, site: &Site, base: &Site) -> bool {
    if !site.contains_key(INDEX) || draft.is_open() {
        return false;
    }
    let mut paths = draft.local_names().peekable();
    if paths.peek().is_none() {
        return false;
    }
    for (i, path) in paths.enumerate() {
        let Some((stem, "css" | "ts" | "js" | "tsx" | "jsx")) = path.rsplit_once('.') else {
            return false;
        };
        if i >= 8 || !path.starts_with("src/") || base.contains_key(path) || !draft.contains(path) {
            return false;
        }
        let leaf = stem.rsplit('/').next().unwrap_or_default();
        let query = format!("/{leaf}");
        if leaf.is_empty()
            || leaf == "index"
            || leaf.contains('.')
            || base
                .iter()
                .any(|(path, text)| livepage_rs::valid_name(path) && text.contains(&query))
        {
            return false;
        }
    }
    true
}

fn local_path(from: &str, id: &str, index: &Catalog) -> Option<String> {
    let path = if let Some(rest) = id.strip_prefix("@/").filter(|_| index.alias) {
        format!("src/{rest}")
    } else if id.starts_with("./") || id.starts_with("../") {
        let mut parts = from.split('/').collect::<Vec<_>>();
        parts.pop();
        for part in id.split('/') {
            match part {
                "." => {}
                ".." => {
                    parts.pop()?;
                }
                other => parts.push(other),
            }
        }
        parts.join("/")
    } else {
        return None;
    };
    Some(path)
}

const EXTENSIONS: [&str; 4] = ["ts", "js", "tsx", "jsx"];

// A hash-pinned preview can reach us before the OS sends any of the
// preceding helper writes. Probe only unresolved static local imports.
pub(crate) fn missing_imports(name: &str, source: &str, site: &Site, draft: &Draft) -> Vec<String> {
    use swc_core::ecma::{
        ast::{ModuleDecl, ModuleItem},
        parser::TsSyntax,
    };
    let mut paths = Vec::new();
    if !name.ends_with(".tsx") && !name.ends_with(".jsx") || source.len() > 512 * 1024 {
        return paths;
    }
    let Some(index) = site
        .get(INDEX)
        .and_then(|s| serde_json::from_str::<Catalog>(s).ok())
    else {
        return paths;
    };
    let Some(module) = super::component::parse_module(
        source,
        TsSyntax {
            tsx: true,
            ..Default::default()
        },
    ) else {
        return paths;
    };
    for item in module.body {
        let ModuleItem::ModuleDecl(ModuleDecl::Import(import)) = item else {
            continue;
        };
        if import.type_only {
            continue;
        }
        let Some(path) = import
            .src
            .value
            .as_str()
            .and_then(|id| local_path(name, id, &index))
        else {
            continue;
        };
        if !path.starts_with("src/") || !livepage_rs::valid_path(&path) || draft.contains(&path) {
            continue;
        }
        let leaf = path.rsplit('/').next().unwrap_or_default();
        if !leaf.contains('.') {
            let candidates = EXTENSIONS.map(|ext| format!("{path}.{ext}"));
            if !candidates.iter().any(|p| draft.contains(p)) {
                paths.extend(candidates);
            }
        } else if matches!(
            leaf.rsplit_once('.'),
            Some((_, "ts" | "tsx" | "js" | "jsx" | "css"))
        ) {
            paths.push(path);
        }
        if paths.len() >= 32 {
            break;
        }
    }
    paths
}

fn resolve(from: &str, id: &str, index: &Catalog, draft: &Draft) -> Option<String> {
    let path = local_path(from, id, index)?;
    if draft.contains(&path) {
        return Some(path);
    }
    let mut matches = EXTENSIONS
        .into_iter()
        .map(|ext| format!("{path}.{ext}"))
        .filter(|f| draft.contains(f));
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
}

fn plain(css: &str) -> bool {
    let lower = css.to_ascii_lowercase();
    css.len() <= 128 * 1024
        && ![
            "url(",
            "@import",
            "@tailwind",
            "@apply",
            "@layer",
            "@config",
            "@source",
            "@theme",
            "@reference",
            "@plugin",
            "@nest",
            "@custom-variant",
        ]
        .iter()
        .any(|p| lower.contains(p))
}

// A prepared page has one script for both reload and live updates. Keep
// the stylesheet command on its own line, followed by the React factory.
pub(super) fn parts(site: &Site) -> Option<(&str, &str)> {
    let Some(script) = site.get(binding::SCRIPT) else {
        return Some(("", ""));
    };
    let body = script.strip_suffix(binding::SIGNAL)?;
    if body.starts_with("/*lp-css*/") {
        return Some(body.split_once('\n').unwrap_or((body, "")));
    }
    Some(("", body))
}

pub(super) fn combined(site: &Site, style: &str, component: String) -> Option<Site> {
    if style.is_empty() {
        return binding::apply(site, component);
    }
    if component.is_empty() {
        return binding::apply(site, style.to_owned());
    }
    // The viewer installs its stylesheet handler only for inline changes.
    if style.len() + component.len() + binding::SIGNAL.len() + 1 > 128 * 1024 {
        return None;
    }
    binding::apply(site, format!("{style}\n{component}"))
}

// Only replace a unique, untransformed source region in a linked asset.
// A stylesheet swap keeps the original cascade position and component state.
pub(super) fn stylesheet(site: &Site, name: &str, old: &str, new: &str) -> Option<Site> {
    let html = site.get("index.html")?;
    let (style, component) = parts(site)?;
    if !plain(old)
        || !plain(new)
        || html.contains("integrity=")
        || html
            .to_ascii_lowercase()
            .contains("content-security-policy")
        || !component.is_empty()
            && !component.starts_with("globalThis.__lpComponents=")
            && !component.starts_with("globalThis.__lpEdit=")
            && binding::literal_body(component).is_none()
    {
        return None;
    }
    let marker = format!("/*lp-{}*/", sha256(name));
    if new.contains(&marker) {
        return None;
    }
    let mut sheets = site
        .iter()
        .filter(|(key, text)| key.ends_with(".css") && text.contains(&marker));
    let (path, sheet) = sheets.next()?;
    if sheets.next().is_some() || !html.contains(path.as_str()) {
        return None;
    }
    let (start, rest) = sheet.split_once(&marker)?;
    let (source, end) = rest.split_once(&marker)?;
    if end.contains(&marker) {
        return None;
    }
    // If PostCSS added prefixes, retain the entire compiled region. We can
    // still append new rules after a complete block, never overwrite its output.
    let replacement = if source.trim() == old.trim() {
        new.to_owned()
    } else if old.trim_end().ends_with('}') {
        format!("{source}\n{}", new.strip_prefix(old)?)
    } else {
        return None;
    };
    let path_js = serde_json::to_string(path).ok()?;
    let prefix = format!("/*lp-css*/globalThis.__lpStyle?.({path_js},");
    if !style.is_empty() && !style.starts_with(&prefix) {
        return None;
    }
    let sheet = format!("{start}{marker}\n{replacement}\n{marker}{end}");
    let version = &sha256(&sheet)[..16];
    let command = format!(r#"{prefix}"{version}");"#);
    let mut next = combined(site, &command, component.to_owned())?;
    next.insert(path.clone(), std::sync::Arc::new(sheet));
    Some(next)
}

fn safe_source(text: &str) -> bool {
    text.len() <= 128 * 1024
        && !text.contains("@jsx")
        && !text.contains("import.meta")
        && !text.contains("import(")
        && !text.contains("require(")
}

// Unknown utility candidates must go through Tailwind. Plain local class
// names and utilities already present in the compiled styles need no scan.
fn covered(site: &Site, css: &str, unit: &Unit) -> bool {
    covered_changes(site, css, unit, "")
}

fn covered_changes(site: &Site, css: &str, unit: &Unit, existing: &str) -> bool {
    let known: BTreeSet<_> = existing.split_whitespace().collect();
    for word in unit.tokens.split_whitespace() {
        if known.contains(word) {
            continue;
        }
        let atom = word
            .rsplit(':')
            .next()
            .unwrap_or(word)
            .trim_start_matches('-');
        let prefix = atom.split('-').next().unwrap_or(atom);
        // A bare word in a label (e.g. "text") is not a color or size.
        const SINGLE: &str = "border grid flex rounded shadow block hidden inline absolute fixed relative sticky underline italic truncate transition grow shrink container contents table visible invisible static transform filter resize isolate antialiased uppercase lowercase capitalize";
        const GROUPS: &str = "bg text border gap grid flex p px py pl pr pt pb m mx my mr ml mt mb h w min max font rounded shadow items justify overflow space opacity tracking leading ring inline sr size select cursor transition duration inset translate scale rotate z basis grow shrink col row object aspect underline whitespace break align top bottom left right ease animate pointer outline decoration divide self place content from to via stroke fill";
        let groups = if atom.contains('-') { GROUPS } else { SINGLE };
        if !word.contains('[') && !groups.split_ascii_whitespace().any(|name| name == prefix) {
            continue;
        }
        let selector = format!(".{}", word.replace(':', "\\:").replace('/', "\\/"));
        let contains = |sheet: &str| {
            sheet.match_indices(&selector).any(|(i, _)| {
                !sheet[i + selector.len()..]
                    .starts_with(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '\\'))
            })
        };
        if !contains(css)
            && !site
                .iter()
                .any(|(path, text)| path.ends_with(".css") && contains(text))
        {
            if std::env::var_os("LIVEPAGE_PROFILE").is_some_and(|v| v == "1") {
                eprintln!("livepage missing utility {word}");
            }
            return false;
        }
    }
    true
}

pub(super) struct Replacement<'a> {
    pub name: &'a str,
    pub key: &'a str,
    pub tokens: &'a str,
    pub family: Option<&'a str>,
    pub added: &'a BTreeSet<String>,
    pub rules: &'a Rules,
    pub before: &'a Imports,
    pub after: &'a Unit,
}

impl Replacement<'_> {
    #[cfg(test)]
    pub fn patch(&self, site: &Site, draft: &Draft) -> Option<Site> {
        self.apply(site, draft, &mut None)
    }

    pub(super) fn apply(
        &self,
        site: &Site,
        draft: &Draft,
        module: &mut Option<std::sync::Arc<String>>,
    ) -> Option<Site> {
        let (style, _) = parts(site)?;
        let index: Catalog = serde_json::from_str(site.get(INDEX)?).ok()?;
        let mut css = String::new();
        let mut imports = BTreeMap::new();
        let mut mapped = BTreeMap::new();
        let mut locals = String::new();
        let mut used = BTreeSet::new();
        for (id, names) in &self.after.imports {
            if matches!(id.as_str(), "react" | "react/jsx-runtime")
                || self.before.get(id).is_some_and(|old| names.is_subset(old))
            {
                continue;
            }
            let path = resolve(self.name, id, &index, draft);
            // A template can already contain the helper an agent imports.
            // Preserve captured namespaces. An uncaptured sibling must contain
            // only exported functions, with no module initialization to replay.
            if let Some(path) = path
                .as_ref()
                .filter(|p| self.added.contains(*p) || !index.modules.contains(*p))
            {
                let text = draft.text(path)?;
                if let Some(added) = self.added.get(path) {
                    let stem = added.rsplit_once('.')?.0;
                    // A nearer file could replace another module's dependency.
                    if draft.under(stem).any(|p| {
                        p != added && (p == stem || p[stem.len()..].starts_with(['.', '/']))
                    }) || !used.insert(added)
                    {
                        return None;
                    }
                } else if self.before.contains_key(id)
                    || !id.starts_with("./")
                    || id[2..].contains('/')
                    || !matches!(path.rsplit_once('.'), Some((_, "ts" | "js")))
                    || text.len() > 32768
                    || !super::component::unmodified(path)
                    || super::component::functions(&text).is_none()
                {
                    return None;
                }
                let literal = serde_json::to_string(id).ok()?;
                if path.ends_with(".css") {
                    // A map does not preserve source order across stylesheets.
                    if !css.is_empty()
                        || path.ends_with(".module.css")
                        || !names.is_empty()
                        || !plain(&text)
                    {
                        return None;
                    }
                    css.push_str(&text);
                    css.push('\n');
                    locals.push_str(&format!("if(id==={literal})return {{}};"));
                } else {
                    // The parent supplies its own React and JSX runtime. Other
                    // dependencies need Vite's resolver and module identity.
                    if !safe_source(&text)
                        || !matches!(
                            path.rsplit_once('.'),
                            Some((_, "ts" | "js" | "tsx" | "jsx"))
                        )
                    {
                        return None;
                    }
                    if self.rules.replaces_source(path)
                        || !super::component::provides(path, &text, names)
                    {
                        return None;
                    }
                    let unit = self.rules.compile(path, &text).ok()?;
                    if unit.vite
                        || unit.code.contains("await ")
                        || unit.code.contains("import(")
                        || unit.code.contains("import.meta")
                        || index.tailwind && !covered(site, &css, &unit)
                        || unit
                            .imports
                            .keys()
                            .any(|p| p != "react" && p != "react/jsx-runtime")
                    {
                        return None;
                    }
                    locals.push_str(&format!("if(id==={literal})return (()=>{{const exports={{}};{}\nreturn exports}})();",unit.code));
                }
            } else {
                let spec = path.as_deref().unwrap_or(id);
                if !index.modules.contains(spec) || names.is_empty() || names.contains("*") {
                    return None;
                }
                imports.insert(spec.to_owned(), names);
                mapped.insert(id, spec.to_owned());
            }
        }
        // A later edit can stop importing a private helper. Keep unused
        // files on disk, but never silently suppress a dependency change.
        if self.added.len() > 32
            || !self
                .added
                .iter()
                .filter(|path| !used.contains(path))
                .all(|path| {
                    let Some((stem, "js" | "ts" | "jsx" | "tsx")) = path.rsplit_once('.') else {
                        return false;
                    };
                    let Some(leaf) = stem.rsplit('/').next() else {
                        return false;
                    };
                    let suffix = format!("/{leaf}");
                    leaf != "index"
                        && !leaf.contains('.')
                        && !draft.names().any(|name| {
                            draft
                                .template_text(name)
                                .is_some_and(|text| text.contains(&suffix))
                        })
                })
        {
            return None;
        }
        if index.tailwind && !covered_changes(site, &css, self.after, self.tokens) {
            return None;
        }
        let Some(family) = self.family else {
            if !imports.is_empty() || !css.is_empty() {
                return None;
            }
            // The browser reloads only the preview frame. Each mount owns
            // fresh state and all static imports retain Vite's module identity.
            // Compile once. The caller supplies either the preview's live
            // bindings or the independent production graph at link time.
            let run = format!(
                "(lookup,__env)=>{{\"use strict\";const exports={{}};const require=id=>{{{locals}return lookup(id)}};(function(){{{}\n}})()}}",
                self.after.code
            );
            let body = format!("globalThis.__lpEntry={{key:\"{}\",run:{run}}};", self.key);
            *module = Some(std::sync::Arc::new(run));
            if body.len() > 128 * 1024 {
                return None;
            }
            let html = site.get("index.html")?;
            let mut next = site.clone();
            if !html.contains(ENTRY_TAG) {
                let lower = html.to_ascii_lowercase();
                if site.contains_key("__lp_entry.js") || lower.contains("content-security-policy") {
                    return None;
                }
                let at = lower.find("<script")?;
                let mut doc = html.as_ref().clone();
                doc.insert_str(at, ENTRY_TAG);
                next.insert("index.html".into(), std::sync::Arc::new(doc));
            }
            next.insert("__lp_entry.js".into(), std::sync::Arc::new(body));
            return Some(next);
        };
        let portable = imports.is_empty()
            && css.is_empty()
            && style.is_empty()
            && !self.after.code.contains("lp-ref-")
            && !self.after.code.contains("__env")
            && !self.after.code.contains("import(")
            && self
                .before
                .keys()
                .all(|id| self.after.imports.contains_key(id));
        let (imports, mapped) = (
            serde_json::to_string(&imports).ok()?,
            serde_json::to_string(&mapped).ok()?,
        );
        let factory = format!(
            "lookup=>{{const aliases={mapped};const require=id=>{{{locals}return lookup(aliases[id]??id)}};const exports={{}};{}\nreturn exports.default}}",
            self.after.code
        );
        if portable {
            *module = Some(std::sync::Arc::new(factory.clone()));
        }
        let version = sha256(&factory);
        let css = serde_json::to_string(&css).ok()?;
        combined(
            site,
            style,
            format!(
                r#"globalThis.__lpEdit={{key:"{}",version:"{version}",family:{family},imports:{imports},css:{css},factory:{factory}}};globalThis.__lpApply?.();"#,
                self.key
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use livepage_rs::compile;
    #[test]
    fn hint_only_checks_missing_local_imports() {
        let site = Site::from([(
            INDEX.into(),
            r#"{"alias":true,"tailwind":false,"modules":[]}"#.to_owned().into(),
        )]);
        let draft = Draft::from_sources(Site::from([(
            "src/known.ts".into(),
            "export const x=1".to_owned().into(),
        )]))
        .unwrap();
        let source = r#"import './known';import 'react';import '@/nested/card.css';import './new';
            import '../../outside';import type {Type} from './type';"#;
        assert_eq!(
            missing_imports("src/Page.tsx", source, &site, &draft),
            [
                "src/nested/card.css",
                "src/new.ts",
                "src/new.js",
                "src/new.tsx",
                "src/new.jsx"
            ]
        );
    }

    #[test]
    fn an_existing_namespace_cannot_be_extended_by_inlining_a_second_copy() {
        let site = Site::from([
            ("index.html".into(), "<head></head>".to_owned().into()),
            (
                INDEX.into(),
                r#"{"alias":true,"tailwind":false,"modules":[]}"#.to_owned().into(),
            ),
        ]);
        let draft = Draft::from_sources(Site::from([(
            "src/math.ts".into(),
            "export function f(){} export function g(){}"
                .to_owned()
                .into(),
        )]))
        .unwrap();
        let name = "src/App.tsx";
        let before = compile(
            name,
            "import {f} from './math';export default function App(){return f()}",
        )
        .unwrap();
        let after = compile(
            name,
            "import {f,g} from './math';export default function App(){return f()===g()}",
        )
        .unwrap();
        let change = Replacement {
            name,
            key: "app",
            tokens: "",
            family: Some("null"),
            added: &BTreeSet::new(),
            rules: &Rules::default(),
            before: &before.imports,
            after: &after,
        };
        assert!(change.patch(&site, &draft).is_none());
    }

    #[test]
    fn new_react_child_requires_prepared_styles_and_shared_dependencies() {
        let name = "src/Card.tsx";
        let mut site = Site::from([
            ("index.html".into(), "<head></head>".to_owned().into()),
            (
                INDEX.into(),
                r#"{"alias":true,"tailwind":true,"modules":[]}"#.to_owned().into(),
            ),
        ]);
        let change = Replacement {
            name: "src/App.tsx",
            key: "app",
            tokens: "",
            family: Some("null"),
            added: &BTreeSet::from([name.to_owned()]),
            rules: &Rules::default(),
            before: &Imports::new(),
            after: &compile(
                "src/App.tsx",
                "import Card from '@/Card';export default function App(){return <Card/>}",
            )
            .unwrap(),
        };
        let child = |text: &str| {
            Draft::from_sources(Site::from([(name.into(), text.to_owned().into())])).unwrap()
        };
        let card = child("export default function Card(){return <div className='p-2'/>}");
        assert!(change.patch(&site, &card).is_none());
        site.insert("style.css".into(), ".p-2{}".to_owned().into());
        assert!(change.patch(&site, &card).is_some());
        let missing = child("export function Card(){return <div/>}");
        assert!(change.patch(&site, &missing).is_none());
        let unknown =
            child("import Button from './button';export default function Card(){return <Button/>}");
        assert!(change.patch(&site, &unknown).is_none());
    }

    #[test]
    fn retain_transformed_rules_when_appending_css() {
        let file = "src/card.css";
        let marker = format!("/*lp-{}*/", sha256(file));
        let mut site = Site::new();
        site.insert(
            "index.html".into(),
            std::sync::Arc::new("<head><link href='styles.css'></head>".into()),
        );
        site.insert(
            "styles.css".into(),
            std::sync::Arc::new(format!(
                "{marker}.box{{-webkit-user-select:none;user-select:none}}{marker}"
            )),
        );
        let before = ".box{user-select:none}";
        let next = stylesheet(&site, file, before, &format!("{before}.tag{{color:red}}")).unwrap();
        assert!(next["styles.css"].contains("-webkit-user-select:none"));
        assert!(next["styles.css"].contains(".tag{color:red}"));
        assert!(stylesheet(&site, file, before, ".box{color:blue}").is_none());
    }
    #[test]
    fn utility_coverage_requires_a_complete_selector() {
        let unit = compile(
            "Page.tsx",
            r#"export default ()=><div className="gap-1 md:flex"/>"#,
        )
        .unwrap();
        let site = Site::new();
        let label = compile(
            "Label.tsx",
            r#"export default ()=><div title="No text yet"/>"#,
        )
        .unwrap();
        assert!(covered(&site, "", &label));
        assert!(covered(&site, r".gap-1{}.md\:flex{}", &unit));
        assert!(!covered(&site, r".gap-12{}.md\:flex{}", &unit));
        assert!(!covered(&site, r".gap-1{}.md\:flex-row{}", &unit));
    }
}
