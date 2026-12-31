// Extract only rules whose effects are independent of the current checkout.
// No configuration code runs here. Unknown hooks stay with the project compiler.
use std::collections::BTreeMap;
use swc_core::{
    common::{FileName, SourceMap},
    ecma::{
        ast::*,
        parser::{Syntax, TsSyntax, parse_file_as_module},
    },
};

#[derive(Default, Debug)]
pub struct Rules {
    pub aliases: BTreeMap<String, String>,
    pub tsconfig_paths: bool,
    pub(crate) constants: BTreeMap<String, Lit>,
    pub(crate) modules: BTreeMap<String, String>,
    replacements: Vec<(String, String, String)>,
}

fn string(expr: &Expr) -> Option<&str> {
    if let Expr::Lit(Lit::Str(s)) = expr {
        s.value.as_str()
    } else {
        None
    }
}

fn ident(expr: &Expr) -> Option<&str> {
    if let Expr::Ident(i) = expr {
        Some(i.sym.as_ref())
    } else {
        None
    }
}

fn key(name: &PropName) -> Option<&str> {
    match name {
        PropName::Ident(i) => Some(i.sym.as_ref()),
        PropName::Str(s) => s.value.as_str(),
        _ => None,
    }
}

fn object(expr: &Expr) -> Option<BTreeMap<&str, &Expr>> {
    let Expr::Object(o) = expr else { return None };
    let mut props = BTreeMap::new();
    for item in &o.props {
        let PropOrSpread::Prop(p) = item else {
            return None;
        };
        let Prop::KeyValue(kv) = &**p else {
            return None;
        };
        if props.insert(key(&kv.key)?, kv.value.as_ref()).is_some() {
            return None;
        }
    }
    Some(props)
}

fn args(args: &[ExprOrSpread]) -> Option<Vec<&Expr>> {
    args.iter()
        .map(|a| a.spread.is_none().then_some(a.expr.as_ref()))
        .collect()
}

fn method<'a>(expr: &'a Expr, receiver: &str, name: &str) -> Option<Vec<&'a Expr>> {
    let Expr::Call(c) = expr else { return None };
    let Callee::Expr(target) = &c.callee else {
        return None;
    };
    let Expr::Member(m) = &**target else {
        return None;
    };
    if ident(&m.obj)? != receiver || !matches!(&m.prop,MemberProp::Ident(i) if i.sym==name) {
        return None;
    }
    args(&c.args)
}

#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    Compile,
    PreparedReact,
    LinkedReact,
}

#[derive(PartialEq)]
enum Binding {
    Framework,
    Svg,
    Tagger,
    DefineConfig,
    Path,
    Resolve,
    FileUrlToPath,
    Url,
}

// Trust only bindings imported from the expected modules, including renamed imports.
fn imports<'a>(
    decl: &'a ImportDecl,
    names: &mut BTreeMap<&'a str, Binding>,
    purpose: Purpose,
) -> Option<()> {
    if decl.type_only
        || decl.specifiers.is_empty()
        || decl.with.is_some()
        || decl.phase != ImportPhase::Evaluation
    {
        return None;
    }
    for spec in &decl.specifiers {
        let local = spec.local().sym.as_ref();
        let imported = match spec {
            ImportSpecifier::Named(n) if !n.is_type_only => match &n.imported {
                Some(ModuleExportName::Ident(id)) => id.sym.as_ref(),
                None => local,
                _ => return None,
            },
            ImportSpecifier::Default(_) => "default",
            ImportSpecifier::Namespace(_) => "*",
            _ => return None,
        };
        let binding = match (decl.src.value.as_str()?, imported) {
            ("@vitejs/plugin-react", "default") => Binding::Framework,
            ("@vitejs/plugin-vue", "default") if purpose == Purpose::Compile => Binding::Framework,
            ("vite-plugin-svgr", "default") if purpose != Purpose::Compile => Binding::Svg,
            ("miaoda-sc-plugin", "makeTagger" | "miaodaDevPlugin")
                if purpose != Purpose::Compile =>
            {
                Binding::Tagger
            }
            ("vite", "defineConfig") => Binding::DefineConfig,
            ("path" | "node:path", "default" | "*") => Binding::Path,
            ("path" | "node:path", "resolve") => Binding::Resolve,
            ("url" | "node:url", "fileURLToPath") => Binding::FileUrlToPath,
            ("url" | "node:url", "URL") => Binding::Url,
            _ => return None,
        };
        if matches!(local, "__dirname" | "JSON") || names.insert(local, binding).is_some() {
            return None;
        }
    }
    Some(())
}

