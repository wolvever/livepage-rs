// The prepared build owns framework instances and resolved imports. Compile
// only a replacement module and (optionally) adjacent JS/TS helpers.
// If the edit needs resolution or a transform we cannot reproduce, use Vite.
use super::binding;
use crate::project::{Site, sha256};
use livepage_rs::{Draft, Edit, Imports, Unit};
use std::{
    collections::BTreeSet,
    sync::{Arc, Weak},
};
use swc_core::{
    common::{FileName, SourceMap},
    ecma::{
        ast::{Decl, DefaultDecl, Expr, Module, ModuleDecl, ModuleItem, Pat, Stmt},
        parser::{Syntax, TsSyntax, parse_file_as_module},
    },
};

fn parse(source: &str) -> Option<Module> {
    parse_module(source, TsSyntax::default())
}

pub(crate) fn parse_module(source: &str, syntax: TsSyntax) -> Option<Module> {
    let file = SourceMap::default().new_source_file(FileName::Anon.into(), source.to_owned());
    let mut errors = Vec::new();
    let module = parse_file_as_module(
        &file,
        Syntax::Typescript(syntax),
        Default::default(),
        None,
        &mut errors,
    )
    .ok()?;
    errors.is_empty().then_some(module)
}

// SWC lowers imports to property reads, so missing exports would otherwise
// reach React as undefined. Leave re-exports and ambiguous bindings to Vite.
pub(super) fn provides(path: &str, source: &str, names: &BTreeSet<String>) -> bool {
    fn declares(decl: &Decl, name: &str) -> bool {
        match decl {
            Decl::Fn(f) => !f.declare && f.function.body.is_some() && f.ident.sym == name,
            Decl::Class(c) => !c.declare && c.ident.sym == name,
            Decl::Var(v) => {
                !v.declare
                    && v.decls.iter().any(|d| {
                        d.init.is_some() && matches!(&d.name, Pat::Ident(i) if i.id.sym == name)
                    })
            }
            _ => false,
        }
    }
    if names.is_empty() {
        return true;
    }
    let Some(module) = parse_module(
        source,
        TsSyntax {
            tsx: path.ends_with('x') || path.ends_with(".js"),
            ..Default::default()
        },
    ) else {
        return false;
    };
    names.iter().all(|name| module.body.iter().any(|item| {
        let ModuleItem::ModuleDecl(export) = item else {return false};
        match export {
            ModuleDecl::ExportDecl(d) => declares(&d.decl, name),
            ModuleDecl::ExportDefaultDecl(d) if name == "default" => match &d.decl {
                DefaultDecl::Class(_) => true,
                DefaultDecl::Fn(f) => f.function.body.is_some(),
                _ => false,
            },
            ModuleDecl::ExportDefaultExpr(d) if name == "default" => match &*d.expr {
                Expr::Ident(i) => module.body.iter().any(|item| {
                    matches!(item, ModuleItem::Stmt(Stmt::Decl(decl)) if declares(decl, &i.sym))
                }),
                Expr::Arrow(_) | Expr::Fn(_) | Expr::Class(_) | Expr::Call(_) | Expr::Lit(_) => true,
                _ => false,
            },
            _ => false,
        }
    }))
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

// These source paths can be rewritten even by the standard web integrations.
pub(super) fn unmodified(path: &str) -> bool {
    !path.contains("src/db/supabase.ts") && !path.contains("src/lib/supabase.ts")
}

// Inlining a helper with module-level effects could create a second singleton.
// Only instantiate declarations. Leave full module semantics to Vite.
pub(crate) fn functions(source: &str) -> Option<Vec<String>> {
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

// Repeated edits use the same original Vite module. Retain just its imports
// and marker, never its compiled JS or a strong reference to the output chunk.
struct Boundary {
    key: String,
    path: String,
    chunk: Weak<String>,
    imports: Imports,
    tokens: Arc<String>,
    entry: Option<Entry>,
}

struct Entry {
    calls: Imports,
    order: Vec<String>,
}

impl Entry {
    fn retains_order(&self, before: &Imports, after: &Unit) -> bool {
        after
            .static_imports()
            .iter()
            .filter(|id| before.contains_key(*id))
            .eq(&self.order)
    }
}

impl Boundary {
    fn get(
        slot: &mut Option<Arc<Self>>,
        site: &Site,
        name: &str,
        old: &str,
        compile_old: impl FnOnce(bool) -> Option<Unit>,
    ) -> Option<Arc<Self>> {
        if let Some(saved) = slot {
            let chunk = site.get(&saved.path)?;
            return saved
                .chunk
                .ptr_eq(&Arc::downgrade(chunk))
                .then(|| Arc::clone(saved));
        }
        let kind = if name.ends_with(".vue") {
            "vue"
        } else {
            "module"
        };
        let hash = sha256(&format!("{name}\0{old}"));
        let (key, path, chunk) = [kind, "entry"].into_iter().find_map(|k| {
            let key = format!("lp-{k}-{}", &hash[..32]);
            site.iter()
                .find(|(p, src)| p.ends_with(".js") && src.contains(&key))
                .map(|(path, chunk)| (key, path, chunk))
        })?;
        let is_entry = key.starts_with("lp-entry-");
        let mut unit = compile_old(is_entry)?;
        if unit.vite {
            return None;
        }
        let entry = is_entry.then(|| Entry {
            calls: super::namespace::narrow(&mut unit, old),
            order: unit.static_imports().to_vec(),
        });
        let boundary = Arc::new(Self {
            entry,
            key,
            path: path.clone(),
            chunk: Arc::downgrade(chunk),
            tokens: unit.tokens,
            imports: unit.imports,
        });
        *slot = Some(Arc::clone(&boundary));
        Some(boundary)
    }
}

#[derive(Clone)]
pub struct Pending {
    pub(crate) base: u64,
    name: String,
    old: Arc<String>,
    // Keep the immutable module source for the first logic edit after a label.
    label: Option<Arc<String>>,
    boundary: Option<Arc<Boundary>>,
    module: Option<Arc<String>>,
    // A stylesheet update must leave the owning React boundary intact.
    style: Option<(String, Arc<String>)>,
    added: BTreeSet<String>,
}

impl Pending {
    pub fn new(draft: &Draft, edit: &Edit, previous: Option<&Self>) -> Option<Self> {
        // Recompile against the original Vite boundary. A later write may
        // change any subset of the helpers, or introduce another helper.
        let mut pending = previous
            // A full replacement owns the script until Vite takes over. Keep
            // that owner so a different component is rejected below.
            .filter(|p| {
                p.boundary.is_some()
                    || p.label.is_some()
                    || !p.added.is_empty()
                    || edit.changes.contains_key(&p.name)
            })
            .cloned();
        let mut added: BTreeSet<_> = draft
            .local_names()
            .filter(|p| draft.template_text(p).is_none())
            .map(str::to_owned)
            .collect();
        for (key, value) in &edit.changes {
            // A rollback can remove private helpers. Never delete a
            // dependency belonging to the original module graph here.
            if value.is_none() {
                if draft.template_text(key).is_some() {
                    return None;
                }
                added.remove(key);
                continue;
            }
            if let Some(old) = draft.shared_text(key).filter(|_| !added.contains(key)) {
                if let Some(p) = &mut pending {
                    if edit.changes.len() == 1
                        && key.ends_with(".css")
                        && (p.boundary.is_some() || p.label.is_some())
                        && (p.name.ends_with(".tsx") || p.name.ends_with(".jsx"))
                        && added == p.added
                    {
                        p.style = Some((key.clone(), old));
                        continue;
                    }
                    if key != &p.name && !p.added.contains(key) {
                        return None;
                    }
                } else {
                    pending = Some(Self {
                        base: draft.revision,
                        name: key.clone(),
                        old,
                        label: None,
                        boundary: None,
                        module: None,
                        style: None,
                        added: BTreeSet::new(),
                    });
                }
            } else {
                added.insert(key.clone());
            }
        }
        let mut pending = pending?;
        pending.base = draft.revision;
        pending.added = added;
        Some(pending)
    }

    pub(crate) fn entry_module(&self) -> Option<(&str, &str)> {
        Some((&self.name, self.module.as_deref()?.as_str()))
    }

    // For configurations with asset and development integrations, leave
    // transformed files to Vite. Check both the component and its helpers.
    fn prepared_react(&self) -> bool {
        (self.name.ends_with(".tsx") || self.name.ends_with(".jsx"))
            && unmodified(&self.name)
            && self.added.iter().all(|name| unmodified(name))
    }

    pub fn patch(
        &mut self,
        tools: &crate::tools::Tools,
        page: binding::Page<'_>,
        draft: &Draft,
        rules: &livepage_rs::Rules,
        transforms: crate::inputs::Transforms,
        manifest: Option<&str>,
    ) -> Option<Site> {
        self.module = None;
        let site = page.site;
        if transforms.scripts && !(transforms.prepared_react && self.prepared_react()) {
            return None;
        }
        if let Some((path, old)) = self.style.take() {
            if transforms.scripts {
                return None;
            }
            return super::rewrite::stylesheet(site, &path, &old, &draft.text(&path)?);
        }
        let name = &self.name;
        let old = &self.old;
        let new = draft.text(name)?;
        if self.added.is_empty() {
            if name.ends_with(".css") {
                let page = super::rewrite::stylesheet(site, name, old, &new)?;
                self.old = draft.shared_text(name)?;
                return Some(page);
            }
            if self.boundary.is_none() && !rules.replaces_source(name) {
                let previous = self.label.as_ref().unwrap_or(old);
                if previous.as_str() == new && !site.contains_key(binding::SCRIPT) {
                    return Some(site.clone());
                }
                if let Some(page) = binding::patch(page, name, previous, &new) {
                    if !name.ends_with(".vue") {
                        self.label = draft.shared_text(name);
                    }
                    return Some(page);
                }
                if !transforms.scripts
                    && self.label.is_none()
                    && let Some(page) = super::literal(tools, site, name, old, &new)
                {
                    return Some(page);
                }
            }
        }
        binding::eligible(site, name, old)?;
        if new.len() > 512 * 1024 {
            return None;
        }
        if name.ends_with(".vue") {
            if self.boundary.is_none()
                && let Some(page) = self.vue(page, draft, &new, rules)
            {
                return Some(page);
            }
            return self.vue_component(tools, site, &new, rules);
        }
        let before = Boundary::get(&mut self.boundary, site, name, old, |entry| {
            if entry {
                return rules.compile(name, old).ok();
            }
            rules
                .compile(name, &super::factories::bind(site, name, old)?)
                .ok()
        })?;
        if let Some(entry) = &before.entry {
            if rules.replaces_source(name)
                || site.contains_key(binding::SCRIPT)
                || new
                    .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
                    .any(|id| matches!(id, "require" | "__env"))
                || new.contains("@jsx")
            {
                return None;
            }
            let mut after = rules.compile(name, &new).ok()?;
            if super::namespace::narrow(&mut after, &new) != entry.calls
                || after.vite
                || after.code.contains("import(")
                || after.code.contains("import.meta")
                || after.code.contains("exports.")
                || after.code.contains("await ")
                || !entry.retains_order(&before.imports, &after)
            {
                return None;
            }
            return super::rewrite::Replacement {
                name,
                key: &before.key,
                tokens: &before.tokens,
                family: None,
                added: &self.added,
                rules,
                before: &before.imports,
                after: &after,
            }
            .apply(site, draft, &mut self.module);
        }
        let key = &before.key;
        let (style, script) = super::rewrite::parts(site)?;
        if site.contains_key(binding::SCRIPT) {
            let owned = !style.is_empty() && script.is_empty()
                || self.label.is_some() && script.starts_with("globalThis.__lpValues=")
                || script.starts_with(&format!("globalThis.__lpComponents={{\"{key}\":"))
                || script.starts_with(&format!("globalThis.__lpEdit={{key:\"{key}\""));
            if !binding::active(site) || !owned {
                return None;
            }
        }
        let after = rules
            .compile(name, &super::factories::bind(site, name, &new)?)
            .ok()?;
        if after.vite
            || !after.code.contains("default")
            || after.code.contains("__env")
            || new.contains("require(")
        {
            return None;
        }
        let family = super::refresh::family(old, &new)?;
        if let Some(page) = (super::rewrite::Replacement {
            name,
            key,
            tokens: &before.tokens,
            family: Some(&family),
            added: &self.added,
            rules,
            before: &before.imports,
            after: &after,
        })
        .apply(site, draft, &mut self.module)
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
            let code = self.helper(id, names, draft, rules)?;
            let id = serde_json::json!(id);
            deps.push_str(&format!("if(id==={id})return {code};"));
            loaded += 1;
        }
        if !self.added.is_empty() && loaded != self.added.len() {
            return None;
        }
        let code = after.code;
        let factory = format!(
            r#"lookup=>{{const require=id=>{{{deps}return lookup(id)}};const exports={{}};{code}
return exports.default}}"#
        );
        // CSS updates replay this script for browsers that skipped a revision.
        // Keep the same factory on a live page so React retains local state.
        let version = sha256(&factory);
        let component = format!(
            r#"globalThis.__lpComponents={{"{key}":globalThis.__lpComponents?.version==="{version}"?globalThis.__lpComponents["{key}"]:{factory},family:{family},version:"{version}"}};"#
        );
        super::rewrite::combined(site, style, component)
    }

    fn helper(
        &self,
        id: &str,
        names: &BTreeSet<String>,
        draft: &Draft,
        rules: &livepage_rs::Rules,
    ) -> Option<String> {
        let file = id.strip_prefix("./")?;
        if file.contains('/') || !file.ends_with(".js") && !file.ends_with(".ts") {
            return None;
        }
        let path = self
            .name
            .rsplit_once('/')
            .map_or_else(|| file.to_owned(), |(dir, _)| format!("{dir}/{file}"));
        if !unmodified(&path)
            || rules.replaces_source(&path)
            || !self.added.is_empty() && !self.added.contains(&path)
        {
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
        let helper = rules.compile(&path, &source).ok()?;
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
        &mut self,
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
        let before = Boundary::get(&mut self.boundary, site, name, &self.old, |_| build(old))?;
        let prefix = format!(r#"globalThis.__lpVue={{"{}":"#, before.key);
        if site
            .get(binding::SCRIPT)
            .is_some_and(|previous| !previous.starts_with(&prefix))
        {
            return None;
        }
        let after = build(new)?;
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
    fn vue(
        &self,
        page: binding::Page<'_>,
        draft: &Draft,
        new: &str,
        rules: &livepage_rs::Rules,
    ) -> Option<Site> {
        let site = page.site;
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
        let (key, expr) = binding::leaf(page, &self.name, old, &rest)?;
        if !parse(added)?.body.iter().all(|item| {
            matches!(item,
                ModuleItem::ModuleDecl(ModuleDecl::Import(import)) if !import.specifiers.is_empty()
            )
        }) {
            return None;
        }
        let module = rules
            .compile(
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
            let code = self.helper(id, names, draft, rules)?;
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
    fn entry_keeps_existing_side_effects_in_order() {
        let compile = |code| livepage_rs::compile("start.tsx", code).unwrap();
        let before = compile("import './a.css';import './b.css'");
        let entry = super::Entry {
            calls: Default::default(),
            order: before.static_imports().to_vec(),
        };
        assert!(entry.retains_order(
            &before.imports,
            &compile("import './a.css';import './b.css';import './new'")
        ));
        assert!(!entry.retains_order(
            &before.imports,
            &compile("import './b.css';import './a.css'")
        ));
        assert!(!entry.retains_order(&before.imports, &compile("import './a.css'")));
    }

    #[test]
    fn repeated_logic_edits_reuse_only_the_original_component_imports() {
        check_edits(
            "src/App.tsx",
            "module",
            "import {value} from './price';export default function App(){return <p>{value+1}</p>}",
        );
        if crate::vue::available() {
            check_edits(
                "src/App.vue",
                "vue",
                "<script setup>import {value} from './price';const cost=value+1</script><template><p>{{cost}}</p></template>",
            );
        }
    }

    fn check_edits(name: &str, kind: &str, original: &str) {
        use super::{Pending, sha256};
        use livepage_rs::{Change, Edit, Graph};
        use std::{collections::BTreeMap, sync::Arc};

        let key = sha256(&format!("{name}\0{original}"));
        let mut site = Site::from([
            ("index.html".into(), Arc::new("<head></head>".into())),
            (
                "app.js".into(),
                Arc::new(format!("lp-{kind}-{}", &key[..32])),
            ),
        ]);
        let mut graph = Graph::new(name.into());
        let other = "src/Other.jsx";
        let sibling = "export default function Other(){return <p>Before</p>}";
        graph.draft = Draft::from_sources(Site::from([
            (name.into(), Arc::new(original.into())),
            (other.into(), Arc::new(sibling.into())),
        ]))
        .unwrap();
        graph.freeze().unwrap();
        let tools = crate::tools::Tools::new(std::path::Path::new("."));
        let mut prior = None;
        for step in [2, 3, 4] {
            let source = original.replace("+1", &format!("+{step}"));
            let edit = Edit {
                base: graph.draft.revision,
                changes: BTreeMap::from([(name.to_owned(), Some(Change::Set(source)))]),
            };
            let mut pending = Pending::new(&graph.draft, &edit, prior.as_ref()).unwrap();
            graph.apply(&edit).unwrap();
            let next = pending
                .patch(
                    &tools,
                    super::binding::Page {
                        site: &site,
                        hits: None,
                    },
                    &graph.draft,
                    &graph.rules,
                    Default::default(),
                    None,
                )
                .unwrap();
            let current = pending.boundary.as_ref().unwrap();
            if let Some(previous) = &prior {
                assert!(Arc::ptr_eq(current, previous.boundary.as_ref().unwrap()));
                assert_ne!(site[super::binding::SCRIPT], next[super::binding::SCRIPT]);
            }
            assert!(current.imports["./price"].contains("value"));
            site = next;
            prior = Some(pending);
        }
        // A literal change in another root cannot replace the first root's script.
        let switch = Edit {
            base: graph.draft.revision,
            changes: BTreeMap::from([(
                other.to_owned(),
                Some(Change::Set(sibling.replace("Before", "After"))),
            )]),
        };
        assert!(Pending::new(&graph.draft, &switch, prior.as_ref()).is_none());
        site.insert("app.js".into(), Arc::new("unrelated".into()));
        assert!(
            prior
                .unwrap()
                .patch(
                    &tools,
                    super::binding::Page {
                        site: &site,
                        hits: None
                    },
                    &graph.draft,
                    &graph.rules,
                    Default::default(),
                    None
                )
                .is_none()
        );
    }

    #[test]
    fn explicit_helpers_obey_the_project_rules_and_transform_exclusions() {
        let source = "export const price=()=>TOTAL";
        let draft = Draft::from_sources(Site::from([
            ("src/db/price.ts".into(), source.to_owned().into()),
            ("src/db/supabase.ts".into(), source.to_owned().into()),
        ]))
        .unwrap();
        let pending = super::Pending {
            base: 0,
            name: "src/db/App.tsx".into(),
            old: String::new().into(),
            label: None,
            boundary: None,
            module: None,
            style: None,
            added: Default::default(),
        };
        let rules = livepage_rs::Rules::parse("export default {define:{TOTAL:42}}").unwrap();
        let names = ["price".to_owned()].into();
        let js = pending
            .helper("./price.ts", &names, &draft, &rules)
            .unwrap();
        assert!(js.contains("42") && !js.contains("TOTAL"));
        assert!(
            pending
                .helper("./supabase.ts", &names, &draft, &rules)
                .is_none()
        );
    }

    #[test]
    fn child_imports_need_runtime_exports() {
        let names = ["Title", "count"].map(String::from).into();
        let accepts = |source| super::provides("src/Title.tsx", source, &names);
        assert!(accepts(
            "export function Title(){return <h1/>} export const count=2"
        ));
        assert!(!accepts(
            "export default function Title(){return <h1/>} export const count=2"
        ));
        assert!(!accepts("export type Title=string;export const count=2"));
        assert!(!accepts(
            "export declare function Title():string;export const count=2"
        ));
    }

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
