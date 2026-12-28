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
            Expr, Ident, ImportDecl, ImportSpecifier, JSXText, KeyValueProp, MemberProp,
            MetaPropKind, ModuleDecl, ModuleItem, Program, Prop, PropName, Str, TplElement,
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
    #[serde(default)]
    pub vite: bool,
    pub code: String,
    pub imports: Imports,
    pub css: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_source: Option<String>,
    #[serde(default)]
    pub(crate) styles: Vec<String>,
    #[serde(default)]
    pub(crate) contextual: bool,
    pub candidates: u64,
    pub tokens: std::sync::Arc<String>,
    pub shape: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) text: Vec<(usize, usize, usize)>,
}

#[derive(Default)]
struct Tokens {
    vite: bool,
    lazy: Imports,
    candidates: BTreeSet<String>,
    text: Vec<(usize, usize)>,
}

// Track quoted and template tokens separately from JSX text. Heading edits need no CSS pass.
impl Visit for Tokens {
    // Import paths do not add CSS classes. Scan the imported module itself.
    fn visit_import_decl(&mut self, _node: &ImportDecl) {}

    fn visit_call_expr(&mut self, node: &swc_core::ecma::ast::CallExpr) {
        use swc_core::ecma::ast::Callee;
        if matches!(node.callee, Callee::Import(_)) {
            if let [arg] = node.args.as_slice()
                && arg.spread.is_none()
                && let Expr::Lit(swc_core::ecma::ast::Lit::Str(s)) = &*arg.expr
            {
                self.lazy
                    .entry(s.value.to_string_lossy().into_owned())
                    .or_default()
                    .insert("*".into());
            } else {
                self.vite = true;
            }
        }
        node.visit_children_with(self);
    }
    fn visit_member_expr(&mut self, node: &swc_core::ecma::ast::MemberExpr) {
        self.vite |= matches!(&*node.obj, Expr::MetaProp(meta) if meta.kind==MetaPropKind::ImportMeta)
            && !matches!(&node.prop,MemberProp::Ident(id) if id.sym=="env");
        node.visit_children_with(self);
    }
    fn visit_jsx_element(&mut self, node: &swc_core::ecma::ast::JSXElement) {
        use swc_core::ecma::ast::{JSXElementChild, JSXElementName, JSXExpr, Lit};
        // A quoted child on a DOM element is user-visible text. A custom
        // component can interpret its children as class names, so scan those.
        let intrinsic = matches!(&node.opening.name,JSXElementName::Ident(id) if id.sym.starts_with(|c:char|c.is_ascii_lowercase()) && !id.sym.contains('-') && !matches!(id.sym.as_ref(),"style"|"script"));
        node.opening.visit_with(self);
        for child in &node.children {
            if intrinsic
                && let JSXElementChild::JSXExprContainer(container) = child
                && let JSXExpr::Expr(expr) = &container.expr
                && matches!(&**expr, Expr::Lit(Lit::Str(_)))
            {
                continue;
            }
            child.visit_with(self);
        }
    }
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
    compile_for(name, source, None, &crate::Rules::default())
}

impl crate::Rules {
    pub fn compile(&self, name: &str, source: &str) -> Result<Unit> {
        compile_for(name, source, None, self)
    }
}

pub(crate) fn compile_for(
    name: &str,
    source: &str,
    draft: Option<&crate::Draft>,
    rules: &crate::Rules,
) -> Result<Unit> {
    let rewritten = rules.rewrite(name, source);
    let source = rewritten.as_ref();
    compile_source(name, source, draft, rules)
}