// Accept only decisions on the module id. The build can observe new keys
// through user hooks, callbacks, stateful closures and module graph queries.
fn chunk_test(expr: &Expr, id: &str) -> bool {
    match expr {
        Expr::Unary(e) if e.op == UnaryOp::Bang => chunk_test(&e.arg, id),
        Expr::Bin(e) if matches!(e.op, BinaryOp::LogicalOr | BinaryOp::LogicalAnd) => {
            chunk_test(&e.left, id) && chunk_test(&e.right, id)
        }
        Expr::Call(call) => {
            let Callee::Expr(callee) = &call.callee else {
                return false;
            };
            let Expr::Member(m) = &**callee else {
                return false;
            };
            let MemberProp::Ident(name) = &m.prop else {
                return false;
            };
            let [arg] = call.args.as_slice() else {
                return false;
            };
            if arg.spread.is_some() {
                return false;
            }
            match name.sym.as_ref() {
                "includes" | "startsWith" | "endsWith" => {
                    ident(&m.obj) == Some(id) && string(&arg.expr).is_some()
                }
                "test" => {
                    matches!(&*m.obj, Expr::Lit(Lit::Regex(_))) && ident(&arg.expr) == Some(id)
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn chunk_value(expr: &Expr, id: &str) -> bool {
    match expr {
        Expr::Cond(c) => {
            chunk_test(&c.test, id) && chunk_value(&c.cons, id) && chunk_value(&c.alt, id)
        }
        _ => string(expr).is_some() || ident(expr) == Some("undefined") && id != "undefined",
    }
}

fn chunk_body(block: &FunctionBody, id: &str) -> bool {
    fn instruction(stmt: &Stmt, id: &str) -> bool {
        match stmt {
            Stmt::If(c) => {
                chunk_test(&c.test, id)
                    && instruction(&c.cons, id)
                    && c.alt.as_deref().is_none_or(|s| instruction(s, id))
            }
            Stmt::Block(b) => b.stmts.iter().all(|s| instruction(s, id)),
            Stmt::Return(r) => r.arg.as_ref().is_none_or(|e| chunk_value(e, id)),
            _ => false,
        }
    }
    block.stmts.iter().all(|s| instruction(s, id))
}

fn chunk_function(f: &Function) -> Option<()> {
    let [arg] = f.params.as_slice() else {
        return None;
    };
    if f.is_async || f.is_generator || !f.decorators.is_empty() || !arg.decorators.is_empty() {
        return None;
    }
    chunk_body(f.body.as_ref()?, parameter(arg)?).then_some(())
}

fn chunk_output(expr: &Expr) -> Option<()> {
    let opts = object(expr)?;
    if opts.len() != 1 {
        return None;
    }
    let Expr::Object(layout) = *opts.get("output")? else {
        return None;
    };
    let [PropOrSpread::Prop(single)] = layout.props.as_slice() else {
        return None;
    };
    match &**single {
        Prop::Method(m) if key(&m.key)? == "manualChunks" => chunk_function(&m.function),
        Prop::KeyValue(kv) if key(&kv.key)? == "manualChunks" => match &*kv.value {
            Expr::Fn(f) => chunk_function(&f.function),
            Expr::Arrow(a) if !a.is_async && !a.is_generator => {
                let [Pat::Ident(p)] = a.params.as_slice() else {
                    return None;
                };
                let id = p.id.sym.as_ref();
                match &*a.body {
                    ArrowFunctionBody::FunctionBody(b) => chunk_body(b, id),
                    ArrowFunctionBody::Expr(e) => chunk_value(e, id),
                }
                .then_some(())
            }
            Expr::Object(_) => {
                for value in object(&kv.value)?.values() {
                    let Expr::Array(list) = value else {
                        return None;
                    };
                    for item in &list.elems {
                        let item = item.as_ref()?;
                        if item.spread.is_some() || string(&item.expr).is_none() {
                            return None;
                        }
                    }
                }
                Some(())
            }
            _ => None,
        },
        _ => None,
    }
}

fn chunk_layout(build: &Expr, purpose: Purpose) -> Option<()> {
    let mut has_output = false;
    for (name, value) in object(build)? {
        match name {
            "cssCodeSplit" | "reportCompressedSize" if matches!(value, Expr::Lit(Lit::Bool(_))) => {
            }
            // Preview runs in a modern browser. For explicit deployment
            // targets, let Vite lower every module, including new helpers.
            "target"
                if purpose == Purpose::PreparedReact
                    && string(value).is_some_and(|s| {
                        matches!(s, "esnext" | "modules" | "baseline-widely-available")
                            || s.strip_prefix("es")
                                .and_then(|v| v.parse::<u16>().ok())
                                .is_some_and(|y| (2015..=2026).contains(&y))
                    }) => {}
            "rollupOptions" | "rolldownOptions" if !has_output => {
                chunk_output(value)?;
                has_output = true;
            }
            _ => return None,
        }
    }
    Some(())
}

// These integrations leave React component source alone. Keep their asset
// resolution in Vite and reuse only bindings from an existing preview.
fn react_adapter(call: &CallExpr, names: &BTreeMap<&str, Binding>) -> Option<()> {
    let Callee::Expr(f) = &call.callee else {
        return None;
    };
    match names.get(ident(f)?)? {
        Binding::Tagger if call.args.is_empty() => Some(()),
        Binding::Svg if call.args.is_empty() => Some(()),
        Binding::Svg => {
            let [arg] = args(&call.args)?[..] else {
                return None;
            };
            let opts = object(arg)?;
            if opts.len() != 1 {
                return None;
            }
            for (name, expr) in object(opts.get("svgrOptions")?)? {
                match name {
                    "icon" if matches!(expr, Expr::Lit(Lit::Bool(_))) => {}
                    "exportType" | "namedExport" if string(expr).is_some() => {}
                    _ => return None,
                }
            }
            Some(())
        }
        _ => None,
    }
}

fn alias_target<'a>(
    expr: &'a Expr,
    names: &BTreeMap<&str, Binding>,
    purpose: Purpose,
) -> Option<&'a str> {
    let url = match expr {
        Expr::Member(m) if matches!(&m.prop, MemberProp::Ident(p) if p.sym=="pathname") => &*m.obj,
        Expr::Call(c) => {
            let Callee::Expr(func) = &c.callee else {
                return None;
            };
            let binding = match &**func {
                Expr::Member(m)
                    if matches!(&m.prop, MemberProp::Ident(p) if p.sym=="resolve")
                        && names.get(ident(&m.obj)?) == Some(&Binding::Path) =>
                {
                    &Binding::Resolve
                }
                _ => names.get(ident(func)?)?,
            };
            match (binding, &args(&c.args)?[..]) {
                (Binding::FileUrlToPath, [value]) => *value,
                (Binding::Resolve, [root, file])
                    if ident(root) == Some("__dirname")
                        || purpose != Purpose::Compile
                            && matches!(root, Expr::Member(m)
                        if matches!(&*m.obj, Expr::MetaProp(p) if p.kind == MetaPropKind::ImportMeta)
                        && matches!(&m.prop, MemberProp::Ident(i) if i.sym == "dirname")) =>
                {
                    let dir = string(file)?;
                    let path = dir.strip_prefix("./").unwrap_or(dir).trim_end_matches('/');
                    return crate::valid_path(path).then_some(path);
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    let Expr::New(n) = url else { return None };
    let [file, base] = args(n.args.as_ref()?)?[..] else {
        return None;
    };
    let Expr::Member(url) = base else { return None };
    let ctor = ident(&n.callee)?;
    if !(names.get(ctor) == Some(&Binding::Url) || ctor == "URL" && !names.contains_key(ctor))
        || !matches!(&*url.obj,Expr::MetaProp(p) if p.kind==MetaPropKind::ImportMeta)
        || !matches!(&url.prop,MemberProp::Ident(i) if i.sym=="url")
    {
        return None;
    }
    let path = string(file)?.strip_prefix("./")?.trim_end_matches('/');
    crate::valid_path(path).then_some(path)
}

// Vite parses string defines as expressions. Accept only JSON primitives.
fn constant(expr: &Expr) -> Option<Lit> {
    let expr = if let Some(a) = method(expr, "JSON", "stringify") {
        let [one] = a[..] else { return None };
        one
    } else if let Some(text) = string(expr) {
        return Some(match serde_json::from_str(text).ok()? {
            serde_json::Value::String(v) => Lit::Str(v.into()),
            serde_json::Value::Bool(v) => Lit::Bool(v.into()),
            serde_json::Value::Number(v) => Lit::Num(v.as_f64()?.into()),
            serde_json::Value::Null => Lit::Null(Null {
                span: Default::default(),
            }),
            _ => return None,
        });
    } else {
        expr
    };
    match expr {
        Expr::Lit(lit @ (Lit::Str(_) | Lit::Bool(_) | Lit::Num(_) | Lit::Null(_))) => {
            Some(lit.clone())
        }
        _ => None,
    }
}

fn parameter(p: &Param) -> Option<&str> {
    if let Pat::Ident(i) = &p.pat {
        Some(i.id.sym.as_ref())
    } else {
        None
    }
}

fn conditional(f: &Function) -> Option<(&Expr, &Expr)> {
    if f.is_async || f.is_generator {
        return None;
    }
    let [Stmt::If(cond)] = &f.body.as_ref()?.stmts[..] else {
        return None;
    };
    if cond.alt.is_some() {
        return None;
    }
    let body = match &*cond.cons {
        Stmt::Block(b) if b.stmts.len() == 1 => b.stmts.first()?,
        stmt => stmt,
    };
    let Stmt::Return(ret) = body else { return None };
    Some((&cond.test, ret.arg.as_deref()?))
}

impl Rules {
    fn hook(&mut self, o: &ObjectLit) -> Option<()> {
        let (mut resolve, mut load) = (None, None);
        for item in &o.props {
            let PropOrSpread::Prop(p) = item else {
                return None;
            };
            if let Prop::KeyValue(kv) = &**p
                && key(&kv.key)? == "name"
                && string(&kv.value).is_some()
            {
                continue;
            }
            let Prop::Method(m) = &**p else { return None };
            let (test, ret) = conditional(&m.function)?;
            match (key(&m.key)?, &m.function.params[..]) {
                ("transform", [code, id]) => {
                    let [suffix] = method(test, parameter(id)?, "endsWith")?[..] else {
                        return None;
                    };
                    let [from, to] = method(ret, parameter(code)?, "replace")?[..] else {
                        return None;
                    };
                    let (suffix, from, to) = (string(suffix)?, string(from)?, string(to)?);
                    if !suffix.ends_with('x') || from.is_empty() || to.contains('$') {
                        return None;
                    }
                    self.replacements
                        .push((suffix.into(), from.into(), to.into()));
                }
                (kind @ ("resolveId" | "load"), [id]) => {
                    let Expr::Bin(b) = test else { return None };
                    if b.op != BinaryOp::EqEqEq || ident(&b.left)? != parameter(id)? {
                        return None;
                    }
                    let pair = (string(&b.right)?, string(ret)?);
                    if kind == "resolveId" {
                        resolve = Some(pair)
                    } else {
                        load = Some(pair)
                    }
                }
                _ => return None,
            }
        }
        if resolve.is_some() || load.is_some() {
            let (spec, internal) = resolve?;
            let (id, source) = load?;
            if internal != id || !id.starts_with('\0') || !spec.starts_with("virtual:") {
                return None;
            }
            let unit = crate::compile("virtual.js", source).ok()?;
            if !unit.imports.is_empty()
                || unit.vite
                || self.modules.insert(spec.into(), source.into()).is_some()
            {
                return None;
            }
        }
        Some(())
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::parse_config(text, Purpose::Compile)
    }

    pub fn supports_prepared_react(text: &str) -> bool {
        Self::parse_config(text, Purpose::PreparedReact).is_some()
    }

    pub fn supports_linked_react(text: &str) -> bool {
        Self::parse_config(text, Purpose::LinkedReact).is_some()
    }

    fn parse_config(text: &str, purpose: Purpose) -> Option<Self> {
        let file = SourceMap::default().new_source_file(FileName::Anon.into(), text.to_owned());
        let mut errors = Vec::new();
        let module = parse_file_as_module(
            &file,
            Syntax::Typescript(TsSyntax::default()),
            Default::default(),
            None,
            &mut errors,
        )
        .ok()?;
        if !errors.is_empty() {
            return None;
        }
        let mut config = None;
        let mut names = BTreeMap::new();
        for item in &module.body {
            match item {
                ModuleItem::ModuleDecl(ModuleDecl::Import(i)) => imports(i, &mut names, purpose)?,
                ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultExpr(e)) if config.is_none() => {
                    config = Some(e.expr.as_ref())
                }
                _ => return None,
            }
        }
        let config = match config? {
            Expr::Call(c) => {
                let Callee::Expr(func) = &c.callee else {
                    return None;
                };
                if names.get(ident(func)?) != Some(&Binding::DefineConfig) {
                    return None;
                }
                let [one] = args(&c.args)?[..] else {
                    return None;
                };
                object(one)?
            }
            expr => object(expr)?,
        };
        let mut plan = Self::default();
        for (k, v) in config {
            match k {
                "cacheDir" if string(v).is_some() => {}
                "build" if purpose != Purpose::Compile => chunk_layout(v, purpose)?,
                "optimizeDeps" if purpose != Purpose::Compile => {
                    let opts = object(v)?;
                    let Expr::Array(list) = *opts.get("include")? else {
                        return None;
                    };
                    if opts.len() != 1
                        || !list.elems.iter().all(|item| {
                            item.as_ref()
                                .is_some_and(|i| i.spread.is_none() && string(&i.expr).is_some())
                        })
                    {
                        return None;
                    }
                }
                "define" if purpose == Purpose::Compile => {
                    for (name, value) in object(v)? {
                        if name.contains('.') || name == "process" || name == "global" {
                            return None;
                        }
                        plan.constants.insert(name.into(), constant(value)?);
                    }
                }
                "resolve" => {
                    let opts = object(v)?;
                    if opts.len() != 1 {
                        return None;
                    }
                    if matches!(opts.get("tsconfigPaths"), Some(Expr::Lit(Lit::Bool(b))) if b.value)
                    {
                        plan.tsconfig_paths = true;
                        continue;
                    }
                    for (name, value) in object(opts.get("alias")?)? {
                        // Vite uses first-match order. The graph uses longest-prefix
                        // matching and interprets '*' as a wildcard.
                        if name.is_empty()
                            || name.contains('*')
                            || name.ends_with('/')
                            || name
                                .match_indices('/')
                                .any(|(i, _)| plan.aliases.contains_key(&name[..i]))
                        {
                            return None;
                        }
                        let target = alias_target(value, &names, purpose)?;
                        plan.aliases.insert(name.into(), target.into());
                        plan.aliases
                            .insert(format!("{name}/*"), format!("{target}/*"));
                    }
                }
                "plugins" => {
                    let Expr::Array(list) = v else { return None };
                    for item in &list.elems {
                        let item = item.as_ref()?;
                        if item.spread.is_some() {
                            return None;
                        }
                        match &*item.expr {
                            Expr::Call(c)
                                if c.args.is_empty()
                                    && matches!(&c.callee,Callee::Expr(f) if names.get(ident(f)?) == Some(&Binding::Framework)) =>
                                {}
                            Expr::Call(c) if purpose != Purpose::Compile => {
                                react_adapter(c, &names)?
                            }
                            Expr::Object(o) if purpose == Purpose::Compile => plan.hook(o)?,
                            _ => return None,
                        }
                    }
                }
                _ => return None,
            }
        }
        Some(plan)
    }

    pub fn replaces_source(&self, name: &str) -> bool {
        self.replacements
            .iter()
            .any(|(suffix, _, _)| name.ends_with(suffix))
    }

    pub(crate) fn rewrite<'a>(&self, name: &str, text: &'a str) -> std::borrow::Cow<'a, str> {
        let mut result = std::borrow::Cow::Borrowed(text);
        for (suffix, from, to) in &self.replacements {
            if name.ends_with(suffix) && result.contains(from) {
                result = std::borrow::Cow::Owned(result.replacen(from, to, 1));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::Rules;
    use anyhow::{Context, Result};

    #[test]
    fn static_rules_preserve_scope_and_resolve_virtual_modules() -> Result<()> {
        let rules = Rules::parse(
            r#"
            export default {
              define: {TOTAL: 21, NAME: JSON.stringify('vendor')},
              resolve: {alias: {'~cards':new URL('./src/cards',import.meta.url).pathname}},
              plugins: [
                {name:'constant',transform(text,path) {
                  if(path.endsWith('Total.tsx'))return text.replace('amount','total')
                }},
                {name:'unit',resolveId(id){if(id==='virtual:unit')return '\0unit'},
                 load(path){if(path==='\0unit')return 'export default 4'}}
              ]
            }
        "#,
        )
        .context("valid static config")?;
        assert_eq!(
            rules.aliases.get("~cards/*").map(String::as_str),
            Some("src/cards/*")
        );
        assert_eq!(
            rules.modules.get("virtual:unit").map(String::as_str),
            Some("export default 4")
        );
        let source = "export const amount=TOTAL;export function title(NAME){return NAME}";
        let js = rules.compile("Total.tsx", source)?.code;
        assert!(
            js.contains("21") && js.contains("total") && !js.contains("vendor"),
            "{js}"
        );
        let short = rules
            .compile("info.ts", "export const fields = {TOTAL}")?
            .code;
        assert!(short.contains("21"), "{short}");
        assert_eq!(rules.rewrite("Item.tsx", source), source);
        Ok(())
    }

    #[test]
    fn preview_integrations_never_enable_native_compilation_or_arbitrary_hooks() {
        let config = r#"import react from '@vitejs/plugin-react';
        import {makeTagger as mark} from 'miaoda-sc-plugin';
        import svg from 'vite-plugin-svgr';
        export default {plugins:[mark(),react(),svg({svgrOptions:{icon:true}})]}"#;
        assert!(Rules::supports_prepared_react(config));
        assert!(Rules::supports_prepared_react(
            &config.replace("makeTagger", "miaodaDevPlugin")
        ));
        assert!(Rules::parse(config).is_none());
        for other in [
            config.replace("miaoda-sc-plugin", "custom"),
            config.replace("makeTagger", "replace"),
            config.replace("mark()", "mark({appType:'miniapp'})"),
            config.replace("svgrOptions:", "include:'**/*.tsx',svgrOptions:"),
            config.replace("react()", "react({babel:{}})"),
            config.replace("mark()", "{name:'replace',transform(code){return code}}"),
            config.replace("mark()", "...plugins"),
        ] {
            assert!(!Rules::supports_prepared_react(&other), "{other}");
        }
    }

    #[test]
    fn prepared_imports_keep_the_project_chunk_layout() {
        let config = "export default {build:{rollupOptions:{output:{manualChunks(id){return id.includes('vendor')?'lib':undefined}}}}}";
        assert!(Rules::supports_prepared_react(config));
        assert!(Rules::parse(config).is_none());
        for other in [
            config.replace("manualChunks", "renderChunk"),
            config.replace("output:", "plugins:[myTransform()],output:"),
            config.replace("manualChunks", "...shared,manualChunks"),
        ] {
            assert!(!Rules::supports_prepared_react(&other));
        }
    }

    #[test]
    fn nested_chunk_rules_only_use_module_ids() {
        let code = r#"export default {build:{rollupOptions:{output:{manualChunks(id){
            if(id.includes("vendor")){
                if(id.endsWith(".js"))return "js";
                if(id.includes("ui"))return "ui";
            }
            return undefined;
        }}}}}"#;
        assert!(Rules::supports_prepared_react(code));
        assert!(Rules::supports_linked_react(code));
        assert!(!Rules::supports_prepared_react(
            &code.replace("return \"js\"", "return sideEffect()")
        ));
    }

    #[test]
    fn standard_chunk_settings_require_local_classifiers() {
        let config = r#"export default {build:{
            target:'es2020',cssCodeSplit:true,reportCompressedSize:false,
            rollupOptions:{output:{manualChunks(id:string){
                if(!id.includes('/node_modules/')) return;
                if(id.includes('date') || /charts/.test(id)) return 'tools';
                return 'vendor';
            }}}
        }}"#;
        assert!(Rules::supports_prepared_react(config));
        assert!(!Rules::supports_linked_react(config));
        assert!(Rules::supports_linked_react(
            &config.replace("target:'es2020',", "")
        ));
        assert!(Rules::parse(config).is_none());
        for other in [
            config.replace("'es2020'", "getTarget()"),
            config.replace("cssCodeSplit:true", "cssCodeSplit:foo"),
            config.replace("reportCompressedSize", "sourcemap"),
            config.replace("return 'vendor'", "return group(id)"),
            config.replace("id.includes('date')", "readFiles(id)"),
            config.replace("/charts/.test(id)", "re.test(id)"),
            config.replace("id:string", "id:string,ctx"),
        ] {
            assert!(!Rules::supports_prepared_react(&other), "{other}");
        }
        let manual = |value: &str| {
            format!(
                "export default {{build:{{rollupOptions:{{output:{{manualChunks:{value}}}}}}}}}"
            )
        };
        for value in [
            "id=>id.endsWith('.js')?'code':undefined",
            "{core:['react','react-dom']}",
        ] {
            assert!(Rules::supports_prepared_react(&manual(value)), "{value}");
        }
        for value in [
            "id=>fetch(id)",
            "function(id){touch(id);return 'x'}",
            "{core:[choose()]}",
            "async id=>'x'",
            "id=>id.includes(getId())?'x':'y'",
        ] {
            assert!(!Rules::supports_prepared_react(&manual(value)), "{value}");
        }
    }

    #[test]
    fn static_vite_aliases_require_known_imports_and_local_targets() -> Result<()> {
        let rules = Rules::parse(
            r#"
            import {defineConfig} from 'vite'
            import react from '@vitejs/plugin-react'
            import {URL, fileURLToPath} from 'node:url'
            import path from 'node:path'
            export default defineConfig({plugins:[react()], resolve:{alias:{
              '@':fileURLToPath(new URL('./src', import.meta.url)),
              '~lib':path.resolve(__dirname,'src/lib')
            }}})
        "#,
        )
        .context("static project aliases")?;
        assert_eq!(rules.aliases["@"], "src");
        assert_eq!(rules.aliases["@/*"], "src/*");
        assert_eq!(rules.aliases["~lib/*"], "src/lib/*");
        let renamed = Rules::parse(
            r#"
            import {defineConfig as config} from 'vite'
            import {resolve as dir} from 'path'
            import {fileURLToPath as file} from 'url'
            export default config({resolve:{alias:{
              '@':file(new URL('./src', import.meta.url)),
              '~lib':dir(__dirname,'./src/lib')
            }}})
        "#,
        )
        .context("renamed imports")?;
        assert_eq!(rules.aliases, renamed.aliases);
        for target in [
            "path.resolve(process.cwd(),'src')",
            "path.resolve(__dirname,'../outside')",
            "path.resolve(__dirname,process.env.DIR)",
            "path['resolve'](__dirname,'src')",
            "fileURLToPath(new URL('./src',base))",
            "fileURLToPath(new URL('../src',import.meta.url))",
        ] {
            let config = format!(
                "import path from 'node:path';import {{fileURLToPath}} from 'url';export default {{resolve:{{alias:{{'@':{target}}}}}}}"
            );
            assert!(Rules::parse(&config).is_none(), "{config}");
        }
        Ok(())
    }

    #[test]
    fn dynamic_rules_cannot_silently_bypass_the_project_compiler() {
        for config in [
            "import {defineConfig} from 'vite';export default defineConfig(()=>({}))",
            "import path from 'path';export default {resolve:{alias:{'*':path.resolve(__dirname,'src')}}}",
            "import path from 'path';export default {resolve:{alias:{'@':path.resolve(__dirname,'src'),'@/a':path.resolve(__dirname,'b')}}}",
            "import {defineConfig} from './helper';export default defineConfig({})",
            "import type path from 'path';export default {resolve:{alias:{x:path.resolve(__dirname,'src')}}}",
            "export default {resolve:{alias:{x:fileURLToPath(new URL('./src',import.meta.url))}}}",
            "import {resolve as URL} from 'path';export default {resolve:{alias:{x:new URL('./src',import.meta.url).pathname}}}",
            "export default {define:{TITLE:process.env.NAME}}",
            "export default {define:{TITLE:'compute()'}}",
            "export default {resolve:{alias:{'~':new URL('../app',import.meta.url).pathname}}}",
            "export default {plugins:[{transform(code,id){return code.toUpperCase()}}]}",
            "export default {plugins:[{transform(src,id){if(id.endsWith('.jsx'))return src.replace('x','$&!')}}]}",
            "export default {plugins:[{resolveId(id){if(id==='virtual:item')return 'item'}}]}",
            "export default {plugins:[{load(id){if(id==='item')return 'export default 1'}}]}",
            "export default {plugins:[{name:'x',transformIndexHtml(){}}]}",
        ] {
            assert!(Rules::parse(config).is_none(), "{config}");
        }
    }
}
