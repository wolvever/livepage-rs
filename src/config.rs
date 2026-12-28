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
        props.insert(key(&kv.key)?, kv.value.as_ref());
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

fn alias_target(expr: &Expr) -> Option<&str> {
    let Expr::Member(m) = expr else { return None };
    let Expr::New(n) = &*m.obj else { return None };
    let [file, base] = args(n.args.as_ref()?)?[..] else {
        return None;
    };
    let Expr::Member(url) = base else { return None };
    if ident(&n.callee)? != "URL"
        || !matches!(&m.prop,MemberProp::Ident(i) if i.sym=="pathname")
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
        let mut framework = None;
        for item in &module.body {
            match item {
                ModuleItem::ModuleDecl(ModuleDecl::Import(i))
                    if matches!(
                        i.src.value.as_str()?,
                        "@vitejs/plugin-react" | "@vitejs/plugin-vue"
                    ) =>
                {
                    let [ImportSpecifier::Default(spec)] = &i.specifiers[..] else {
                        return None;
                    };
                    framework = Some(spec.local.sym.as_ref());
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultExpr(e)) => {
                    config = Some(object(&e.expr)?)
                }
                _ => return None,
            }
        }
        let mut plan = Self::default();
        for (k, v) in config? {
            match k {
                "cacheDir" if string(v).is_some() => {}
                "define" => {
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
                    for (name, value) in object(opts.get("alias")?)? {
                        let target = alias_target(value)?;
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
                                    && matches!(&c.callee,Callee::Expr(f) if framework.is_some() && ident(f)==framework) =>
                                {}
                            Expr::Object(o) => plan.hook(o)?,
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
    fn dynamic_rules_cannot_silently_bypass_the_project_compiler() {
        for config in [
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
