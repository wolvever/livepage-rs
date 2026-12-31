// Preserve the two independently transformed HTML shells. A standalone page
// can add a small ESM graph without starting the development server.
use super::component;
use crate::project::{Site, sha256};
use livepage_rs::Draft;
use std::sync::Arc;
use swc_core::{
    common::{FileName, GLOBALS, Globals, Mark, SourceMap},
    ecma::{
        ast::{ImportSpecifier, Module, ModuleDecl, ModuleItem, Program},
        codegen::to_code,
        parser::{Syntax, parse_file_as_module},
        transforms::{
            base::{fixer::fixer, hygiene::hygiene, resolver},
            typescript::strip,
        },
    },
};

pub(crate) struct Patch {
    pub original: Arc<Site>,
    pub revision: u64,
    modules: Site,
    entry: Option<String>,
}

fn script(source: &str) -> Option<&str> {
    let code = source
        .strip_prefix(r#"<script type="module">"#)
        .or_else(|| source.strip_prefix("<script type='module'>"))?
        .strip_suffix("</script>")?;
    (!code.to_ascii_lowercase().contains("</script") && !code.contains('%')).then_some(code)
}

fn standalone(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    ![
        "<base",
        "<link",
        "content-security-policy",
        "document.write(",
    ]
    .iter()
    .any(|s| lower.contains(s))
        && lower
            .split("<script")
            .skip(1)
            .all(|s| s.trim_start().starts_with('>'))
        && lower.matches("</body>").count() == 1
}

fn helper(draft: &Draft, id: &str) -> Option<String> {
    let name = id.strip_prefix("./")?;
    let path = if name.ends_with(".ts") || name.ends_with(".js") {
        name.to_owned()
    } else {
        let mut choices = ["mjs", "js", "mts", "ts", "jsx", "tsx", "json"]
            .map(|ext| format!("{name}.{ext}"))
            .into_iter()
            .filter(|s| draft.contains(s));
        let only = choices.next()?;
        if choices.next().is_some() || draft.contains(name) {
            return None;
        }
        only
    };
    (livepage_rs::valid_name(&path)
        && !path.ends_with(".d.ts")
        && component::unmodified(&path)
        && draft.template_text(&path).is_none()
        && draft.contains(&path))
    .then_some(path)
}

fn emit(files: &mut Site, name: &str, code: String) -> Option<String> {
    if [
        "import.meta",
        "import(",
        "require(",
        "process.env",
        "new Worker(",
        "new URL(",
    ]
    .iter()
    .any(|term| code.contains(term))
    {
        return None;
    }
    let file = format!("{}.js", sha256(&format!("{name}\0{code}")));
    files.insert(format!("assets/{file}"), Arc::new(code));
    Some(file)
}

fn javascript(source: &str) -> Option<Module> {
    let file = SourceMap::default().new_source_file(FileName::Anon.into(), source.to_owned());
    let mut errors = Vec::new();
    let entry = parse_file_as_module(
        &file,
        Syntax::default(),
        Default::default(),
        None,
        &mut errors,
    )
    .ok()?;
    errors.is_empty().then_some(entry)
}

fn module(draft: &Draft, source: &str, files: &mut Site) -> Option<String> {
    let mut entry = javascript(source)?;
    for item in &mut entry.body {
        let ModuleItem::ModuleDecl(decl) = item else {
            continue;
        };
        let ModuleDecl::Import(import) = decl else {
            return None;
        };
        if import.with.is_some() || import.specifiers.is_empty() {
            return None;
        }
        let path = helper(draft, import.src.value.as_str()?)?;
        let source = draft.text(&path)?;
        let helper = if path.ends_with(".js") {
            javascript(&source)?
        } else {
            component::parse_module(&source, Default::default())?
        };
        let names = component::functions(&source)?;
        for spec in &import.specifiers {
            let ImportSpecifier::Named(spec) = spec else {
                return None;
            };
            let name = spec
                .imported
                .as_ref()
                .map_or_else(|| spec.local.sym.to_string(), |s| s.atom().to_string());
            if !names.contains(&name) {
                return None;
            }
        }
        let mut program = Program::Module(helper);
        GLOBALS.set(&Globals::new(), || {
            let global = Mark::new();
            let local = Mark::new();
            program.mutate(resolver(global, local, true));
            program.mutate(strip(global, local));
            program.mutate(hygiene());
            program.mutate(fixer(None));
        });
        let output = emit(files, &path, to_code(&program))?;
        import.src.value = format!("./{output}").into();
        import.src.raw = None;
    }
    if files.is_empty() {
        return None;
    }
    emit(files, "index.html", to_code(&entry))
}

impl Patch {
    pub fn new(original: Arc<Site>, draft: &Draft) -> Option<Self> {
        if draft.local_names().any(|p| {
            p != "index.html"
                && (!p.starts_with("src/")
                    || !(p.ends_with(".ts") || p.ends_with(".js"))
                    || draft.template_text(p).is_some())
        }) {
            return None;
        }
        let old = draft.template_text("index.html")?;
        let html = draft.text("index.html")?;
        let (before, after) = old.split_at(old.find("</body>")?);
        let added = html.strip_prefix(before)?.strip_suffix(after)?.trim();
        if !standalone(old) {
            return None;
        }
        let mut modules = Site::new();
        let entry = if added.is_empty() {
            None
        } else {
            Some(module(draft, script(added)?, &mut modules)?)
        };
        Some(Self {
            original,
            revision: draft.revision,
            modules,
            entry,
        })
    }

    pub fn apply(&self, mut site: Site, base: &str) -> Option<Site> {
        if let Some(entry) = &self.entry {
            let html = site.get_mut("index.html")?;
            let offset = html.find("</body>")?;
            let script = format!(r#"<script type="module" src="{base}assets/{entry}"></script>"#);
            Arc::make_mut(html).insert_str(offset, &script);
            for (path, js) in &self.modules {
                if site.insert(path.clone(), Arc::clone(js)).is_some() {
                    return None;
                }
            }
        }
        Some(site)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_an_isolated_document_and_a_closed_graph() {
        for html in [
            "<body><base href='/foo/'></body>",
            "<body><script type='module' src='/app.js'></script></body>",
            "<body><script type='importmap'>{}</script></body>",
            "<meta http-equiv='Content-Security-Policy'><body></body>",
        ] {
            assert!(!standalone(html));
        }
        let draft = Draft::from_sources(Site::from([
            (
                "src/cost.ts".into(),
                Arc::new("export function cost(n:number){return n*2}".into()),
            ),
            (
                "src/cost.js".into(),
                Arc::new("export function cost(n){return n}".into()),
            ),
            (
                "src/active.ts".into(),
                Arc::new("export function active(){return import.meta.env.DEV}".into()),
            ),
        ]))
        .unwrap();
        for source in [
            "import {cost} from './src/cost'",
            "import {cost} from 'shop'",
            "import {cost} from './src/cost.ts'; import('./hidden')",
            "import {active} from './src/active.ts'",
            "import {price} from './src/cost.ts'",
            "import {cost} from './src/cost.js'; export * from './extra'",
        ] {
            assert!(
                module(&draft, source, &mut Site::new()).is_none(),
                "{source}"
            );
        }
        let mut output = Site::new();
        module(
            &draft,
            "import {cost as net} from './src/cost.ts'; document.title=net(5)",
            &mut output,
        )
        .unwrap();
        assert_eq!(output.len(), 2);
        assert!(
            !output
                .values()
                .any(|s| s.contains(":number") || s.contains(".ts"))
        );
    }
}
