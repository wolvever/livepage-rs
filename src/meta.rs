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

impl Macros<'_> {
    fn import(&mut self, file: &str, kind: &str) -> String {
        let id = format!("__lpStatic{}", self.imports.len());
        let path = serde_json::json!(file);
        self.imports
            .push_str(&format!("import {kind}{id} from {path};\n"));
        id
    }

    fn glob(&mut self, args: &[ExprOrSpread]) -> Option<String> {
        let eager = match args {
            [_] => false,
            [_, options] if options.spread.is_none() => {
                let Expr::Object(obj) = &*options.expr else {
                    return None;
                };
                let [PropOrSpread::Prop(prop)] = obj.props.as_slice() else {
                    return None;
                };
                let Prop::KeyValue(kv) = &**prop else {
                    return None;
                };
                if !matches!(&kv.key,PropName::Ident(id) if id.sym=="eager") {
                    return None;
                }
                let Expr::Lit(Lit::Bool(value)) = &*kv.value else {
                    return None;
                };
                value.value
            }
            _ => return None,
        };
        let pattern = string(&args[0])?.strip_prefix("./")?;
        let (dir, ext) = pattern.split_once("*.")?;
        if (!dir.is_empty()
            && (!dir.ends_with('/') || !crate::valid_path(dir.trim_end_matches('/'))))
            || !matches!(ext, "ts" | "js" | "tsx" | "jsx" | "vue" | "mjs" | "json")
        {
            return None;
        }
        let base = self.name.rfind('/').map_or("", |i| &self.name[..=i]);
        let suffix = format!(".{ext}");
        let mut files = self
            .draft
            .names()
            .filter(|p| *p != self.name)
            .filter_map(|p| p.strip_prefix(base))
            .filter(|p| {
                p.strip_prefix(dir)
                    .is_some_and(|tail| !tail.contains('/') && tail.ends_with(&suffix))
            })
            .collect::<Vec<_>>();
        files.sort_unstable();
        let mut result = String::from("({");
        for file in files {
            let path = format!("./{file}");
            let key = serde_json::json!(path);
            let value = if eager {
                self.import(&path, "* as ")
            } else {
                format!("()=>import({key})")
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
