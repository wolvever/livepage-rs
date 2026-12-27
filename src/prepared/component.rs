// The prepared build owns framework instances and resolved imports. Compile
// only a replacement module and (optionally) a new, adjacent JS/TS helper.
// If the edit needs resolution or a transform we cannot reproduce, use Vite.
use super::binding;
use crate::project::{Site, sha256};
use livepage_rs::{Draft, Edit, compile};
use std::sync::Arc;
use swc_core::{
    common::{FileName, SourceMap},
    ecma::{
        ast::{Decl, Expr, Module, ModuleDecl, ModuleItem, Pat},
        parser::{Syntax, TsSyntax, parse_file_as_module},
    },
};

fn parse(source: &str) -> Option<Module> {
    let file = SourceMap::default().new_source_file(FileName::Anon.into(), source.to_owned());
    let mut errors = Vec::new();
    let module = parse_file_as_module(
        &file,
        Syntax::Typescript(TsSyntax::default()),
        Default::default(),
        None,
        &mut errors,
    )
    .ok()?;
    errors.is_empty().then_some(module)
}

// Inlining a helper with module-level effects could create a second singleton.
// Only instantiate declarations. Leave full module semantics to Vite.
fn functions(source: &str) -> Option<Vec<String>> {
    let mut names = vec![];
    for item in parse(source)?.body {
        let ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) = item else {
            return None;
        };
        match export.decl {
            Decl::Fn(f) if !f.declare && !f.function.is_async && !f.function.is_generator => {
                names.push(f.ident.sym.to_string())
            }
            Decl::Var(v) if v.kind == swc_core::ecma::ast::VarDeclKind::Const => {
                for d in v.decls {
                    let (Pat::Ident(id), Some(Expr::Arrow(f))) = (d.name, d.init.as_deref()) else {
                        return None;
                    };
                    if f.is_async {
                        return None;
                    }
                    names.push(id.sym.to_string());
                }
            }
            _ => return None,
        }
    }
    Some(names)
}

#[derive(Clone)]
pub struct Pending {
    name: String,
    old: Arc<String>,
    added: Option<String>,
}

impl Pending {
    pub fn new(draft: &Draft, edit: &Edit, previous: Option<&Self>) -> Option<Self> {
        // Recompile the pair against the original Vite boundary. The edited
        // component's hash and imports no longer describe the built module.
        if let Some(pair) = previous
            && let Some(helper) = &pair.added
            && edit
                .changes
                .iter()
                .all(|(path, change)| change.is_some() && (path == &pair.name || path == helper))
        {
            return Some(pair.clone());
        }
        if edit.changes.len() > 2 {
            return None;
        }
        let mut original = None;
        let mut added = None;
        for (key, value) in &edit.changes {
            value.as_ref()?;
            if let Some(old) = draft.shared_text(key) {
                if original.replace((key.clone(), old)).is_some() {
                    return None;
                }
            } else {
                added = Some(key.clone());
            }
        }
        let (name, old) = original?;
        Some(Self { name, old, added })
    }

