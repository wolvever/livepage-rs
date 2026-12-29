use crate::{Unit, compile};
use anyhow::{Result, bail};
use serde_json::json;

fn module(value: String) -> Unit {
    Unit {
        code: format!("exports.__esModule=true;exports.default={value};"),
        ..Unit::default()
    }
}

pub fn data(text: &str) -> Result<Unit> {
    let value: serde_json::Value = serde_json::from_str(text)?;
    // JSON.parse keeps __proto__ an own data property.
    let mut unit = module(format!("JSON.parse({})", json!(text)));
    if let Some(keys) = value.as_object() {
        for key in keys
            .keys()
            .filter(|k| !matches!(k.as_str(), "default" | "__esModule" | "__proto__"))
        {
            let name = json!(key);
            unit.code
                .push_str(&format!("exports[{name}]=exports.default[{name}];"));
        }
    }
    Ok(unit)
}

pub fn query(path: &str, text: &str, kind: &str) -> Result<Unit> {
    match kind {
        "raw" => Ok(module(json!(text).to_string())),
        "inline"
            if path.ends_with(".css")
                && !["@import", "url(", "@tailwind"]
                    .iter()
                    .any(|pat| text.contains(pat)) =>
        {
            Ok(module(json!(text).to_string()))
        }
        "url" | "inline" if path.ends_with(".svg") => Ok(module(format!(
            "'data:image/svg+xml;charset=utf-8,'+encodeURIComponent({})",
            json!(text)
        ))),
        "worker" | "worker-url" if path.ends_with(".js") || path.ends_with(".ts") => {
            let worker = compile(path, text)?;
            if worker.vite
                || !worker.imports.is_empty()
                || worker.code.contains("require(")
                || worker.code.contains("importScripts(")
            {
                bail!("{path}: cannot resolve worker dependencies natively")
            }
            let url = format!(
                "'data:text/javascript;charset=utf-8,'+encodeURIComponent({})",
                json!(worker.code)
            );
            Ok(module(if kind == "worker" {
                format!("function WorkerFactory(options){{return new Worker({url},options)}}")
            } else {
                url
            }))
        }
        _ => bail!("{path}: cannot resolve query ?{kind}"),
    }
}

pub fn stylesheet(text: &str) -> Unit {
    let mut unit = Unit::default();
    let mut css = text;
    // Keep complex rules and media conditions in Vite.
    while let Some(tail) = css.trim_start().strip_prefix("@import") {
        let Some((rule, rest)) = tail.split_once(';') else {
            break;
        };
        let rule = rule.trim();
        let Some(quote @ ('\'' | '"')) = rule.chars().next() else {
            break;
        };
        let Some(spec) = rule[1..].strip_suffix(quote) else {
            break;
        };
        if !spec.starts_with('.')
            || !spec.ends_with(".css")
            || spec.contains(['\'', '"', '\\'])
            || spec.ends_with(".module.css")
        {
            break;
        }
        unit.imports.entry(spec.to_owned()).or_default();
        unit.styles.push(spec.to_owned());
        css = rest;
    }
    unit.css = css.to_owned();
    unit
}

// An import must precede the rules of its parent regardless of map order.
// Iterative postorder keeps deeply nested or cyclic sheets bounded.
pub fn styles(
    order: Vec<String>,
    modules: &std::collections::BTreeMap<String, std::sync::Arc<Unit>>,
    links: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    mut asset: impl FnMut(&str, &str) -> Result<String>,
) -> Result<String> {
    let mut css = String::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut stack = Vec::new();
    for root in &order {
        stack.push((root, false));
        while let Some((id, append)) = stack.pop() {
            let unit = &modules[id];
            if append {
                crate::css_assets::append(&mut css, &unit.css, |spec| asset(id, spec))?;
                css.push('\n');
            } else if seen.insert(id) {
                if !unit.css.is_empty() {
                    stack.push((id, true));
                }
                if let Some(deps) = links.get(id) {
                    for target in unit.styles.iter().rev().filter_map(|s| deps.get(s)) {
                        stack.push((target, false));
                    }
                }
            }
        }
    }
    Ok(css)
}

