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
        "url" if path.ends_with(".svg") => Ok(module(format!(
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
    // Keep complex rules, media conditions and paths with assets in Vite.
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
) -> Result<String> {
    let mut css = String::new();
    let mut seen = std::collections::BTreeSet::new();
    for root in &order {
        let mut stack = vec![(root, false)];
        while let Some((id, append)) = stack.pop() {
            let unit = &modules[id];
            if append {
                css.push_str(&unit.css);
                css.push('\n');
            } else if seen.insert(id) {
                stack.push((id, true));
                for spec in unit.styles.iter().rev() {
                    let target = &links[id][spec];
                    if modules[target].css.contains("url(") {
                        bail!("{id}: cannot resolve imported CSS URLs")
                    }
                    stack.push((target, false));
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
        (_, None | Some("url")) => Ok(module(uri.to_string())),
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
