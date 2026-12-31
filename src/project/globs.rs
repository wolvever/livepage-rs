// Bound the fast path to unchanged Vite file discovery. A raw glob can
// observe source edits, not only a change in the list of matching paths.
use super::Site;
use swc_core::ecma::{
    ast::{
        CallExpr, Callee, Expr, Lit, MemberExpr, MemberProp, MetaPropKind, Prop, PropName,
        PropOrSpread,
    },
    parser::TsSyntax,
    visit::{Visit, VisitWith},
};

struct Pattern {
    dir: String,
    recursive: bool,
    leaf: String,
}

impl Pattern {
    fn parse(owner: &str, call: &CallExpr) -> Option<Self> {
        if call.args.len() > 2 || call.args.iter().any(|a| a.spread.is_some()) {
            return None;
        }
        if let Some(options) = call.args.get(1) {
            let Expr::Object(opts) = &*options.expr else {
                return None;
            };
            for field in &opts.props {
                let PropOrSpread::Prop(prop) = field else {
                    return None;
                };
                let Prop::KeyValue(kv) = &**prop else {
                    return None;
                };
                let PropName::Ident(name) = &kv.key else {
                    return None;
                };
                match (&*name.sym, &*kv.value) {
                    ("query" | "import", Expr::Lit(Lit::Str(_)))
                    | ("eager", Expr::Lit(Lit::Bool(_))) => (),
                    _ => return None,
                }
            }
        }
        let Expr::Lit(Lit::Str(text)) = &*call.args.first()?.expr else {
            return None;
        };
        let glob = text.value.as_str()?;
        let path = if let Some(path) = glob.strip_prefix('/') {
            path.to_owned()
        } else {
            let parent = owner
                .rsplit_once('/')
                .map_or("", |(dir, _)| &owner[..=dir.len()]);
            format!("{parent}{}", glob.strip_prefix("./")?)
        };
        let leaf = path.rsplit('/').next()?;
        let dir = path.strip_suffix(leaf)?;
        let recursive = dir.ends_with("**/");
        let dir = dir.strip_suffix("**/").unwrap_or(dir);
        if !dir.is_empty() && !livepage_rs::valid_path(dir.strip_suffix('/')?) {
            return None;
        }
        if let Some(exts) = leaf.strip_prefix("*.{").and_then(|s| s.strip_suffix('}')) {
            if !exts.contains(',')
                || !exts
                    .split(',')
                    .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            {
                return None;
            }
        } else if !(leaf == "*" || leaf.strip_prefix("*.").is_some_and(livepage_rs::valid_path)) {
            return None;
        }
        Some(Self {
            dir: dir.into(),
            recursive,
            leaf: leaf.into(),
        })
    }

    fn matches(&self, path: &str) -> bool {
        let Some(rest) = path.strip_prefix(&self.dir) else {
            return false;
        };
        if !self.recursive && rest.contains('/') {
            return false;
        }
        if let Some(set) = self
            .leaf
            .strip_prefix("*.{")
            .and_then(|s| s.strip_suffix('}'))
        {
            return rest
                .rsplit_once('.')
                .is_some_and(|(_, ext)| set.split(',').any(|s| s == ext));
        }
        rest.ends_with(&self.leaf[1..])
    }
}

fn glob(member: &MemberExpr) -> bool {
    matches!(&*member.obj,Expr::MetaProp(p) if p.kind==MetaPropKind::ImportMeta)
        && matches!(&member.prop,MemberProp::Ident(i) if i.sym=="glob")
}

struct Scan<'a> {
    owner: &'a str,
    patterns: Option<&'a mut Vec<Pattern>>,
}
impl Visit for Scan<'_> {
    fn visit_call_expr(&mut self, call: &CallExpr) {
        if let Callee::Expr(expr) = &call.callee
            && let Expr::Member(member) = &**expr
            && glob(member)
        {
            if let Some(p) = Pattern::parse(self.owner, call)
                && let Some(patterns) = &mut self.patterns
            {
                patterns.push(p);
            } else {
                self.patterns = None;
            }
            return;
        }
        call.visit_children_with(self);
    }
    fn visit_member_expr(&mut self, member: &MemberExpr) {
        if glob(member) {
            self.patterns = None;
        }
        member.visit_children_with(self);
    }
}

#[derive(Default)]
pub(crate) struct Globs {
    owners: Vec<String>,
    patterns: Vec<Pattern>,
}
impl Globs {
    pub fn read(files: &Site) -> Option<Self> {
        let mut out = Self::default();
        for (name, text) in files {
            if !matches!(
                name.rsplit_once('.'),
                Some((
                    _,
                    "ts" | "tsx" | "js" | "jsx" | "mts" | "mjs" | "cjs" | "cts" | "vue"
                ))
            ) {
                continue;
            }
            if text.contains("require.context") {
                return None;
            }
            if !text.contains("glob") || !text.contains("meta") {
                continue;
            }
            let module = crate::prepared::component::parse_module(
                text,
                TsSyntax {
                    tsx: name.ends_with('x'),
                    ..Default::default()
                },
            )?;
            let previous = out.patterns.len();
            let mut scan = Scan {
                owner: name,
                patterns: Some(&mut out.patterns),
            };
            module.visit_with(&mut scan);
            scan.patterns?;
            if out.patterns.len() != previous {
                out.owners.push(name.clone());
            }
        }
        Some(out)
    }
    pub fn excludes(&self, path: &str) -> bool {
        !self.owners.iter().any(|s| s == path) && !self.patterns.iter().any(|p| p.matches(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn read(code: &str) -> Option<Globs> {
        Globs::read(&Site::from([(
            "src/a/main.ts".into(),
            code.to_owned().into(),
        )]))
    }
    #[test]
    fn require_disjoint_globs_for_helpers_and_edits() {
        let g=read("const a=import.meta.glob('/src/pages/**/*.{ts,tsx}',{query:'?raw',eager:true});const b=import.meta.glob('./*.js');").unwrap();
        for name in [
            "src/pages/one.ts",
            "src/pages/views/two.tsx",
            "src/a/main.ts",
            "src/a/x.js",
        ] {
            assert!(!g.excludes(name), "{name}");
        }
        for name in ["src/other/one.ts", "src/pages/one.js", "src/a/pages/x.js"] {
            assert!(g.excludes(name), "{name}");
        }
        for code in [
            "import.meta.glob(pattern)",
            "import.meta.glob('@/pages/*.ts')",
            "import.meta.glob('./*.js',{base:'../pages'})",
            "const load=import.meta.glob",
            "require.context('./pages')",
        ] {
            assert!(read(code).is_none(), "{code}");
        }
    }
}