    pub fn patch(&self, tools: &crate::tools::Tools, site: &Site, draft: &Draft) -> Option<Site> {
        let name = &self.name;
        let old = &self.old;
        let new = draft.text(name)?;
        if self.added.is_none() {
            if let Some(page) = binding::patch(site, name, old, &new) {
                return Some(page);
            }
            if let Some(page) = super::literal(tools, site, name, old, &new) {
                return Some(page);
            }
        }
        binding::eligible(site, name, old)?;
        if new.len() > 512 * 1024 {
            return None;
        }
        if name.ends_with(".vue") {
            return self.vue(site, draft, &new);
        }
        let hash = sha256(&format!("{name}\0{old}"));
        let key = format!("lp-module-{}", &hash[..32]);
        if let Some(script) = site.get(binding::SCRIPT)
            && (!binding::active(site)
                || !script.starts_with(&format!("globalThis.__lpComponents={{\"{key}\":")))
        {
            return None;
        }
        if !site
            .iter()
            .any(|(p, src)| p.ends_with(".js") && src.contains(&key))
        {
            return None;
        }
        let before = compile(name, old).ok()?;
        let after = compile(name, &new).ok()?;
        if before.vite
            || after.vite
            || !after.code.contains("default")
            || new.contains("import(")
            || new.contains("import.meta")
            || new.contains("require(")
            || !old
                .split("className=")
                .skip(1)
                .map(|x| x.split(['>', '\n']).next())
                .eq(new
                    .split("className=")
                    .skip(1)
                    .map(|x| x.split(['>', '\n']).next()))
        {
            return None;
        }
        let mut deps = String::new();
        let mut loaded = false;
        for (id, names) in &after.imports {
            if matches!(id.as_str(), "react" | "react/jsx-runtime") {
                continue;
            }
            if let Some(previous) = before.imports.get(id) {
                if !names.is_subset(previous) {
                    return None;
                }
                continue;
            }
            let code = self.helper(id, names, draft)?;
            let id = serde_json::json!(id);
            deps.push_str(&format!("if(id==={id})return {code};"));
            loaded = true;
        }
        if self.added.is_some() && !loaded {
            return None;
        }
        let code = after.code;
        binding::apply(
            site,
            format!(
                r#"globalThis.__lpComponents={{"{key}":lookup=>{{const require=id=>{{{deps}return lookup(id)}};const exports={{}};{code}
return exports.default}}}};"#
            ),
        )
    }

    fn helper(
        &self,
        id: &str,
        names: &std::collections::BTreeSet<String>,
        draft: &Draft,
    ) -> Option<String> {
        let file = id.strip_prefix("./")?;
        if file.contains('/') || !file.ends_with(".js") && !file.ends_with(".ts") {
            return None;
        }
        let path = self
            .name
            .rsplit_once('/')
            .map_or_else(|| file.to_owned(), |(dir, _)| format!("{dir}/{file}"));
        if self.added.as_ref().is_some_and(|p| *p != path) {
            return None;
        }
        let source = draft.text(&path)?;
        if source.len() > 32768
            || source.contains("require(")
            || source.contains("import(")
            || source.contains("import.meta")
        {
            return None;
        }
        let exports = functions(&source)?;
        if names.is_empty() || names.iter().any(|name| !exports.contains(name)) {
            return None;
        }
        let helper = compile(&path, &source).ok()?;
        if helper.vite || !helper.imports.is_empty() {
            return None;
        }
        Some(format!(
            "(()=>{{const exports={{}};{}\nreturn exports}})()",
            helper.code
        ))
    }

    // An independent setup import and a closed interpolation do not need
    // access to component locals, refs or the Vue compiler at edit time.
    fn vue(&self, site: &Site, draft: &Draft, new: &str) -> Option<Site> {
        let old = &self.old;
        let open = new.find("<script")?;
        let start = open + new[open..].find('>')? + 1;
        if !new[open..start].split([' ', '>']).any(|w| w == "setup") {
            return None;
        }
        let body = &new[start..];
        let (added, rest) = if old.starts_with(&new[..start]) {
            let previous = old[start..].split_once("</script>")?.0;
            let script = body.split_once("</script>")?.0;
            let prefix = script.strip_suffix(previous)?;
            (
                prefix,
                format!("{}{}", &new[..start], &body[prefix.len()..]),
            )
        } else {
            let (prefix, tail) = body.split_once("</script>")?;
            (prefix, format!("{}{tail}", &new[..open]))
        };
        let (key, expr) = binding::leaf(site, &self.name, old, &rest)?;
        if !matches!(
            parse(added)?.body.as_slice(),
            [ModuleItem::ModuleDecl(ModuleDecl::Import(_))]
        ) {
            return None;
        }
        let module = compile(
            "setup.ts",
            &format!(
                "{added}\nexport default ({})",
                expr.strip_prefix("{{")?.strip_suffix("}}")?
            ),
        )
        .ok()?;
        if module.vite || module.imports.len() != 1 {
            return None;
        }
        let (id, bindings) = module.imports.first_key_value()?;
        let functions: Vec<_> = bindings.iter().cloned().collect();
        binding::expression(expr, &self.name, &functions)?;
        let code = self.helper(id, bindings, draft)?;
        binding::value(
            site,
            &key,
            &format!(
                "(()=>{{const exports={{}},require=()=>{code};{}\nreturn exports.default}})()",
                module.code
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::functions;
    #[test]
    fn only_inline_named_function_exports() {
        assert_eq!(
            functions("export const plus=(n:number)=>n+1").unwrap(),
            ["plus"]
        );
        for source in [
            "sideEffect();export function f(){}",
            "export const f=fetch('/data')",
            "export async function f(){}",
            "export {x} from './other.js'",
        ] {
            assert!(functions(source).is_none(), "{source}");
        }
    }
}
