// A single direct JSX sibling can use the entry's resolver. Capture its
// dependencies in the same Vite build. Keep the original component in that
// build so that edits of the entry itself still get the original binding.
use super::Site;
use livepage_rs::Unit;
use std::collections::BTreeSet;
use swc_core::ecma::{
    ast::{
        Decl, DefaultDecl, Expr, Ident, ImportDecl, ImportSpecifier, Module, ModuleDecl,
        ModuleItem, Pat, Stmt, Str, VarDeclKind,
    },
    codegen::to_code,
    parser::TsSyntax,
    visit::{Visit, VisitWith},
};

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
enum Sharing {
    Private,
    Named,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Root {
    pub name: String,
    id: String,
    main: String,
    sharing: Sharing,
    imports: Vec<String>,
}

fn parse(source: &str) -> Option<Module> {
    crate::prepared::component::parse_module(
        source,
        TsSyntax {
            tsx: true,
            ..Default::default()
        },
    )
}

// Other modules may use unchanged named functions, but must not observe
// a different default export via an alias, namespace, or dynamic import.
struct Uses<'a> {
    stem: &'a str,
    sharing: Sharing,
    unsafe_use: bool,
}
impl Uses<'_> {
    fn matches(&self, s: &Str) -> bool {
        let Some(text) = s.value.as_str() else {
            return true;
        };
        let path = text.split(['?', '#']).next().unwrap_or_default();
        let leaf = path.rsplit('/').next().unwrap_or_default();
        leaf.strip_suffix(".jsx")
            .or_else(|| leaf.strip_suffix(".tsx"))
            .unwrap_or(leaf)
            == self.stem
    }
}
impl Visit for Uses<'_> {
    fn visit_import_decl(&mut self, import: &ImportDecl) {
        if !self.matches(&import.src) || import.type_only {
            return;
        }
        self.sharing = Sharing::Named;
        self.unsafe_use |= !import.specifiers.iter().all(|spec| {
            matches!(spec, ImportSpecifier::Named(named) if named.imported.as_ref().is_none_or(|id|id.atom().as_ref() != "default"))
        });
    }
    fn visit_str(&mut self, s: &Str) {
        self.unsafe_use |= self.matches(s);
    }
}

// A fragment may move an existing class attribute to the next line.
// Compare actual JSX attributes only when the cheap line check fails.
pub(super) fn same_classes(old: &str, new: &str) -> bool {
    #[derive(Default)]
    struct Classes(Vec<String>);
    impl Visit for Classes {
        fn visit_jsx_attr(&mut self, attr: &swc_core::ecma::ast::JSXAttr) {
            if matches!(&attr.name,swc_core::ecma::ast::JSXAttrName::Ident(i) if i.sym=="className")
            {
                self.0.push(to_code(attr));
            }
            attr.visit_children_with(self);
        }
    }
    let collect = |source: &str| {
        if source.contains("classList") {
            return None;
        }
        let mut names = Classes::default();
        parse(source)?.visit_with(&mut names);
        (source.matches("className").count() == names.0.len()).then_some(names.0)
    };
    collect(old).is_some_and(|names| collect(new) == Some(names))
}

struct References<'a>(&'a BTreeSet<String>, bool);
impl Visit for References<'_> {
    fn visit_ident(&mut self, id: &Ident) {
        self.1 |= self.0.contains(id.sym.as_ref());
    }
}

// Instantiating the updated module must not replay initialization effects.
// Types, ambient declarations and ordinary functions have no such effects.
fn declarative(source: &str, sharing: Sharing) -> Option<Vec<String>> {
    let module = parse(source)?;
    let mut imports = Vec::new();
    let mut local = BTreeSet::new();
    let mut named = vec![];
    let mut default = None;
    for item in &module.body {
        match item {
            ModuleItem::ModuleDecl(ModuleDecl::Import(i)) => {
                if !i.type_only {
                    imports.push(to_code(i));
                }
            }
            ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(d)) => match &d.decl {
                Decl::Fn(f) => named.push(f),
                Decl::TsInterface(_) | Decl::TsTypeAlias(_) => (),
                _ => return None,
            },
            ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(d)) if d.type_only => {}
            ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultDecl(d)) => {
                let DefaultDecl::Fn(f) = &d.decl else {
                    return None;
                };
                if let Some(id) = &f.ident {
                    local.insert(id.sym.to_string());
                }
                default = Some(None);
            }
            ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultExpr(e)) => {
                default = Some(match &*e.expr {
                    Expr::Ident(id) => Some(id.sym.as_ref()),
                    Expr::Arrow(_) | Expr::Fn(_) => None,
                    _ => return None,
                });
            }
            ModuleItem::Stmt(Stmt::Decl(Decl::Fn(f))) => {
                local.insert(f.ident.sym.to_string());
            }
            ModuleItem::Stmt(Stmt::Decl(Decl::Var(v))) if v.kind == VarDeclKind::Const => {
                for item in &v.decls {
                    let (Pat::Ident(id), Some(Expr::Arrow(_) | Expr::Fn(_))) =
                        (&item.name, item.init.as_deref())
                    else {
                        return None;
                    };
                    local.insert(id.id.sym.to_string());
                }
            }
            ModuleItem::Stmt(Stmt::Decl(Decl::TsModule(m))) if m.declare => {}
            ModuleItem::Stmt(
                Stmt::Empty(_) | Stmt::Decl(Decl::TsInterface(_) | Decl::TsTypeAlias(_)),
            ) => {}
            _ => return None,
        }
    }
    if default?.is_some_and(|name| !local.contains(name)) {
        return None;
    }
    if matches!(sharing, Sharing::Named) {
        let mut refs = References(&local, false);
        for f in named {
            f.visit_with(&mut refs);
        }
        if refs.1 {
            return None;
        }
    }
    Some(imports)
}

