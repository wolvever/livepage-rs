// The prepared build owns framework instances and resolved imports. Compile
// only a replacement module and (optionally) adjacent JS/TS helpers.
// If the edit needs resolution or a transform we cannot reproduce, use Vite.
use super::binding;
use crate::project::{Site, sha256};
use livepage_rs::{Draft, Edit, compile};
use std::{collections::BTreeSet, sync::Arc};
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

// A new, unreferenced helper has no render work. Keep Vite responsible for
// discovery (including glob imports), shadowed modules and custom transforms.
pub(crate) fn standalone(draft: &Draft, base: &Site) -> bool {
    if draft.is_open() {
        return false;
    }
    let mut additions = Vec::new();
    for path in draft.local_names() {
        let Some((stem, "js" | "ts")) = path.rsplit_once('.') else {
            return false;
        };
        if base.contains_key(path) || !stem.starts_with("src/") || additions.len() >= 8 {
            return false;
        }
        let leaf = stem.rsplit('/').next().unwrap_or_default();
        if leaf == "index" || leaf.contains('.') || leaf.is_empty() {
            return false;
        }
        let Some(source) = draft.text(path) else {
            return false;
        };
        // Strings and templates can introduce CSS candidates or imports.
        if source.len() > 32768
            || source.contains(['\'', '"', '`', '\\'])
            || source.contains("import")
            || source.contains("require")
            || !parse(&source).is_some_and(|module| {
                module.body.iter().all(|item| {
                    matches!(item, ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export))
                    if matches!(export.decl, Decl::Fn(_) | Decl::Var(_)))
                })
            })
        {
            return false;
        }
        additions.push(leaf);
    }
    !additions.is_empty()
        && base.iter().all(|(name, text)| {
            if name.starts_with("vite.config.") {
                // Only the standard transforms with static imports are known here.
                if text.contains("require")
                    || text.contains("import(")
                    || text.contains("...")
                    || text.contains("resolveId")
                    || text.contains("configureServer")
                    || text.contains("transform")
                    || text.contains("load(")
                    || text.contains("read")
                {
                    return false;
                }
                if !parse(text).is_some_and(|config| {
                    config.body.iter().all(|item| match item {
                        ModuleItem::ModuleDecl(ModuleDecl::Import(import)) => matches!(
                            import.src.value.as_str(),
                            Some(
                                "vite"
                                    | "path"
                                    | "node:path"
                                    | "@vitejs/plugin-react"
                                    | "@vitejs/plugin-vue"
                                    | "vite-plugin-svgr"
                                    | "@tailwindcss/vite"
                            )
                        ),
                        ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultExpr(_)) => true,
                        _ => false,
                    })
                }) {
                    return false;
                }
            }
            if !livepage_rs::valid_name(name) && !name.ends_with(".mts") && !name.ends_with(".cjs")
            {
                return true;
            }
            !text.contains("import.meta")
                && !text.contains("require.context")
                && !text
                    .split("import")
                    .skip(1)
                    .any(|rest| rest.trim_start().starts_with(['(', '.', '/']))
                && !additions
                    .iter()
                    .any(|leaf| name.contains(leaf) || text.contains(leaf))
        })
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
    added: BTreeSet<String>,
}

impl Pending {
    pub fn new(draft: &Draft, edit: &Edit, previous: Option<&Self>) -> Option<Self> {
        // Recompile against the original Vite boundary. A later write may
        // change any subset of the helpers, or introduce another helper.
        let mut pending = previous
            .filter(|p| !p.added.is_empty() || edit.changes.contains_key(&p.name))
            .cloned();
        let mut added: BTreeSet<_> = draft
            .local_names()
            .filter(|p| draft.template_text(p).is_none())
            .map(str::to_owned)
            .collect();
        for (key, value) in &edit.changes {
            value.as_ref()?;
            if let Some(old) = draft.shared_text(key).filter(|_| !added.contains(key)) {
                if let Some(p) = &pending {
                    if key != &p.name && !p.added.contains(key) {
                        return None;
                    }
                } else {
                    pending = Some(Self {
                        name: key.clone(),
                        old,
                        added: BTreeSet::new(),
                    });
                }
            } else {
                added.insert(key.clone());
            }
        }
        let mut pending = pending?;
        pending.added.extend(added);
        Some(pending)
    }