fn compile_source(
    name: &str,
    source: &str,
    draft: Option<&crate::Draft>,
    rules: &crate::Rules,
) -> Result<Unit> {
    ensure!(!source.trim().is_empty(), "{name}: empty source");
    let cm: Lrc<SourceMap> = Default::default();
    let file = cm.new_source_file(FileName::Custom(name.into()).into(), source.to_owned());
    let jsx = name.ends_with('x') || name.ends_with(".js");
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
    let module = parse_file_as_module(&file, syntax, Default::default(), None, &mut errors)
        .map_err(diagnostic)?;
    if let Some(error) = errors.into_iter().next() {
        return Err(diagnostic(error));
    }
    if let Some(draft) = draft
        && source.contains("import")
        && let Some(expanded) = crate::meta::expand(&module, name, source, draft)
    {
        let mut unit = compile_source(name, &expanded, None, rules)?;
        // A new file can change glob membership without editing the importer.
        unit.contextual = true;
        unit.text.clear();
        return Ok(unit);
    }
    let mut unit = Unit::default();
    let mut tokens = Tokens::default();
    module.visit_with(&mut tokens);
    let mut hash = DefaultHasher::new();
    tokens.candidates.hash(&mut hash);
    unit.vite = tokens.vite;
    unit.imports = tokens.lazy;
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
        for &(lo, hi) in &tokens.text {
            source
                .get(start..lo)
                .ok_or_else(|| anyhow!("invalid text span"))?
                .hash(&mut shape);
            start = hi;
        }
        source.get(start..).hash(&mut shape);
        unit.shape = format!("{:x}", shape.finish());
    }
    let mut program = Program::Module(module);
    let handler = Handler::with_emitter_writer(Box::new(std::io::sink()), Some(cm.clone()));
    GLOBALS.set(&Globals::new(), || {
        HANDLER.set(&handler, || {
            HELPERS.set(&Helpers::new(false), || {
                let global = Mark::new();
                let local = Mark::new();
                program.mutate(resolver(global, local, true));
                program.visit_mut_with(&mut Environment(global, rules));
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
    let mut map = Vec::new();
    let capture = jsx && !tokens.text.is_empty() && !cfg!(target_arch = "wasm32");
    program.emit_with(&mut Emitter {
        cfg: Config::default().with_minify(true),
        cm: cm.clone(),
        comments: None,
        wr: JsWriter::new(cm, "\n", &mut bytes, capture.then_some(&mut map)),
    })?;
    unit.code = String::from_utf8(bytes)?;
    if capture {
        unit.record_text(source, &tokens.text, &map);
    }
    Ok(unit)
}

// Only reuse a literal if SWC mapped this exact JSX node to an unescaped JS string.
// The template is immutable. Each workspace compares against those same source bytes.
impl Unit {
    fn record_text(
        &mut self,
        source: &str,
        spans: &[(usize, usize)],
        map: &[(swc_core::common::BytePos, swc_core::common::LineCol)],
    ) {
        // Minified code is usually one line. Skip other layouts and ambiguous mappings.
        if self.code.contains(['\r', '\n']) {
            return;
        }
        let mut chars = self.code.char_indices();
        let (mut column, mut offset) = (0, 0);
        for (pos, loc) in map {
            let Some(start) = (pos.0 as usize).checked_sub(1) else {
                continue;
            };
            let Ok(index) = spans.binary_search_by_key(&start, |&(lo, _)| lo) else {
                continue;
            };
            let raw = &source[start..spans[index].1];
            let label = raw.trim();
            if label.is_empty() || loc.line != 0 || loc.col < column {
                continue;
            }
            while column < loc.col {
                let Some((i, c)) = chars.next() else { return };
                offset = i + c.len_utf8();
                column += if c.len_utf16() == 1 { 1 } else { 2 };
            }
            let Some(literal) = self.code.get(offset..).and_then(|s| s.strip_prefix('"')) else {
                continue;
            };
            if column == loc.col
                && literal
                    .strip_prefix(label)
                    .is_some_and(|s| s.starts_with('"'))
            {
                let at = start + raw.len() - raw.trim_start().len();
                self.text.push((at, at + label.len(), offset + 1));
            }
        }
    }

    pub(crate) fn relabel(&self, original: &str, edited: &str) -> Option<Self> {
        if self.text.is_empty() {
            return None;
        }
        let change = original
            .bytes()
            .zip(edited.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let &(lo, hi, out) = self
            .text
            .iter()
            .find(|&&(lo, hi, _)| lo <= change && change <= hi)?;
        let new = edited.get(lo..)?.strip_suffix(original.get(hi..)?)?;
        // Entities, JSX, whitespace normalization and escapes require a full transform.
        if new.is_empty()
            || new.trim() != new
            || new.chars().any(|c| {
                c.is_control()
                    || matches!(
                        c,
                        '<' | '>'
                            | '{'
                            | '}'
                            | '&'
                            | '"'
                            | '\''
                            | '\\'
                            | '\u{2028}'
                            | '\u{2029}'
                            | '\u{feff}'
                    )
            })
        {
            return None;
        }
        let mut code = String::with_capacity(self.code.len() + new.len());
        code.push_str(self.code.get(..out)?);
        code.push_str(new);
        code.push_str(self.code.get(out + hi - lo..)?);
        Some(Self {
            code,
            vite: self.vite,
            shape: self.shape.clone(),
            imports: self.imports.clone(),
            tokens: self.tokens.clone(),
            candidates: self.candidates,
            ..Self::default()
        })
    }
}

struct Environment<'a>(Mark, &'a crate::Rules);
impl VisitMut for Environment<'_> {
    fn visit_mut_prop(&mut self, prop: &mut Prop) {
        if let Prop::Shorthand(id) = prop
            && id.ctxt.has_mark(self.0)
            && let Some(value) = self.1.constants.get(id.sym.as_ref())
        {
            *prop = Prop::KeyValue(KeyValueProp {
                key: PropName::Ident(id.clone().into()),
                value: Box::new(Expr::Lit(value.clone())),
            });
        } else {
            prop.visit_mut_children_with(self);
        }
    }

    fn visit_mut_expr(&mut self, expr: &mut Expr) {
        if let Expr::Ident(id) = expr
            && id.ctxt.has_mark(self.0)
            && let Some(value) = self.1.constants.get(id.sym.as_ref())
        {
            *expr = Expr::Lit(value.clone());
            return;
        }
        if let Expr::Member(member) = expr
            && matches!(&*member.obj, Expr::MetaProp(m) if m.kind == MetaPropKind::ImportMeta)
            && matches!(&member.prop, MemberProp::Ident(id) if id.sym == "env")
        {
            *expr = Expr::Ident(Ident::new_no_ctxt("__env".into(), member.span));
            return;
        }
        // Conventional browser aliases used by older Webpack applications.
        // Only rewrite unresolved globals. Project variables keep their scope.
        if let Expr::Member(member) = expr {
            if let Expr::Ident(id) = &mut *member.obj
                && id.sym == "global"
                && id.ctxt.has_mark(self.0)
            {
                id.sym = "globalThis".into();
            }
            if matches!(&member.prop, MemberProp::Ident(id) if id.sym == "NODE_ENV")
                && let Expr::Member(env) = &*member.obj
                && matches!(&env.prop, MemberProp::Ident(id) if id.sym == "env")
                && matches!(&*env.obj, Expr::Ident(id) if id.sym == "process" && id.ctxt.has_mark(self.0))
            {
                *expr = Expr::Lit(swc_core::ecma::ast::Lit::Str(Str {
                    span: member.span,
                    value: "production".into(),
                    raw: None,
                }));
                return;
            }
        }
        expr.visit_mut_children_with(self);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn browser_globals_respect_local_bindings() -> anyhow::Result<()> {
        let source = "export const a=global.Promise, b=process.env.NODE_ENV; export function read(global,process){return [global.Promise,process.env.NODE_ENV]}";
        let js = super::compile("globals.js", source)?.code;
        assert!(
            js.contains("globalThis.Promise") && js.contains("production"),
            "{js}"
        );
        assert_eq!(js.matches("global.Promise").count(), 1);
        assert_eq!(js.matches("process.env.NODE_ENV").count(), 1);
        Ok(())
    }

    #[test]
    fn reuses_only_the_mapped_text_node() -> anyhow::Result<()> {
        let src = "export default ()=> <p>🌍<b>Text</b><i>\n  Text\n</i></p>";
        let old = super::compile("App.tsx", src)?;
        let edit = |label: &str| src.replace("  Text", &format!("  {label}"));
        let fast = old
            .relabel(src, &edit("New"))
            .ok_or_else(|| anyhow::anyhow!("no mapped text"))?;
        assert_eq!(fast.code, super::compile("App.tsx", &edit("New"))?.code);
        for label in ["", "&amp;", "{value}", "<i/>", " padded", "multi\nline"] {
            assert!(old.relabel(src, &edit(label)).is_none());
        }
        Ok(())
    }
}