pub fn media(mime: &str, data: &str, query: Option<&str>) -> Result<Unit> {
    let uri = json!(format!("data:{mime};base64,{data}"));
    match (mime, query) {
        ("application/wasm", Some("init")) => Ok(module(format!(
            "async imports=>(await WebAssembly.instantiate(await (await fetch({uri})).arrayBuffer(),imports)).instance"
        ))),
        ("application/wasm", None) => bail!("cannot resolve direct WebAssembly imports"),
        (_, None | Some("url" | "inline")) => Ok(module(uri.to_string())),
        _ => bail!("cannot resolve asset query"),
    }
}

#[cfg(test)]
mod tests {
    use crate::{Edit, Graph};
    use anyhow::Result;
    use serde_json::json;

    fn update(graph: &mut Graph, changes: serde_json::Value) -> Result<()> {
        let edit: Edit =
            serde_json::from_value(json!({"base":graph.draft.revision,"changes":changes}))?;
        graph.apply(&edit)
    }

    #[test]
    fn module_resolution_prefers_exact_js_then_typescript_substitutes() -> Result<()> {
        let mut graph = Graph::new("src/app.ts".into());
        update(
            &mut graph,
            json!({
                "src/app.ts":"import './part';import './item.js';import './lib';import './dir';import './price.jsx';import './tax.mjs'",
                "src/part.tsx":"export const a=1","src/part.js":"export const a=2",
                "src/item.tsx":"export const b=3","src/lib.mjs":"export const c=4",
                "src/dir/index.json":"{}","src/price.tsx":"export default 5","src/tax.mts":"export default 6"
            }),
        )?;
        let first = graph.render(|_, _| unreachable!())?;
        let links = &first.links["src/app.ts"];
        assert_eq!(links["./part"], "src/part.js");
        assert_eq!(links["./item.js"], "src/item.tsx");
        assert_eq!(links["./lib"], "src/lib.mjs");
        assert_eq!(links["./dir"], "src/dir/index.json");
        assert_eq!(links["./price.jsx"], "src/price.tsx");
        assert_eq!(links["./tax.mjs"], "src/tax.mts");
        update(&mut graph, json!({"src/item.js":"export default 7"}))?;
        let next = graph.render_next(Some((&first, 1)), |_, _| unreachable!())?;
        assert_eq!(next.links["src/app.ts"]["./item.js"], "src/item.js");
        Ok(())
    }

    #[test]
    fn styles_follow_static_imports_even_when_only_order_changes() -> Result<()> {
        let mut graph = Graph::new("src/app.ts".into());
        update(
            &mut graph,
            json!({
                "src/app.ts":"import './a.css';import './entry';import './z.css'",
                "src/entry.ts":"import './b.css'; import './a.css'",
                "src/a.css":"a{}","src/b.css":"b{}","src/z.css":"z{}"
            }),
        )?;
        let first = graph.render(|_, _| unreachable!())?;
        assert_eq!(&*first.css, "a{}\nb{}\nz{}\n");
        update(
            &mut graph,
            json!({"src/app.ts":"import './z.css';import './entry';import './a.css'"}),
        )?;
        let next = graph.render_next(Some((&first, 1)), |_, _| unreachable!())?;
        assert_eq!(&*next.css, "z{}\nb{}\na{}\n");
        Ok(())
    }

    #[test]
    fn lazy_modules_and_versioned_urls_use_source_order_and_paths() -> Result<()> {
        let mut graph = Graph::new("src/app.ts".into());
        update(
            &mut graph,
            json!({
                "src/app.ts":"export const load=()=>import('./lazy')",
                "src/lazy.ts":"import './a.css';import './z.css'",
                "src/a.css":"a{background:Url(/src/dot.svg?v=2#mark)}",
                "src/z.css":"z{}",
                "src/dot.svg":"<svg/>"
            }),
        )?;
        let frame = graph.render(|_, _| unreachable!())?;
        assert!(
            frame
                .css
                .starts_with("a{background:url(\"data:image/svg+xml;base64,"),
            "{}",
            frame.css
        );
        assert!(frame.css.ends_with("#mark\")}\nz{}\n"));
        Ok(())
    }

