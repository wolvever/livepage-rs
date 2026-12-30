// The compiler marks a single text child by its complete source context.
// Only closed expressions can be moved out of the component's lexical scope.
use crate::project::{Site, sha256};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};
use swc_core::{
    common::{FileName, SourceMap, Spanned},
    ecma::{
        ast::{Callee, Expr, Lit, MemberProp},
        codegen::to_code,
        parser::{Syntax, parse_file_as_expr},
    },
};

pub(crate) const SCRIPT: &str = "__lp_value.js";
pub(super) const SIGNAL: &str = "dispatchEvent(new Event('lp:value'));";
const TAG: &str = r#"<script src="/site/__lp_value.js"></script>"#;

// Only the immutable starter frame shares hits between workspaces. Cache
// verified markers, never misses or user-supplied text. A different frame
// always checks its own compiled JavaScript.
pub(crate) type Hits = Mutex<BTreeSet<String>>;

#[derive(Clone, Copy)]
pub(crate) struct Page<'a> {
    pub site: &'a Site,
    pub hits: Option<&'a Hits>,
}

impl Page<'_> {
    fn contains(&self, key: &str) -> bool {
        // Keep scans for unrelated edits out of the shared critical section.
        let hits = || self.hits.and_then(|hits| hits.lock().ok());
        if hits().is_some_and(|hits| hits.contains(key)) {
            return true;
        }
        // Reuse the vectorized search across chunks on a cold binding hit.
        let search = memchr::memmem::Finder::new(key.as_bytes());
        let found = self.site.iter().any(|(path, js)| {
            (path.ends_with(".js") || path.ends_with(".mjs"))
                && search.find(js.as_bytes()).is_some()
        });
        if found
            && let Some(mut hits) = hits()
            && hits.len() < 1024
        {
            hits.insert(key.to_owned());
        }
        found
    }
}

fn closed(expr: &Expr, functions: &[String]) -> bool {
    match expr {
        Expr::Lit(Lit::Str(_) | Lit::Num(_)) => true,
        Expr::Paren(e) => closed(&e.expr, functions),
        Expr::Unary(e) => {
            matches!(
                e.op,
                swc_core::ecma::ast::UnaryOp::Minus | swc_core::ecma::ast::UnaryOp::Plus
            ) && closed(&e.arg, functions)
        }
        Expr::Bin(e) => {
            matches!(
                e.op,
                swc_core::ecma::ast::BinaryOp::Add
                    | swc_core::ecma::ast::BinaryOp::Sub
                    | swc_core::ecma::ast::BinaryOp::Mul
                    | swc_core::ecma::ast::BinaryOp::Div
                    | swc_core::ecma::ast::BinaryOp::Mod
            ) && closed(&e.left, functions)
                && closed(&e.right, functions)
        }
        Expr::Call(e) => {
            let Callee::Expr(callee) = &e.callee else {
                return false;
            };
            if let Expr::Ident(id) = &**callee {
                return functions.iter().any(|name| id.sym == *name)
                    && e.args
                        .iter()
                        .all(|a| a.spread.is_none() && closed(&a.expr, functions));
            }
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
                && e.args
                    .iter()
                    .all(|a| a.spread.is_none() && closed(&a.expr, functions))
        }
        _ => false,
    }
}

pub(super) fn expression(s: &str, name: &str, functions: &[String]) -> Option<String> {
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
    (errors.is_empty() && closed(&parsed, functions)).then(|| to_code(&*parsed))
}

pub fn active(site: &Site) -> bool {
    site.contains_key(SCRIPT)
        && site
            .get("index.html")
            .is_some_and(|html| html.contains(TAG))
}

pub fn text_update(site: &Site) -> bool {
    site.get(SCRIPT)
        .is_some_and(|script| script.starts_with("globalThis.__lpValues="))
        && active(site)
}

pub(super) fn eligible(site: &Site, name: &str, old: &str) -> Option<()> {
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
    Some(())
}

