// The compiler marks a single text child by its complete source context.
// Only closed expressions can be moved out of the component's lexical scope.
use crate::project::{Site, sha256};
use std::sync::Arc;
use swc_core::{
    common::{FileName, SourceMap, Spanned},
    ecma::{
        ast::{Callee, Expr, Lit, MemberProp},
        codegen::to_code,
        parser::{Syntax, parse_file_as_expr},
    },
};

const SCRIPT: &str = "__lp_value.js";
const TAG: &str = r#"<script src="/site/__lp_value.js"></script>"#;

fn closed(expr: &Expr) -> bool {
    match expr {
        Expr::Lit(Lit::Str(_) | Lit::Num(_)) => true,
        Expr::Paren(e) => closed(&e.expr),
        Expr::Unary(e) => {
            matches!(
                e.op,
                swc_core::ecma::ast::UnaryOp::Minus | swc_core::ecma::ast::UnaryOp::Plus
            ) && closed(&e.arg)
        }
        Expr::Bin(e) => {
            matches!(
                e.op,
                swc_core::ecma::ast::BinaryOp::Add
                    | swc_core::ecma::ast::BinaryOp::Sub
                    | swc_core::ecma::ast::BinaryOp::Mul
                    | swc_core::ecma::ast::BinaryOp::Div
                    | swc_core::ecma::ast::BinaryOp::Mod
            ) && closed(&e.left)
                && closed(&e.right)
        }
        Expr::Call(e) => {
            let Callee::Expr(callee) = &e.callee else {
                return false;
            };
            let Expr::Member(member) = &**callee else {
                return false;
            };
            let MemberProp::Ident(method) = &member.prop else {
                return false;
            };
            matches!(&*member.obj, Expr::Ident(obj) if obj.sym=="Math")
                && matches!(
                    method.sym.as_ref(),
                    "floor" | "ceil" | "round" | "min" | "max" | "abs" | "trunc" | "sqrt" | "pow"
                )
                && e.args.iter().all(|a| a.spread.is_none() && closed(&a.expr))
        }
        _ => false,
    }
}

fn expression(s: &str, name: &str) -> Option<String> {
    let (start, end) = if name.ends_with(".vue") {
        ("{{", "}}")
    } else {
        ("{", "}")
    };
    let Some(body) = s.strip_prefix(start).and_then(|v| v.strip_suffix(end)) else {
        return (!s.is_empty() && !s.contains(['{', '}', '\n', '\r', '&', '<', '>']))
            .then(|| serde_json::json!(s).to_string());
    };
    let file = SourceMap::default().new_source_file(FileName::Anon.into(), format!("({body})"));
    let mut errors = vec![];
    let parsed = parse_file_as_expr(
        &file,
        Syntax::default(),
        Default::default(),
        None,
        &mut errors,
    )
    .ok()?;
    // SWC can return the first complete expression with trailing tokens.
    if parsed.span().lo != file.start_pos || parsed.span().hi != file.end_pos {
        return None;
    }
    (errors.is_empty() && closed(&parsed)).then(|| to_code(&*parsed))
}

pub fn active(site: &Site) -> bool {
    site.contains_key(SCRIPT)
        && site
            .get("index.html")
            .is_some_and(|html| html.contains(TAG))
}

pub fn patch(site: &Site, name: &str, old: &str, new: &str) -> Option<Site> {
    let html = site.get("index.html")?;
    if !(name.ends_with(".vue") || name.ends_with(".tsx") || name.ends_with(".jsx"))
        || old.len() > 512 * 1024
        || html.contains("integrity=")
        || html
            .to_ascii_lowercase()
            .contains("content-security-policy")
    {
        return None;
    }
    let common = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let start = old.get(..common)?.rfind('>')? + 1;
    let end = start + old.get(start..)?.find('<')?;
    let before = old.get(start..end)?;
    let after = new.get(start..)?.strip_suffix(&old[end..])?;
    if after.len() > 1024
        || before.trim().is_empty()
        || before.replacen(before.trim(), after.trim(), 1) != after
    {
        return None;
    }
    let digest = sha256(&format!("{name}\0{}\0{}", &old[..start], &old[end..]));
    let key = format!("lp-{}", &digest[..32]);
    if !site
        .iter()
        .any(|(p, src)| (p.ends_with(".js") || p.ends_with(".mjs")) && src.contains(&key))
    {
        return None;
    }
    if let Some(previous) = site.get(SCRIPT)
        && (!active(site) || !previous.starts_with(&format!("globalThis.__lpValues={{\"{key}\":")))
    {
        return None;
    }
    let code = expression(after.trim(), name)?;
    // A locally bound Math can change the meaning of the expression.
    if code.contains("Math.") && (old[..start].contains("Math") || old[end..].contains("Math")) {
        return None;
    }
    let mut next = site.clone();
    if !active(site) {
        let at = html
            .find("<head>")
            .map_or_else(|| html.find('<'), |i| Some(i + 6))?;
        let mut index = html.as_ref().clone();
        index.insert_str(at, TAG);
        next.insert("index.html".into(), Arc::new(index));
    }
    next.insert(
        SCRIPT.into(),
        Arc::new(format!(
            "globalThis.__lpValues={{\"{key}\":({code})}};dispatchEvent(new Event('lp:value'));"
        )),
    );
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_dynamic_expressions() {
        for s in [
            "{price}",
            "{Math.random()}",
            "{foo()}",
            "{Math[f](x)}",
            "{4);x();(3}",
            "{Math.ceil(3); f()}",
            "{3+}",
            "{this}",
            "{...a}",
        ] {
            assert!(expression(s, "x.tsx").is_none(), "{s}");
        }
        assert!(expression("{'sum ' + (2 + Math.ceil(3.5))}", "x.tsx").is_some());
    }
}