    #[test]
    fn css_assets_follow_the_owning_file_and_svg_edits() -> Result<()> {
        let mut graph = Graph::new("src/app.ts".into());
        update(
            &mut graph,
            json!({
                "src/app.ts":"import './main.css';import icon from './icon.svg?inline';export default icon",
                "src/main.css":"@import './styles/base.css';",
                "src/styles/base.css":"p{content:\"url(ignore.svg)\";background:url('../icon.svg#foo'),url(./dot.png),url(https://cdn.test/a.png)}",
                "src/icon.svg":"<svg>ONE</svg>"
            }),
        )?;
        graph.add_media(
            "src/styles/dot.png".into(),
            "image/png",
            "AA==".to_string().into(),
        );
        let first = graph.render(|_, _| unreachable!())?;
        assert!(
            first.css.contains("url(ignore.svg)") && first.css.contains("https://cdn.test/a.png")
        );
        assert!(first.css.contains("data:image/png;base64,AA=="));
        assert!(first.css.contains("data:image/svg+xml") && first.css.contains("#foo"));
        graph.freeze()?;
        update(&mut graph, json!({"src/icon.svg":"<svg>TWO</svg>"}))?;
        let next = graph.render_next(Some((&first, 1)), |_, _| unreachable!())?;
        assert_ne!(first.css, next.css);
        Ok(())
    }

    #[test]
    fn glob_tracks_membership_in_a_frozen_graph() -> Result<()> {
        let mut graph = Graph::new("src/page.ts".into());
        update(
            &mut graph,
            json!({
                "src/page.ts": "export const reports=import.meta.glob('./reports/*.ts',{eager:true})",
                "src/reports/first.ts":"export default 1",
                "src/reports/nested/file.ts":"export default 0"
            }),
        )?;
        let first = graph.render(|_, _| unreachable!())?;
        assert_eq!(first.modules.len(), 2);
        assert!(!first.modules["src/page.ts"].vite);
        graph.freeze()?;
        let mut branch = graph.clone();
        update(
            &mut branch,
            json!({"src/reports/first.ts":null,"src/reports/new.ts":"export default 2"}),
        )?;
        let second = branch.render(|_, _| unreachable!())?;
        assert!(second.modules.contains_key("src/reports/new.ts"));
        assert!(!second.modules.contains_key("src/reports/first.ts"));
        assert!(
            graph
                .render(|_, _| unreachable!())?
                .modules
                .contains_key("src/reports/first.ts")
        );
        Ok(())
    }

    #[test]
    fn static_resources_are_independent_and_dynamic_patterns_defer() -> Result<()> {
        let mut graph = Graph::new("src/app.ts".into());
        update(
            &mut graph,
            json!({
                "src/app.ts":"import url from './icon.png'; import raw from './cost.json?raw'; import {tax} from './cost.json'; export default [url,raw,tax,import.meta.glob(pattern)]",
                "src/cost.json":"{\"tax\":3}"
            }),
        )?;
        graph.add_media("src/icon.png".into(), "image/png", "AA==".to_owned().into());
        let result = graph.render(|_, _| unreachable!())?;
        assert!(result.modules["src/app.ts"].vite);
        assert!(
            result.modules["src/icon.png?url"]
                .code
                .contains("image/png;base64,AA==")
        );
        assert!(result.modules["src/cost.json"].code.contains("JSON.parse"));
        assert!(
            !result.modules["src/cost.json?raw"]
                .code
                .contains("JSON.parse")
        );
        assert!(super::query("job.ts", "import x from './dep'; postMessage(x)", "worker").is_err());
        Ok(())
    }

    #[test]
    fn imported_sheets_keep_cascade_order_and_break_cycles() -> Result<()> {
        let mut graph = Graph::new("src/main.css".into());
        update(
            &mut graph,
            json!({
                "src/main.css":"@import './z.css';@import './a.css';main{}",
                "src/z.css":"@import './main.css';z{}","src/a.css":"a{}"
            }),
        )?;
        assert_eq!(
            &*graph.render(|_, _| unreachable!())?.css,
            "z{}\na{}\nmain{}\n"
        );
        assert!(
            super::stylesheet("@import './a.css' screen;")
                .css
                .contains("@import")
        );
        Ok(())
    }
}
