use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};
use swc_core::{
    common::{
        FileName, GLOBALS, Globals, Mark, SourceMap, Spanned,
        comments::SingleThreadedComments,
        errors::{HANDLER, Handler},
        sync::Lrc,
    },
    ecma::{
        ast::{
            Expr, Ident, ImportDecl, ImportSpecifier, JSXText, MemberProp, MetaPropKind,
            ModuleDecl, ModuleItem, Program, Str, TplElement,
        },
        codegen::{Config, Emitter, Node, text_writer::JsWriter},
        parser::{Syntax, TsSyntax, parse_file_as_module},
        transforms::{
            base::{
                fixer::fixer,
                helpers::{HELPERS, Helpers, inject_helpers},
                hygiene::hygiene,
                resolver,
            },
            module::common_js::common_js,
            react::{Options, Runtime, react},
            typescript::strip,
        },
        visit::{Visit, VisitMut, VisitMutWith, VisitWith},
    },
};

pub type Imports = BTreeMap<String, BTreeSet<String>>;

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Unit {
    pub code: String,
    pub imports: Imports,
    pub css: String,
    pub candidates: u64,
    pub tokens: std::sync::Arc<String>,
    pub shape: String,
}

#[derive(Default)]
struct Tokens {
    candidates: BTreeSet<String>,
    text: Vec<(usize, usize)>,
}

// Track quoted and template tokens separately from JSX text. Heading edits need no CSS pass.
impl Visit for Tokens {
    // Import paths do not add CSS classes. Scan the imported module itself.
    fn visit_import_decl(&mut self, _node: &ImportDecl) {}

    fn visit_jsx_text(&mut self, node: &JSXText) {
        self.text
            .push((node.span.lo.0 as usize - 1, node.span.hi.0 as usize - 1));
    }
    fn visit_str(&mut self, node: &Str) {
        self.candidates.extend(
            node.value
                .to_string_lossy()
                .split_whitespace()
                .map(str::to_owned),
        );
    }
    fn visit_tpl_element(&mut self, node: &TplElement) {
        self.candidates
            .extend(node.raw.split_whitespace().map(str::to_owned));
    }
}

pub fn compile(name: &str, source: &str) -> Result<Unit> {
    ensure!(!source.trim().is_empty(), "{name}: empty source");
    let cm: Lrc<SourceMap> = Default::default();
    let file = cm.new_source_file(FileName::Custom(name.into()).into(), source.to_owned());
    let jsx = name.ends_with('x');
    let syntax = Syntax::Typescript(TsSyntax {
        tsx: jsx,
        ..Default::default()
    });
    let mut errors = Vec::new();
    let diagnostic = |e: swc_core::ecma::parser::error::Error| {
        let loc = cm.lookup_char_pos(e.span().lo);
        anyhow!(
            "{name}:{}:{}: {}",
            loc.line,
            loc.col_display + 1,
            e.kind().msg()
        )
    };
    let mut module = parse_file_as_module(&file, syntax, Default::default(), None, &mut errors)
        .map_err(diagnostic)?;
    if let Some(error) = errors.into_iter().next() {
        return Err(diagnostic(error));
    }
    let mut unit = Unit::default();
    let mut tokens = Tokens::default();
    module.visit_with(&mut tokens);
    let mut hash = DefaultHasher::new();
    tokens.candidates.hash(&mut hash);
    unit.candidates = hash.finish();
    #[cfg(not(target_arch = "wasm32"))]
    {
        unit.tokens =
            std::sync::Arc::new(tokens.candidates.into_iter().collect::<Vec<_>>().join(" "));
    }
    // Hash every byte except literal JSX text. A changed hook or expression forces a remount.
    if jsx && !tokens.text.is_empty() {
        let mut shape = DefaultHasher::new();
        let mut start = 0;
        for (lo, hi) in tokens.text {
            source
                .get(start..lo)
                .ok_or_else(|| anyhow!("invalid text span"))?
                .hash(&mut shape);
            start = hi;
        }
        source.get(start..).hash(&mut shape);
        unit.shape = format!("{:x}", shape.finish());
    }
    module.visit_mut_with(&mut Environment);
    let mut program = Program::Module(module);
    let handler = Handler::with_emitter_writer(Box::new(std::io::sink()), Some(cm.clone()));
    GLOBALS.set(&Globals::new(), || {
        HANDLER.set(&handler, || {
            HELPERS.set(&Helpers::new(false), || {
                let global = Mark::new();
                let local = Mark::new();
                program.mutate(resolver(global, local, true));
                program.mutate(strip(global, local));
                if jsx {
                    let options = Options {
                        runtime: Some(Runtime::Automatic),
                        ..Default::default()
                    };
                    program.mutate(react(
                        cm.clone(),
                        None::<SingleThreadedComments>,
                        options,
                        None,
                        local,
                        global,
                    ));
                }
                if let Program::Module(module) = &program {
                    for item in &module.body {
                        let ModuleItem::ModuleDecl(decl) = item else {
                            continue;
                        };
                        match decl {
                            ModuleDecl::Import(import) => {
                                let names = unit
                                    .imports
                                    .entry(import.src.value.to_string_lossy().into_owned())
                                    .or_default();
                                for spec in &import.specifiers {
                                    let symbol = match spec {
                                        ImportSpecifier::Named(n) => {
                                            n.imported.as_ref().map_or_else(
                                                || n.local.sym.to_string(),
                                                |v| v.atom().to_string(),
                                            )
                                        }
                                        ImportSpecifier::Default(_) => "default".into(),
                                        ImportSpecifier::Namespace(_) => "*".into(),
                                    };
                                    names.insert(symbol);
                                }
                            }
                            ModuleDecl::ExportAll(n) => {
                                unit.imports
                                    .entry(n.src.value.to_string_lossy().into_owned())
                                    .or_default()
                                    .insert("*".into());
                            }
                            ModuleDecl::ExportNamed(n) => {
                                if let Some(src) = &n.src {
                                    unit.imports
                                        .entry(src.value.to_string_lossy().into_owned())
                                        .or_default()
                                        .insert("*".into());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                program.mutate(common_js(
                    Default::default(),
                    global,
                    Default::default(),
                    Default::default(),
                ));
                program.mutate(inject_helpers(global));
                program.mutate(hygiene());
                program.mutate(fixer(None));
            })
        })
    });
    ensure!(!handler.has_errors(), "{name}: invalid JSX or module");
    // Emit compact JS once. Both the patch stream and static builds reuse it.
    let mut bytes = Vec::with_capacity(source.len());
    program.emit_with(&mut Emitter {
        cfg: Config::default().with_minify(true),
        cm: cm.clone(),
        comments: None,
        wr: JsWriter::new(cm, "\n", &mut bytes, None),
    })?;
    unit.code = String::from_utf8(bytes)?;
    Ok(unit)
}

struct Environment;
impl VisitMut for Environment {
    fn visit_mut_expr(&mut self, expr: &mut Expr) {
        if let Expr::Member(member) = expr
            && matches!(&*member.obj, Expr::MetaProp(m) if m.kind == MetaPropKind::ImportMeta)
            && matches!(&member.prop, MemberProp::Ident(id) if id.sym == "env")
        {
            *expr = Expr::Ident(Ident::new_no_ctxt("__env".into(), member.span));
            return;
        }
        expr.visit_mut_children_with(self);
    }
}