    pub fn patch(
        &mut self,
        tools: &crate::tools::Tools,
        site: &Site,
        draft: &Draft,
        rules: &livepage_rs::Rules,
        manifest: Option<&str>,
    ) -> Option<Site> {
        let name = &self.name;
        let old = &self.old;
        let new = draft.text(name)?;
        if self.added.is_empty() {
            if name.ends_with(".css") {
                let page = super::rewrite::stylesheet(site, name, old, &new)?;
                self.old = draft.shared_text(name)?;
                return Some(page);
            }
            if !rules.replaces_source(name)
                && let Some(page) = binding::patch(site, name, old, &new)
                    .or_else(|| super::literal(tools, site, name, old, &new))
            {
                return Some(page);
            }
        }
        binding::eligible(site, name, old)?;
        if new.len() > 512 * 1024 {
            return None;
        }
        if name.ends_with(".vue") {
            return self
                .vue(site, draft, &new)
                .or_else(|| self.vue_component(tools, site, &new, rules));
        }
        let hash = sha256(&format!("{name}\0{old}"));
        let key = format!("lp-module-{}", &hash[..32]);
        if let Some(script) = site.get(binding::SCRIPT)
            && (!binding::active(site)
                || (!script.starts_with("/*lp-css*/")
                    && !script.starts_with(&format!("globalThis.__lpComponents={{\"{key}\":"))
                    && !script.starts_with(&format!("globalThis.__lpEdit={{key:\"{key}\""))))
        {
            return None;
        }
        if !site
            .iter()
            .any(|(p, src)| p.ends_with(".js") && src.contains(&key))
        {
            return None;
        }
        let before = rules
            .compile(name, &super::factories::bind(site, name, old)?)
            .ok()?;
        let after = rules
            .compile(name, &super::factories::bind(site, name, &new)?)
            .ok()?;
        if before.vite || after.vite || !after.code.contains("default") || new.contains("require(")
        {
            return None;
        }
        if let Some(page) = (super::rewrite::Replacement {
            name,
            key: &key,
            added: &self.added,
            before: &before,
            after: &after,
        })
        .patch(site, draft)
        {
            return Some(page);
        }
        if !old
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
        let config = manifest.and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
        let mut deps = String::new();
        let mut loaded = 0;
        for (id, names) in &after.imports {
            if matches!(id.as_str(), "react" | "react/jsx-runtime") {
                continue;
            }
            let previous = before.imports.get(id);
            let prepared = config
                .as_ref()
                .and_then(|v| v["livepage"]["imports"][id].as_array());
            if previous.is_some() || prepared.is_some() && !names.is_empty() {
                if names.iter().any(|name| {
                    !previous.is_some_and(|s| s.contains(name))
                        && !prepared.is_some_and(|s| s.iter().any(|item| item == name))
                }) {
                    return None;
                }
                continue;
            }
            let code = self.helper(id, names, draft)?;
            let id = serde_json::json!(id);
            deps.push_str(&format!("if(id==={id})return {code};"));
            loaded += 1;
        }
        if !self.added.is_empty() && loaded != self.added.len() {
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

    fn helper(&self, id: &str, names: &BTreeSet<String>, draft: &Draft) -> Option<String> {
        let file = id.strip_prefix("./")?;
        if file.contains('/') || !file.ends_with(".js") && !file.ends_with(".ts") {
            return None;
        }
        let path = self
            .name
            .rsplit_once('/')
            .map_or_else(|| file.to_owned(), |(dir, _)| format!("{dir}/{file}"));
        if !self.added.is_empty() && !self.added.contains(&path) {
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

    // Recompile a plain SFC against imports captured by the prepared Vite build.
    // Never apply a partial update if another module already owns the script.
    fn vue_component(
        &self,
        tools: &crate::tools::Tools,
        site: &Site,
        new: &str,
        rules: &livepage_rs::Rules,
    ) -> Option<Site> {
        if !self.added.is_empty()
            || !crate::vue::available()
            || [
                "defineProps",
                "defineExpose",
                "defineEmits",
                "defineModel",
                "defineOptions",
                "defineSlots",
                "require(",
            ]
            .iter()
            .any(|needle| new.contains(needle))
        {
            return None;
        }
        let name = &self.name;
        let hash = sha256(&format!("{name}\0{}", self.old));
        let key = format!("lp-vue-{}", &hash[..32]);
        let prefix = format!(r#"globalThis.__lpVue={{"{key}":"#);
        if site
            .get(binding::SCRIPT)
            .is_some_and(|previous| !previous.starts_with(&prefix))
            || !site
                .iter()
                .any(|(path, chunk)| path.ends_with(".js") && chunk.contains(&key))
        {
            return None;
        }
        let (old, new) = if self.old.contains("<style") || new.contains("<style") {
            let (before, css) = crate::stylesheet::split(&self.old)?;
            let (after, next) = crate::stylesheet::split(new)?;
            if css != next {
                return None;
            }
            (before, after)
        } else {
            (self.old.as_str(), new)
        };
        let build = |source: &str| {
            let sfc: livepage_rs::Sfc = serde_json::from_str(
                &tools
                    .run(serde_json::json!({"vue":name,"source":source}))
                    .ok()?,
            )
            .ok()?;
            let mut unit = rules
                .compile(name, &super::factories::bind(site, name, &sfc.code)?)
                .ok()?;
            unit.imports.remove("vue");
            (!unit.vite && sfc.css.is_empty()).then_some(unit)
        };
        let after = build(new)?;
        let before = build(old)?;
        if before.imports != after.imports
            || after.imports.values().any(|names| names.contains("*"))
        {
            return None;
        }
        let code = after.code;
        binding::apply(
            site,
            format!(
                r#"{prefix}require=>{{const exports={{}};{code}
return exports.default}}}};"#
            ),
        )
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
        if !parse(added)?.body.iter().all(|item| {
            matches!(item,
                ModuleItem::ModuleDecl(ModuleDecl::Import(import)) if !import.specifiers.is_empty()
            )
        }) {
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
        if module.vite
            || module.imports.is_empty()
            || (!self.added.is_empty() && module.imports.len() != self.added.len())
        {
            return None;
        }
        let functions: Vec<_> = module.imports.values().flatten().cloned().collect();
        binding::expression(expr, &self.name, &functions)?;
        let mut deps = String::new();
        for (id, names) in &module.imports {
            let code = self.helper(id, names, draft)?;
            let id = serde_json::json!(id);
            deps.push_str(&format!("if(id==={id})return {code};"));
        }
        binding::value(
            site,
            &key,
            &format!(
                "(()=>{{const exports={{}},require=id=>{{{deps}}};{}\nreturn exports.default}})()",
                module.code
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, Site, functions, standalone};

    #[test]
    fn helper_must_be_independent_of_module_discovery() {
        let mut draft = Draft::default();
        let edit = serde_json::json!({"base":0,"changes":{"src/util.ts":"export const n = 42"}});
        draft.apply(&serde_json::from_value(edit).unwrap()).unwrap();
        let base =
            |name: &str, text: &str| Site::from([(name.to_owned(), text.to_string().into())]);
        assert!(standalone(&draft, &base("src/app.ts", "export const x=0")));
        for (path, text) in [
            ("src/util.jsx", ""),
            ("src/app.ts", "import './util'"),
            ("src/app.ts", "import.meta.glob('./*.ts')"),
            ("src/app.ts", "import  (name)"),
            (
                "vite.config.ts",
                "import files from 'auto-routes'; export default files()",
            ),
        ] {
            assert!(!standalone(&draft, &base(path, text)), "{path}: {text}");
        }
    }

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
