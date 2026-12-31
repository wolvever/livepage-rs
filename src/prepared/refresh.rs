// Only call a replacement through a stable React family when both renders
// have the same simple state/ref declarations. Effects, custom hooks and
// ambiguous hook calls require a fresh mount, even with identical text.
use swc_core::{
    common::{Span, Spanned},
    ecma::{
        ast::{
            ArrowFunctionBody, CallExpr, Callee, Decl, DefaultDecl, Expr, FunctionBody, Ident,
            IdentName, ImportSpecifier, MemberProp, ModuleDecl, ModuleItem, Pat, Stmt,
        },
        parser::TsSyntax,
        visit::{Visit, VisitWith},
    },
};

#[derive(Default)]
struct Hooks {
    references: usize,
    reset: bool,
}

fn hook(call: &CallExpr) -> Option<&str> {
    let Callee::Expr(callee) = &call.callee else {
        return None;
    };
    let name = match &**callee {
        Expr::Ident(i) => &*i.sym,
        Expr::Member(m) => match &m.prop {
            MemberProp::Ident(i) => &*i.sym,
            _ => return None,
        },
        _ => return None,
    };
    name.starts_with("use").then_some(name)
}

impl Hooks {
    // Count references, including destructuring and optional calls. A hook
    // captured by an alias cannot be matched to a state declaration.
    fn count(&mut self, name: &str) {
        if let Some(tail) = name.strip_prefix("use")
            && (tail.is_empty()
                || tail.starts_with(|c: char| c.is_ascii_uppercase() || c.is_ascii_digit()))
        {
            self.references += 1;
        }
    }
}

impl Visit for Hooks {
    fn visit_ident(&mut self, id: &Ident) {
        self.count(&id.sym);
    }
    fn visit_ident_name(&mut self, id: &IdentName) {
        self.count(&id.sym);
    }
    fn visit_str(&mut self, node: &swc_core::ecma::ast::Str) {
        if let Some(name) = node.value.as_str() {
            self.count(name);
        }
    }

    fn visit_call_expr(&mut self, node: &CallExpr) {
        if matches!(&node.callee, Callee::Expr(e) if matches!(&**e, Expr::Member(m) if matches!(m.prop,MemberProp::Computed(_))))
        {
            self.reset = true;
        }
        node.visit_children_with(self);
    }

    fn visit_import_specifier(&mut self, node: &ImportSpecifier) {
        if let ImportSpecifier::Named(n) = node
            && n.imported
                .as_ref()
                .is_some_and(|i| i.atom().starts_with("use"))
        {
            self.reset = true;
        }
    }
}

fn render<'a>(item: &'a ModuleItem, name: &str) -> Option<Option<&'a FunctionBody>> {
    match item {
        ModuleItem::Stmt(Stmt::Decl(Decl::Fn(f)))
            if f.ident.sym == name && !f.function.is_async && !f.function.is_generator =>
        {
            Some(f.function.body.as_ref())
        }
        ModuleItem::Stmt(Stmt::Decl(Decl::Var(v))) if v.decls.len() == 1 => {
            let var = &v.decls[0];
            if !matches!(&var.name,Pat::Ident(i) if i.id.sym==name) {
                return None;
            }
            match var.init.as_deref()? {
                Expr::Arrow(a) if !a.is_async => Some(match &*a.body {
                    ArrowFunctionBody::FunctionBody(body) => Some(body),
                    ArrowFunctionBody::Expr(_) => None,
                }),
                Expr::Fn(f) if !f.function.is_async && !f.function.is_generator => {
                    Some(f.function.body.as_ref())
                }
                _ => None,
            }
        }
        _ => None,
    }
}

// The replacement executes in a synchronous factory. Nested functions
// keep their own execution context.
#[derive(Default)]
struct AsyncModule(bool);
impl Visit for AsyncModule {
    fn visit_await_expr(&mut self, _: &swc_core::ecma::ast::AwaitExpr) {
        self.0 = true;
    }
    fn visit_function(&mut self, _: &swc_core::ecma::ast::Function) {}
    fn visit_arrow_expr(&mut self, _: &swc_core::ecma::ast::ArrowExpr) {}
    fn visit_for_of_stmt(&mut self, stmt: &swc_core::ecma::ast::ForOfStmt) {
        self.0 |= stmt.is_await;
        stmt.visit_children_with(self);
    }
}

struct Sibling<'a>(&'a str, bool);
impl Visit for Sibling<'_> {
    fn visit_ident(&mut self, id: &Ident) {
        self.1 |= id.sym == self.0;
    }
}

struct Shape<'a> {
    signature: Option<String>,
    siblings: Vec<&'a str>,
    imports: Vec<&'a str>,
}