fn sibling(files: &Site, main: &str, module: &str) -> Option<String> {
    let dir = main.rsplit_once('/')?.0;
    let leaf = module.strip_prefix("./")?;
    if leaf.contains('/') || leaf.contains(['?', '#', '\\']) {
        return None;
    }
    let path = format!("{dir}/{leaf}");
    if path.ends_with(".tsx") || path.ends_with(".jsx") {
        return files.contains_key(&path).then_some(path);
    }
    let mut choices = ["js", "mjs", "ts", "mts", "tsx", "jsx", "json"]
        .map(|ext| format!("{path}.{ext}"))
        .into_iter()
        .filter(|p| files.contains_key(p));
    let only = choices.next()?;
    (choices.next().is_none()
        && !files.contains_key(&path)
        && (only.ends_with(".tsx") || only.ends_with(".jsx")))
    .then_some(only)
}

pub(super) fn prepare(files: &Site, entry: &str, unit: &Unit) -> Option<(Root, Unit)> {
    let main = files.get(entry)?;
    if main
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
        .any(|word| {
            matches!(
                word,
                "await" | "require" | "export" | "__LpStart" | "__lpEntry"
            )
        })
    {
        return None;
    }
    let mut choices = unit.imports.iter().filter_map(|(id, symbols)| {
        let path = sibling(files, entry, id)?;
        Some((path, id, symbols))
    });
    let (name, id, symbols) = choices.next()?;
    if choices.next().is_some() || symbols.len() != 1 || !symbols.contains("default") {
        return None;
    }
    let source = files.get(&name)?;
    if source.len() > 128 * 1024
        || ["@jsx", "require(", "import.meta", "process.env"]
            .iter()
            .any(|s| source.contains(s))
    {
        return None;
    }
    let stem = name.rsplit_once('/')?.1.rsplit_once('.')?.0;
    if unit.imports.keys().any(|other| {
        if other == id {
            return false;
        }
        let path = other.split(['?', '#']).next().unwrap_or_default();
        let leaf = path.rsplit('/').next().unwrap_or_default();
        leaf == stem || leaf.rsplit_once('.').is_some_and(|(base, _)| base == stem)
    }) {
        return None;
    }
    let mut uses = Uses {
        stem,
        sharing: Sharing::Private,
        unsafe_use: false,
    };
    let token = format!("/{stem}");
    for (path, text) in files {
        if path != entry
            && text.contains(&token)
            && matches!(
                path.rsplit_once('.'),
                Some((_, "tsx" | "jsx" | "js" | "ts" | "mjs" | "mts"))
            )
        {
            parse(text)?.visit_with(&mut uses);
            if uses.unsafe_use {
                return None;
            }
        }
    }
    let imports = declarative(source, uses.sharing)?;
    let component = livepage_rs::compile(&name, source).ok()?;
    if component.vite
        || component.code.contains("import(")
        || component.imports.len() > 64
        || component
            .imports
            .iter()
            .any(|(id, names)| names.contains("*") && id != "react")
    {
        return None;
    }
    Some((
        Root {
            sharing: uses.sharing,
            name,
            id: id.clone(),
            main: unit.code.clone(),
            imports,
        },
        component,
    ))
}

