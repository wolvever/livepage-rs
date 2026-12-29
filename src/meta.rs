// Expand only static, relative Vite macros. Unknown patterns, computed
// arguments and additional options stay intact for the project compiler.
use crate::Draft;
use swc_core::{
    common::{Span, Spanned},
    ecma::{
        ast::{
            Callee, Expr, ExprOrSpread, Lit, MemberProp, MetaPropKind, Module, NewExpr, Prop,
            PropName, PropOrSpread,
        },
        visit::{Visit, VisitWith},
    },
};

fn string(arg: &ExprOrSpread) -> Option<&str> {
    if arg.spread.is_none()
        && let Expr::Lit(Lit::Str(s)) = &*arg.expr
    {
        return s.value.as_str();
    }
    None
}
fn meta(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Member(m)
        if matches!(&*m.obj, Expr::MetaProp(p) if p.kind==MetaPropKind::ImportMeta)
        && matches!(&m.prop, MemberProp::Ident(id) if id.sym==name))
}

fn url(node: &NewExpr) -> Option<&str> {
    let [arg, base] = node.args.as_deref()? else {
        return None;
    };
    let file = string(arg)?;
    (matches!(&*node.callee,Expr::Ident(id) if id.sym=="URL")
        && base.spread.is_none()
        && meta(&base.expr, "url")
        && file.starts_with('.')
        && !file.contains(['?', '#']))
    .then_some(file)
}

struct Macros<'a> {
    name: &'a str,
    draft: &'a Draft,
    imports: String,
    changes: Vec<(Span, String)>,
}

#[derive(Default)]
struct GlobOptions<'a> {
    eager: bool,
    import: Option<&'a str>,
    query: &'a str,
}

impl<'a> GlobOptions<'a> {
    fn parse(args: &'a [ExprOrSpread]) -> Option<Self> {
        let mut opts = Self::default();
        let obj = match args {
            [_] => return Some(opts),
            [_, arg] if arg.spread.is_none() => &*arg.expr,
            _ => return None,
        };
        let Expr::Object(obj) = obj else { return None };
        for prop in &obj.props {
            let PropOrSpread::Prop(prop) = prop else {
                return None;
            };
            let Prop::KeyValue(kv) = &**prop else {
                return None;
            };
            let key = match &kv.key {
                PropName::Ident(id) => id.sym.as_ref(),
                PropName::Str(s) => s.value.as_str()?,
                _ => return None,
            };
            match (key, &*kv.value) {
                ("eager", Expr::Lit(Lit::Bool(value))) => opts.eager = value.value,
                ("import", Expr::Lit(Lit::Str(value))) => {
                    opts.import = match value.value.as_str()? {
                        "*" => None,
                        "" => return None,
                        name => Some(name),
                    }
                }
                ("query", Expr::Lit(Lit::Str(value))) => opts.query = value.value.as_str()?,
                _ => return None,
            }
        }
        Some(opts)
    }
}

// One optional recursive component followed by a literal or suffix match.
// Only enumerate extensions held by Draft. Binary assets live in a separate index.
struct Pattern<'a> {
    dir: &'a str,
    recursive: bool,
    leaf: &'a str,
    exclude: bool,
}

fn extension_set(leaf: &str) -> Option<&str> {
    leaf.strip_prefix("*.{")?.strip_suffix('}')
}

impl<'a> Pattern<'a> {
    fn parse(arg: &'a ExprOrSpread, query: &str) -> Option<Self> {
        let path = string(arg)?;
        let exclude = path.starts_with('!');
        let path = path.strip_prefix('!').unwrap_or(path).strip_prefix("./")?;
        let leaf = path.rsplit('/').next()?;
        let dir = path.strip_suffix(leaf)?;
        let recursive = dir.ends_with("**/");
        let dir = dir.strip_suffix("**/").unwrap_or(dir);
        if !dir.is_empty() && !crate::valid_path(dir.strip_suffix('/')?) {
            return None;
        }
        if exclude && leaf == "**" {
            return Some(Self {
                dir,
                recursive: true,
                leaf: "*",
                exclude,
            });
        }
        let supported = |ext: &str| match query {
            "" => matches!(
                ext,
                "ts" | "js" | "tsx" | "jsx" | "vue" | "mjs" | "mts" | "json" | "svg"
            ),
            "?raw" => crate::valid_name(&format!("src/file.{ext}")),
            "?url" => ext == "svg",
            _ => false,
        };
        if let Some(set) = extension_set(leaf) {
            // Brace sets are literal extensions only. A single unsupported
            // alternative must leave the whole call for Vite.
            if !set.contains(',')
                || set.len() > 256
                || !set
                    .split(',')
                    .all(|ext| ext.bytes().all(|b| b.is_ascii_alphanumeric()) && supported(ext))
            {
                return None;
            }
        } else if !supported(leaf.rsplit_once('.')?.1)
            || !crate::valid_path(&leaf.replacen('*', "file", 1))
            || leaf.contains('*') && !leaf.starts_with("*.")
        {
            return None;
        }
        Some(Self {
            dir,
            recursive,
            leaf,
            exclude,
        })
    }

