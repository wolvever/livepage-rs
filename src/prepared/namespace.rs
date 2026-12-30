// Project static reads as live getters and keep direct calls in Vite.
// Computed keys, spreading, mixed uses and passing the object to another
// function all need the full namespace. Keep the decision in one place for
// the Vite preview, the production chunks and later SWC replacements.
use livepage_rs::{Imports, Unit};
use std::collections::BTreeMap;
use swc_core::ecma::{
    ast::{
        AssignTarget, CallExpr, Callee, Expr, ForHead, Ident, IdentName, ImportDecl,
        ImportSpecifier, JSXMemberExpr, JSXObject, MemberExpr, MemberProp, MetaPropKind,
        ModuleDecl, ModuleItem, OptCall, Prop, PropName, PropOrSpread, TaggedTpl, UnaryExpr,
        UnaryOp, UpdateExpr,
    },
    parser::TsSyntax,
    visit::{Visit, VisitWith},
};

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub(crate) enum Access {
    Read,
    Call,
}
type Table = BTreeMap<String, BTreeMap<String, Access>>;

#[derive(Default)]
struct Reads {
    bindings: BTreeMap<String, String>,
    members: Table,
}

impl Reads {
    fn member(&mut self, id: &Ident, prop: &IdentName, access: Access) -> bool {
        let Some(module) = self.bindings.get(id.sym.as_ref()) else {
            return false;
        };
        if prop.sym == "__esModule" {
            return false;
        }
        if let Some(names) = self.members.get_mut(module)
            && let Some(old) = names.insert(prop.sym.to_string(), access)
            && old != access
        {
            self.members.remove(module);
        }
        true
    }
}

// Forwarding a call reads the binding after argument evaluation. Only allow
// data that cannot reassign it. Other calls need their original receiver.
fn passive(value: &Expr) -> bool {
    match value {
        Expr::Lit(_) => true,
        Expr::TsAs(v) => passive(&v.expr),
        Expr::Object(v) => v.props.iter().all(|p| {
            let PropOrSpread::Prop(p) = p else {
                return false;
            };
            let Prop::KeyValue(kv) = &**p else {
                return false;
            };
            !matches!(kv.key, PropName::Computed(_)) && passive(&kv.value)
        }),
        Expr::Member(v) => {
            let Expr::Member(env) = &*v.obj else {
                return false;
            };
            let key = match &v.prop {
                MemberProp::Ident(_) => true,
                MemberProp::Computed(k) => matches!(&*k.expr, Expr::Lit(_)),
                _ => false,
            };
            key && matches!(&env.prop, MemberProp::Ident(id) if id.sym=="env")
                && matches!(&*env.obj, Expr::MetaProp(m) if m.kind==MetaPropKind::ImportMeta)
        }
        _ => false,
    }
}

// A tag, optional call or wrapped callee can access other exports via this.
struct Receiver<'a>(&'a mut Reads);
impl Visit for Receiver<'_> {
    fn visit_ident(&mut self, id: &Ident) {
        self.0.visit_ident(id);
    }
}