impl Root {
    pub fn bootstrap(&self, factory: &str, source: &str) -> Option<String> {
        // A removed or reordered import can change side effects. Extra
        // imports were already proven to be local pure helpers by Pending.
        let imports = declarative(source, self.sharing)?;
        let mut next = imports.iter();
        if self.imports.iter().any(|old| !next.any(|item| item == old)) {
            return None;
        }
        let id = serde_json::to_string(&self.id).ok()?;
        Some(format!(
            "const __lpRoot={{__esModule:true,default:({factory})(id=>bindings[2][id])}};\n((require,__env)=>{{const exports={{}};{}\n}})(id=>id==={id}?__lpRoot:bindings[0][id],bindings[1]);",
            self.main
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = "import Root from './Shell';import {createRoot} from 'react-dom/client';createRoot(document.body).render(<Root/>);";
    const VIEW: &str = "import {useState} from 'react';declare global {interface Window {title:string}} export function Title(){return <span/>} const View=()=>{const [v]=useState(0);return <Title/>};export default View;";
    fn sibling_graph(view: &str, other: &str) -> Option<Root> {
        let main = "src/ui/entry.tsx";
        let files = Site::from([
            (main.into(), MAIN.to_owned().into()),
            ("src/ui/Shell.tsx".into(), view.to_owned().into()),
            ("src/other.tsx".into(), other.to_owned().into()),
        ]);
        let unit = livepage_rs::compile(main, MAIN).unwrap();
        prepare(&files, main, &unit).map(|p| p.0)
    }

    #[test]
    fn wrapper_can_move_existing_jsx_classes_but_cannot_add_new_ones() {
        let src = r#"const C=()=> <div className="p-4"/>"#;
        let updated = r#"const C=()=> <> <div className="p-4"/><i/></>"#;
        assert!(same_classes(src, updated));
        assert!(!same_classes(src, &updated.replace("p-4", "line-clamp-2")));
        assert!(!same_classes(
            src,
            &format!("{updated};el.className='hidden'")
        ));
    }

    #[test]
    fn reuse_an_isolated_component_and_its_original_imports() {
        let root = sibling_graph(VIEW, "import {Title} from './ui/Shell'").unwrap();
        let changed = format!(
            "import {{next}} from './math';{}",
            VIEW.replace("useState(0)", "useState(next(0))")
        );
        let code = root.bootstrap("lookup=>()=>42", &changed).unwrap();
        assert!(code.contains("id=>bindings[2][id]"));
        assert!(code.contains("id===\"./Shell\"?__lpRoot"));
        assert!(code.contains("react-dom/client"));
        assert!(
            root.bootstrap(
                "lookup=>()=>0",
                &VIEW.replace("from 'react'", "from 'other'")
            )
            .is_none()
        );
        assert!(
            root.bootstrap("lookup=>()=>0", &format!("run();{VIEW}"))
                .is_none()
        );
        assert!(sibling_graph("export default function Shell(){return <main/>}", "").is_some());
    }

    #[test]
    fn bootstrap_requires_a_single_synchronous_consumer() {
        for extra in [
            "await start();",
            "require('./other');",
            "export const started=true;",
            "import Alias from '@/Shell'; console.log(Alias);",
        ] {
            let entry = "src/ui/entry.tsx";
            let main = format!("{MAIN}\n{extra}");
            let files = Site::from([
                (entry.into(), main.clone().into()),
                ("src/ui/Shell.tsx".into(), VIEW.to_owned().into()),
            ]);
            let unit = livepage_rs::compile(entry, &main).unwrap();
            assert!(prepare(&files, entry, &unit).is_none(), "{extra}");
        }
    }

    #[test]
    fn fall_back_for_effects_shared_identity_or_unsafe_resolution() {
        for other in [
            "import Other from './ui/Shell'",
            "import * as ns from '@/ui/Shell.tsx'",
            "import {default as Other} from './ui/Shell'",
            "export * from './ui/Shell'",
            "import('./ui/Shell')",
        ] {
            assert!(sibling_graph(VIEW, other).is_none(), "{other}");
        }
        assert!(
            sibling_graph(
                &VIEW.replace("<span/>", "<View/>"),
                "import {Title} from './ui/Shell'"
            )
            .is_none()
        );
        for side_effect in [
            "boot();",
            "const state = init();",
            "let state = 0;",
            "import.meta.env.DEBUG;",
        ] {
            assert!(sibling_graph(&format!("{side_effect}{VIEW}"), "").is_none());
        }
        let files = Site::from([
            ("src/ui/Shell.tsx".into(), String::new().into()),
            ("src/ui/Shell.jsx".into(), String::new().into()),
        ]);
        assert!(sibling(&files, "src/ui/main.tsx", "./Shell").is_none());
        assert!(sibling(&files, "src/main.tsx", "./ui/Shell.tsx").is_none());
    }
}