    fn matches(&self, file: &str) -> bool {
        let Some(rest) = file.strip_prefix(self.dir) else {
            return false;
        };
        let name = match rest.rsplit_once('/') {
            Some((_, name)) if self.recursive => name,
            Some(_) => return false,
            None => rest,
        };
        if let Some(set) = extension_set(self.leaf) {
            return name
                .rsplit_once('.')
                .is_some_and(|(_, ext)| set.split(',').any(|s| s == ext));
        }
        match self.leaf.strip_prefix('*') {
            Some(suffix) => name.ends_with(suffix),
            None => name == self.leaf,
        }
    }
}

impl Macros<'_> {
    fn import(&mut self, file: &str, kind: &str) -> String {
        let id = format!("__lpStatic{}", self.imports.len());
        let path = serde_json::json!(file);
        self.imports
            .push_str(&format!("import {kind}{id} from {path};\n"));
        id
    }

    fn glob(&mut self, args: &[ExprOrSpread]) -> Option<String> {
        let opts = GlobOptions::parse(args)?;
        let parse = |arg| Pattern::parse(arg, opts.query);
        let patterns = match &*args[0].expr {
            Expr::Array(array) if args[0].spread.is_none() => array
                .elems
                .iter()
                .map(|item| parse(item.as_ref()?))
                .collect::<Option<Vec<_>>>()?,
            _ => vec![parse(&args[0])?],
        };
        if patterns.iter().all(|pattern| pattern.exclude) {
            return None;
        }
        let base = self.name.rfind('/').map_or("", |i| &self.name[..=i]);
        let mut files = self
            .draft
            .names()
            .filter(|p| *p != self.name)
            .filter_map(|p| p.strip_prefix(base))
            .filter(|p| {
                patterns.iter().any(|rule| !rule.exclude && rule.matches(p))
                    && !patterns.iter().any(|rule| rule.exclude && rule.matches(p))
            })
            .collect::<Vec<_>>();
        files.sort_unstable();
        let mut result = String::from("({");
        for file in files {
            let path = format!("./{file}");
            let key = serde_json::json!(path);
            let spec = format!("{path}{}", opts.query);
            let value = if opts.eager {
                let id = self.import(&spec, "* as ");
                match opts.import {
                    Some(name) => format!("{id}[{}]", serde_json::json!(name)),
                    None => id,
                }
            } else {
                let load = format!("()=>import({})", serde_json::json!(spec));
                match opts.import {
                    Some(name) => format!("{load}.then(m=>m[{}])", serde_json::json!(name)),
                    None => load,
                }
            };
            result.push_str(&format!("{key}:{value},"));
        }
        result.push_str("})");
        Some(result)
    }
}

impl Visit for Macros<'_> {
    fn visit_call_expr(&mut self, node: &swc_core::ecma::ast::CallExpr) {
        if let Callee::Expr(callee) = &node.callee
            && meta(callee, "glob")
            && let Some(code) = self.glob(&node.args)
        {
            self.changes.push((node.span(), code));
        } else {
            node.visit_children_with(self)
        }
    }
    fn visit_new_expr(&mut self, node: &NewExpr) {
        if let Some(path) = url(node)
            && matches!(
                path.rsplit('.').next(),
                Some(
                    "svg"
                        | "jpg"
                        | "jpeg"
                        | "png"
                        | "gif"
                        | "webp"
                        | "ico"
                        | "wasm"
                        | "avif"
                        | "woff"
                        | "woff2"
                        | "ttf"
                        | "mp3"
                        | "mp4"
                        | "webm"
                        | "pdf"
                )
            )
        {
            let id = self.import(&format!("{path}?url"), "");
            self.changes.push((node.span(), format!("new URL({id})")));
        } else if matches!(&*node.callee,Expr::Ident(id) if id.sym=="Worker")
            && let Some(arg) = node.args.as_ref().and_then(|a| a.first())
            && let Expr::New(inner) = &*arg.expr
            && let Some(path) = url(inner)
        {
            let id = self.import(&format!("{path}?worker-url"), "");
            self.changes.push((inner.span(), id));
        } else {
            node.visit_children_with(self)
        }
    }
}