impl Visit for Reads {
    fn visit_import_decl(&mut self, _: &ImportDecl) {}
    fn visit_ident(&mut self, id: &Ident) {
        if let Some(module) = self.bindings.get(id.sym.as_ref()) {
            self.members.remove(module);
        }
    }
    fn visit_unary_expr(&mut self, node: &UnaryExpr) {
        if node.op == UnaryOp::Delete {
            node.arg.visit_with(&mut Receiver(self));
        } else {
            node.arg.visit_with(self);
        }
    }
    fn visit_assign_target(&mut self, node: &AssignTarget) {
        node.visit_with(&mut Receiver(self));
    }
    fn visit_update_expr(&mut self, node: &UpdateExpr) {
        node.visit_with(&mut Receiver(self));
    }
    fn visit_for_head(&mut self, node: &ForHead) {
        node.visit_with(&mut Receiver(self));
    }
    fn visit_call_expr(&mut self, node: &CallExpr) {
        if let Callee::Expr(callee) = &node.callee {
            if let Expr::Member(method) = &**callee
                && let Expr::Ident(id) = &*method.obj
                && let MemberProp::Ident(prop) = &method.prop
                && node
                    .args
                    .iter()
                    .all(|a| a.spread.is_none() && passive(&a.expr))
                && self.member(id, prop, Access::Call)
            {
                node.args.visit_with(self);
                return;
            }
            callee.visit_with(&mut Receiver(self));
        }
        node.args.visit_with(self);
    }
    fn visit_opt_call(&mut self, node: &OptCall) {
        node.callee.visit_with(&mut Receiver(self));
        node.args.visit_with(self);
    }
    fn visit_tagged_tpl(&mut self, node: &TaggedTpl) {
        node.tag.visit_with(&mut Receiver(self));
        node.tpl.visit_with(self);
    }
    fn visit_member_expr(&mut self, node: &MemberExpr) {
        if let Expr::Ident(id) = &*node.obj
            && let MemberProp::Ident(prop) = &node.prop
            && self.member(id, prop, Access::Read)
        {
            return;
        }
        node.visit_children_with(self);
    }
    fn visit_jsx_member_expr(&mut self, node: &JSXMemberExpr) {
        if let JSXObject::Ident(id) = &node.obj
            && self.member(id, &node.prop, Access::Read)
        {
            return;
        }
        node.visit_children_with(self);
    }
}

pub(crate) fn members(source: &str) -> Table {
    if !source.contains('*') || source.len() > 512 * 1024 {
        return Table::new();
    }
    let Some(module) = super::component::parse_module(
        source,
        TsSyntax {
            tsx: true,
            ..Default::default()
        },
    ) else {
        return Table::new();
    };
    let mut reads = Reads::default();
    let mut seen = std::collections::BTreeSet::new();
    for item in &module.body {
        if let ModuleItem::ModuleDecl(ModuleDecl::Import(i)) = item
            && !i.type_only
            && let Some(id) = i.src.value.as_str()
            && !matches!(id, "react" | "react/jsx-runtime")
        {
            if !seen.insert(id) {
                reads.members.remove(id);
                continue;
            }
            let [ImportSpecifier::Namespace(ns)] = i.specifiers.as_slice() else {
                continue;
            };
            reads.bindings.insert(ns.local.sym.to_string(), id.into());
            reads.members.entry(id.into()).or_default();
        }
    }
    if !reads.members.is_empty() {
        module.visit_with(&mut reads);
        reads.members.retain(|_, v| !v.is_empty());
    }
    reads.members
}

pub(crate) fn narrow(unit: &mut Unit, source: &str) -> Imports {
    let mut calls = Imports::new();
    if !unit.imports.values().any(|keys| keys.contains("*")) {
        return calls;
    }
    for (id, names) in members(source) {
        if let Some(keys) = unit.imports.get_mut(&id)
            && keys.remove("*")
        {
            // Keep even empty sets. A named import must not reuse a
            // namespace read, which permits an absent export.
            let methods = calls.entry(id).or_default();
            for (name, access) in names {
                if access == Access::Call {
                    methods.insert(name.clone());
                }
                keys.insert(name);
            }
        }
    }
    calls
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn namespace_escapes_require_all_exports() {
        let base =
            "import * as data from './data'; import * as lib from './lib';lib.open;data.first;";
        for expr in [
            "fn(data)",
            "delete data.first",
            "data.first=4",
            "data.first++",
            "for(data.first of list){}",
            "data[key]",
            "const rest={...data}",
            "const copy=data",
            "const v=<data/>",
            "data.method();const value=data.method",
            "data.method(change())",
            "data.method({...options})",
            "data.method(import.meta.env[change()])",
            "(data.method as any)()",
            "data.method?.()",
            "data.tag`x`",
            "import * as alias from './data'; fn(alias)",
        ] {
            let names = members(&format!("{base}{expr}"));
            assert!(!names.contains_key("./data"), "{expr}");
            assert!(names["./lib"].contains_key("open"));
        }
        let names = members(&format!(
            "{base}const v=<data.Cell>{{data.first}}</data.Cell>"
        ));
        assert_eq!(names["./data"].len(), 2);
        let names = members(&format!(
            "{base}data.setup({{mode:import.meta.env.MODE as string}})"
        ));
        assert!(names["./data"]["setup"] == Access::Call);
        assert!(names["./data"]["first"] == Access::Read);
    }
}
