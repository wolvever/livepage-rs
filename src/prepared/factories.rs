// The immutable Vite chunk owns the dependency. Only an identical expression
// in the same module can reuse its factory. New imports require resolution.
use crate::project::{Site, sha256};
use std::borrow::Cow;
use swc_core::{
    common::{FileName, SourceMap, Spanned},
    ecma::{
        ast::{Callee, Expr, MemberProp, MetaPropKind},
        parser::{Syntax, TsSyntax, parse_file_as_module},
        visit::{Visit, VisitWith},
    },
};

#[derive(Default)]
struct Calls(Vec<(usize, usize)>);
impl Visit for Calls {
    fn visit_expr(&mut self, expr: &Expr) {
        let capture = match expr {
            Expr::Call(node) => match &node.callee {
                Callee::Import(_) => true,
                Callee::Expr(e) => matches!(&**e,Expr::Member(m)
                    if matches!(&*m.obj, Expr::MetaProp(p) if p.kind==MetaPropKind::ImportMeta)
                    && matches!(&m.prop,MemberProp::Ident(i) if i.sym=="glob")),
                _ => false,
            },
            Expr::New(n) => matches!(&*n.callee,Expr::Ident(i) if i.sym=="URL"||i.sym=="Worker"),
            _ => false,
        };
        if capture {
            let span = expr.span();
            self.0
                .push(((span.lo.0 - 1) as usize, (span.hi.0 - 1) as usize));
        } else {
            expr.visit_children_with(self);
        }
    }
}

pub(super) fn bind<'a>(site: &Site, path: &str, source: &'a str) -> Option<Cow<'a, str>> {
    if !source.contains("import(")
        && !source.contains("import.meta")
        && !source.contains("import (")
    {
        return Some(Cow::Borrowed(source));
    }
    let file = SourceMap::default().new_source_file(FileName::Anon.into(), source.to_owned());
    let mut errors = Vec::new();
    let tree = parse_file_as_module(
        &file,
        Syntax::Typescript(TsSyntax {
            tsx: path.ends_with('x'),
            ..Default::default()
        }),
        Default::default(),
        None,
        &mut errors,
    )
    .ok()?;
    if !errors.is_empty() {
        return None;
    }
    let mut calls = Calls::default();
    tree.visit_with(&mut calls);
    if calls.0.is_empty() || calls.0.len() > 128 {
        return None;
    }
    let mut out = source.to_owned();
    for (a, b) in calls.0.into_iter().rev() {
        let hash = sha256(&format!("{path}\0{}", source.get(a..b)?));
        let key = format!("lp-ref-{}", &hash[..32]);
        if !site
            .iter()
            .any(|(name, chunk)| name.ends_with(".js") && chunk.contains(&key))
        {
            return None;
        }
        out.replace_range(a..b, &format!(r#"require("{key}")()"#));
    }
    Some(Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::{Site, bind, sha256};
    use std::sync::Arc;
    #[test]
    fn dependency_factories_are_bound_to_file_and_expression() {
        let path = "src/Project.tsx";
        let expr = r#"import("./details")"#;
        let id = sha256(&format!("{path}\0{expr}"));
        let key = format!("lp-ref-{}", &id[..32]);
        let site = Site::from([("assets/page.js".into(), Arc::new(key.clone()))]);
        let code = format!(r#"const label="📄"; export const read=()=>{expr}"#);
        assert!(
            bind(&site, path, &code)
                .is_some_and(|s| s.ends_with(&format!(r#"require("{key}")()"#)))
        );
        assert!(bind(&site, "src/Other.tsx", &code).is_none());
        assert!(bind(&site, path, &code.replace("details", "other")).is_none());
        assert!(bind(&site, path, "export const read=x=>import(x)").is_none());
    }
}