fn shape(source: &str) -> Option<Shape<'_>> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let module = super::component::parse_module(
        source,
        TsSyntax {
            tsx: true,
            ..Default::default()
        },
    )?;
    if source.contains("await") {
        let mut top = AsyncModule::default();
        module.visit_with(&mut top);
        if top.0 {
            return None;
        }
    }
    let slice = |span: Span| source.get(span.lo.0 as usize - 1..span.hi.0 as usize - 1);
    let mut siblings = Vec::new();
    let mut imports = Vec::new();
    let mut exported = false;
    let mut default = None;
    for item in &module.body {
        let ModuleItem::ModuleDecl(decl) = item else {
            continue;
        };
        match decl {
            ModuleDecl::Import(i) => imports.push(slice(i.span)?),
            ModuleDecl::ExportDefaultDecl(d) => {
                let DefaultDecl::Fn(f) = &d.decl else {
                    return None;
                };
                if f.function.is_async || f.function.is_generator {
                    return None;
                }
                default = Some((&*f.ident.as_ref()?.sym, f.function.body.as_ref()));
            }
            ModuleDecl::ExportDefaultExpr(d) => {
                let Expr::Ident(id) = &*d.expr else {
                    return None;
                };
                default = Some((
                    &*id.sym,
                    module.body.iter().find_map(|item| render(item, &id.sym))?,
                ));
            }
            ModuleDecl::ExportDecl(d) if matches!(d.decl, Decl::Fn(_)) => exported = true,
            ModuleDecl::ExportDecl(d)
                if matches!(d.decl, Decl::TsInterface(_) | Decl::TsTypeAlias(_)) => {}
            ModuleDecl::ExportNamed(d) if d.type_only => {}
            _ => return None,
        }
    }
    let (name, body) = default?;
    if exported {
        // Other importers keep the original named functions and their
        // closures. Refuse changes to their module-level dependencies.
        for item in &module.body {
            if render(item, name).is_none()
                && !matches!(
                    item,
                    ModuleItem::ModuleDecl(
                        ModuleDecl::ExportDefaultExpr(_)
                            | ModuleDecl::ExportDefaultDecl(_)
                            | ModuleDecl::Import(_)
                    )
                )
            {
                let mut refs = Sibling(name, false);
                item.visit_with(&mut refs);
                if refs.1 {
                    return None;
                }
                siblings.push(slice(item.span())?);
            }
        }
    }
    let mut visit = Hooks::default();
    module.visit_with(&mut visit);
    // Count hooks in the entire module but only accept unconditional
    // declarations in this render. Moving a hook to a helper must reset it.
    let mut signature = vec![name];
    if let Some(body) = body {
        for stmt in &body.stmts {
            let Stmt::Decl(Decl::Var(v)) = stmt else {
                continue;
            };
            for var in &v.decls {
                if let Some(Expr::Call(call)) = var.init.as_deref()
                    && matches!(hook(call), Some("useState" | "useRef"))
                {
                    signature.push(slice(var.span)?);
                }
            }
        }
    }
    let signature = (!visit.reset && visit.references + 1 == signature.len())
        .then(|| crate::project::sha256(&signature.join("\0")));
    Some(Shape {
        signature,
        siblings,
        imports,
    })
}

// A missing family key remounts only this component. Compare each browser
// render by key, including after skipped edits and a change of initializer.
pub(super) fn family(old: &str, new: &str) -> Option<String> {
    let old = shape(old)?;
    let new = shape(new)?;
    if old.siblings != new.siblings
        || !old.siblings.is_empty() && !old.imports.iter().all(|i| new.imports.contains(i))
    {
        return None;
    }
    Some(match new.signature {
        None => "null".into(),
        Some(sig) if Some(&sig) == old.signature.as_ref() => r#""base""#.into(),
        Some(sig) => format!(r#""{sig}""#),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reset_effects_and_reject_changed_sibling_exports() {
        let src = "export function Label(){return '字'};export default function A(){const [v,set]=useState(1);return <i>{v}</i>}";
        let base = Some(r#""base""#.to_owned());
        assert_eq!(family(src, &src.replace("{v}", "{v+1}")), base);
        let member = src.replace("useState", "React.useState");
        assert_eq!(family(&member, &member), base);
        let reset = src.replace("useState(1)", "useState(3)");
        assert_ne!(family(src, &reset), base);
        assert_eq!(
            family(src, &reset),
            family(src, &reset.replace("{v}", "{v+1}"))
        );
        assert_eq!(family(src, &src.replace("字", "x")), None);
        let bom = format!("\u{feff}{src}");
        assert_eq!(family(&bom, &bom), base);
        let shared = format!("const price=1;{src}");
        assert_eq!(family(&shared, &shared.replace("price=1", "price=2")), None);
        assert_eq!(family(src, &format!("await boot();{src}")), None);
        let coupled =
            "export function Mirror(){return <A/>}export default function A(){return <i/>}";
        assert_eq!(family(coupled, coupled), None);
        let moved =
            "export default function A(){return <b/>}function other(){const [v,set]=useState(1)}";
        let alias = "import {useEffect as e} from 'react';export default function A(){e(()=>{});return <i/>}";
        for source in [
            src.replace("useState", "useCustom"),
            src.replace("useState", "React['useEffect']"),
            moved.to_string(),
            alias.to_string(),
            "export default function A(){const e=React.useEffect;e(()=>{},[]);return <i/>}".into(),
            "export default function A(){React.useEffect?.(()=>{},[]);return <i/>}".into(),
            "export default function A(){const {useEffect:e}=React;e(()=>{},[]);return <i/>}"
                .into(),
        ] {
            assert_eq!(family(&source, &source), Some("null".into()));
        }
    }
}