pub(super) fn leaf<'a>(
    page: Page<'_>,
    name: &str,
    old: &str,
    new: &'a str,
) -> Option<(String, &'a str)> {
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
    if !page.contains(&key) {
        return None;
    }
    let site = page.site;
    let (style, previous) = super::rewrite::parts(site)?;
    if site.contains_key(SCRIPT) {
        let owned = previous.starts_with(&format!("globalThis.__lpValues={{\"{key}\":"))
            || !style.is_empty() && previous.is_empty() && !name.ends_with(".vue");
        if !active(site) || !owned {
            return None;
        }
    }
    // The previous interpolation can itself use Math. Only declarations
    // outside the replaced child could shadow the global in the new code.
    if after.contains("Math") && (old[..start].contains("Math") || old[end..].contains("Math")) {
        return None;
    }
    Some((key, after.trim()))
}

pub fn patch(page: Page<'_>, name: &str, old: &str, new: &str) -> Option<Site> {
    let site = page.site;
    eligible(site, name, old)?;
    let (key, after) = leaf(page, name, old, new)?;
    let code = expression(after, name, &[])?;
    value(site, &key, &code)
}

pub(super) fn value(site: &Site, key: &str, code: &str) -> Option<Site> {
    let (style, _) = super::rewrite::parts(site)?;
    super::rewrite::combined(
        site,
        style,
        format!("globalThis.__lpValues={{\"{key}\":({code})}};"),
    )
}

// Keep the standalone script for a full reload. A mounted preview can
// receive a literal as data. Never interpret a computed expression here.
pub fn literal(script: &str) -> Option<(&str, String)> {
    literal_body(script.strip_suffix(SIGNAL)?)
}

pub(super) fn literal_body(script: &str) -> Option<(&str, String)> {
    let body = script
        .strip_prefix("globalThis.__lpValues={\"")?
        .strip_suffix(")};")?;
    let (key, code) = body.split_once("\":(")?;
    if !key.starts_with("lp-") || !code.starts_with('"') {
        return None;
    }
    Some((key, serde_json::from_str(code).ok()?))
}

pub(super) fn apply(site: &Site, mut script: String) -> Option<Site> {
    let html = site.get("index.html")?;
    let mut next = site.clone();
    if !active(site) {
        let at = html
            .find("<head>")
            .map_or_else(|| html.find('<'), |i| Some(i + 6))?;
        let mut index = html.as_ref().clone();
        index.insert_str(at, TAG);
        next.insert("index.html".into(), Arc::new(index));
    }
    script.push_str(SIGNAL);
    next.insert(SCRIPT.into(), Arc::new(script));
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binding_hits_are_scoped_to_the_compiled_frame() {
        let key = format!("lp-{}", &sha256("App.tsx\0<p>\0</p>")[..32]);
        let mut site = Site::from([
            ("index.html".into(), Arc::new("<head></head>".into())),
            ("app.mjs".into(), Arc::new(key.clone())),
        ]);
        fn check(page: Page<'_>) -> Option<Site> {
            patch(page, "App.tsx", "<p>old</p>", "<p>new</p>")
        }
        let hits = Hits::default();
        let page = Page {
            site: &site,
            hits: Some(&hits),
        };
        assert!(check(page).is_some());
        assert!(check(page).is_some());
        assert_eq!(hits.lock().expect("hits").len(), 1);
        site.remove("app.mjs");
        site.insert("data.json".into(), Arc::new(key));
        let next = Hits::default();
        assert!(
            check(Page {
                site: &site,
                hits: Some(&next)
            })
            .is_none()
        );
        assert!(next.lock().expect("hits").is_empty());
    }

    #[test]
    fn only_json_text_can_skip_script_execution() {
        let mut site = Site::new();
        site.insert("index.html".into(), Arc::new("<head></head>".into()));
        let text = "A \"quote\" )}; 📝";
        let code = serde_json::to_string(text).expect("encode");
        let updated = value(&site, "lp-id", &code).expect("binding");
        assert_eq!(literal(&updated[SCRIPT]), Some(("lp-id", text.to_owned())));
        for code in [r#""a" + 2"#, "3", "(() => 5)()"] {
            let updated = value(&site, "lp-id", code).expect("binding");
            assert!(literal(&updated[SCRIPT]).is_none());
        }
    }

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
            assert!(expression(s, "x.tsx", &[]).is_none(), "{s}");
        }
        assert!(expression("{'sum ' + (2 + Math.ceil(3.5))}", "x.tsx", &[]).is_some());
    }
}