pub(crate) fn expand(module: &Module, name: &str, source: &str, draft: &Draft) -> Option<String> {
    if source.contains("__lpStatic") {
        return None;
    }
    let mut macros = Macros {
        name,
        draft,
        changes: vec![],
        imports: String::new(),
    };
    module.visit_with(&mut macros);
    if macros.changes.is_empty() {
        return None;
    }
    let mut result = source.to_owned();
    for (span, replacement) in macros.changes.into_iter().rev() {
        result.replace_range(span.lo.0 as usize - 1..span.hi.0 as usize - 1, &replacement);
    }
    result.push('\n');
    result.push_str(&macros.imports);
    Some(result)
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
    fn recursive_named_imports_follow_workspace_edits() -> Result<()> {
        let mut graph = Graph::new("src/app.ts".into());
        update(
            &mut graph,
            json!({
                "src/app.ts":"export const pages=import.meta.glob(['./pages/**/*.ts','./pages/*.ts','!./pages/**/skip.ts','!./pages/private/**'],{eager:true,import:'title'})",
                "src/pages/a.ts":"export const title='a'",
                "src/pages/sub/b.ts":"export const title='b'",
                "src/pages/sub/skip.ts":"export const title='skipped'",
                "src/pages/private/c.ts":"export const title='private'"
            }),
        )?;
        let first = graph.render(|_, _| unreachable!())?;
        let app = &first.modules["src/app.ts"];
        assert!(!app.vite && app.contextual);
        assert!(app.code.contains("title"));
        assert_eq!(first.modules.len(), 3);
        graph.freeze()?;
        update(
            &mut graph,
            json!({
                "src/pages/a.ts":null,
                "src/pages/sub/more/d.ts":"export const title='d'"
            }),
        )?;
        let next = graph.render(|_, _| unreachable!())?;
        assert_eq!(next.modules.len(), 3);
        assert!(next.modules.contains_key("src/pages/sub/more/d.ts"));
        assert!(next.modules.contains_key("src/pages/sub/b.ts"));
        Ok(())
    }

    #[test]
    fn recursive_extension_sets_filter_and_deduplicate() -> Result<()> {
        let mut graph = Graph::new("src/app.ts".into());
        update(
            &mut graph,
            json!({
                "src/app.ts":"export const pages=import.meta.glob(['./pages/**/*.{ts,tsx}','./pages/*.ts','!./pages/private/*.{ts,tsx}'])",
                "src/pages/a.ts":"export default 1",
                "src/pages/nested/b.tsx":"export default 2",
                "src/pages/nested/c.jsx":"export default 3",
                "src/pages/private/d.tsx":"export default 4"
            }),
        )?;
        let view = graph.render(|_, _| unreachable!())?;
        assert!(!view.modules["src/app.ts"].vite);
        assert_eq!(view.modules.len(), 3);
        assert!(view.modules.contains_key("src/pages/a.ts"));
        assert!(view.modules.contains_key("src/pages/nested/b.tsx"));
        Ok(())
    }

    #[test]
    fn query_targets_keep_unqualified_keys() -> Result<()> {
        let mut graph = Graph::new("src/app.ts".into());
        update(
            &mut graph,
            json!({
                "src/app.ts":"export const docs=import.meta.glob('./docs/**/*.md',{query:'?raw',import:'default'}); export const icons=import.meta.glob('./icons/*.svg',{import:'default',eager:true,query:'?url'})",
                "src/docs/readme.md":"hello",
                "src/icons/plus.svg":"<svg/>"
            }),
        )?;
        let view = graph.render(|_, _| unreachable!())?;
        let app = &view.modules["src/app.ts"];
        assert!(!app.vite);
        assert!(app.code.contains("\"./docs/readme.md\""));
        assert!(app.code.contains("\"./icons/plus.svg\""));
        assert!(view.modules.contains_key("src/docs/readme.md?raw"));
        assert!(view.modules.contains_key("src/icons/plus.svg?url"));
        Ok(())
    }

    #[test]
    fn unsupported_patterns_and_options_defer_the_whole_call() -> Result<()> {
        for args in [
            "['./*.ts',dynamic]",
            "'./*.ts',{base:'./'}",
            "'./*.png',{query:'?url'}",
            "'./*.ts',{query:'?other'}",
            "'./*/*.ts'",
            "'./pages/**/*.{ts,png}'",
            "'./*.{ts,}'",
            "'./*.{ts}'",
            "'./*.{ts,{js,jsx}}'",
            "'./*.{svg,ts}',{query:'?url'}",
            "'./*.{md,*.txt}',{query:'?raw'}",
        ] {
            let mut graph = Graph::new("src/app.ts".into());
            update(
                &mut graph,
                json!({"src/app.ts":format!("export default import.meta.glob({args})")}),
            )?;
            let view = graph.render(|_, _| unreachable!())?;
            assert!(view.modules["src/app.ts"].vite, "{args}");
        }
        Ok(())
    }
}
