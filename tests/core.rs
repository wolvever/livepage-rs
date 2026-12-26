use livepage_rs::{Draft, Edit, compile};

#[test]
fn compiles_types_and_jsx_but_discards_type_imports() -> anyhow::Result<()> {
    let unit = compile(
        "App.tsx",
        "import type {T} from 'unused'; import {x} from './x'; const n:number=1; export default () => <b>{x+n}</b>",
    )?;
    assert!(unit.imports.contains_key("./x"));
    assert!(!unit.imports.contains_key("unused"));
    assert!(unit.imports.contains_key("react/jsx-runtime"));
    assert!(unit.code.contains("require("));
    assert!(compile("App.tsx", "export default () => <div>").is_err());
    Ok(())
}

#[test]
fn drafts_are_atomic_and_closers_are_ephemeral() -> anyhow::Result<()> {
    let mut draft = Draft::default();
    let first: Edit =
        serde_json::from_str(r#"{"base":0,"changes":{"App.tsx":{"append":"<b>","tail":"</b>"}}}"#)?;
    draft.apply(&first)?;
    assert!(draft.apply(&first).is_err());
    assert_eq!(draft.text("App.tsx").as_deref(), Some("<b></b>"));
    let invalid =
        serde_json::from_str(r#"{"base":1,"changes":{"App.tsx":"bad","../x.ts":"escape"}}"#)?;
    assert!(draft.apply(&invalid).is_err());
    let next = serde_json::from_str(r#"{"base":1,"changes":{"App.tsx":{"append":"ok</b>"}}}"#)?;
    draft.apply(&next)?;
    assert_eq!(draft.text("App.tsx").as_deref(), Some("<b>ok</b>"));
    assert!(!draft.is_open());
    Ok(())
}

#[test]
fn incremental_resolution() -> anyhow::Result<()> {
    let mut graph = livepage_rs::Graph::new("src/main.ts".into());
    let edit = serde_json::from_str(
        r#"{"base":0,"changes":{"src/main.ts":"import {x} from '@/lib'; export default () => x + import.meta.env.VITE_X", "src/lib/index.ts":"export const x=1"}}"#,
    )?;
    graph.apply(&edit)?;
    let first = graph.render(|_, _| unreachable!())?;
    assert!(first.modules["src/main.ts"].code.contains("__env.VITE_X"));
    graph.apply(&serde_json::from_str(
        r#"{"base":1,"changes":{"src/lib/index.ts":null}}"#,
    )?)?;
    assert!(graph.render(|_, _| unreachable!()).is_err());
    graph.apply(&serde_json::from_str(
        r#"{"base":2,"changes":{"src/lib/index.ts":"export const x=2"}}"#,
    )?)?;
    let second = graph.render(|_, _| unreachable!())?;
    let diff = second.delta(Some(&first));
    assert_eq!(diff.len(), 1);
    assert!(diff.contains_key("src/lib/index.ts"));
    Ok(())
}

#[test]
fn only_jsx_text_edits_keep_the_component_shape() -> anyhow::Result<()> {
    let key = |s| compile("App.tsx", s).map(|unit| unit.shape);
    let a = key("export default function App(){return <b>hello</b>}")?;
    assert_eq!(
        a,
        key("export default function App(){return <b>世 界</b>}")?
    );
    assert_ne!(
        a,
        key("export default function App(){useEffect(foo);return <b>hello</b>}")?
    );
    Ok(())
}

#[test]
fn frozen_graph_shares_sources_and_units_but_not_edits() -> anyhow::Result<()> {
    use std::sync::Arc;
    let mut graph = livepage_rs::Graph::new("main.ts".into());
    graph.apply(&serde_json::from_str(
        r#"{"base":0,"changes":{"main.ts":"import './item';","item.ts":"export const x=1;"}}"#,
    )?)?;
    let initial = graph.render(|_, _| unreachable!())?;
    graph.freeze()?;
    let mut other = graph.clone();
    let view = other.render(|_, _| unreachable!())?;
    let original = graph.draft.shared_text("item.ts").unwrap();
    assert!(Arc::ptr_eq(
        &original,
        &other.draft.shared_text("item.ts").unwrap()
    ));
    assert!(Arc::ptr_eq(
        &initial.modules["item.ts"],
        &view.modules["item.ts"]
    ));
    assert_eq!(
        graph.draft.text("item.ts").unwrap().as_ptr(),
        other.draft.text("item.ts").unwrap().as_ptr()
    );
    other.apply(&serde_json::from_str(
        r#"{"base":1,"changes":{"item.ts":{"append":"export const y=","tail":"2;"}}}"#,
    )?)?;
    assert!(other.draft.is_open());
    assert_eq!(original.as_str(), "export const x=1;");
    assert_eq!(
        other.draft.shared_text("item.ts").unwrap().as_str(),
        "export const x=1;export const y=2;"
    );
    let edited = other.render(|_, _| unreachable!())?;
    assert_eq!(edited.delta(Some(&initial)).len(), 1);
    assert!(edited.modules["item.ts"].code.contains("y"));
    other.apply(&serde_json::from_str(
        r#"{"base":2,"changes":{"item.ts":null}}"#,
    )?)?;
    assert!(other.render(|_, _| unreachable!()).is_err());
    assert_eq!(other.draft.names().collect::<Vec<_>>(), ["main.ts"]);
    other.apply(&serde_json::from_str(
        r#"{"base":3,"changes":{"item.ts":{"append":"export const z=3;"}}}"#,
    )?)?;
    assert_eq!(
        other.draft.text("item.ts").as_deref(),
        Some("export const z=3;")
    );
    assert_eq!(
        graph.draft.text("item.ts").as_deref(),
        Some("export const x=1;")
    );
    assert!(!graph.draft.is_open());
    assert!(
        graph
            .render(|_, _| unreachable!())?
            .delta(Some(&initial))
            .is_empty()
    );
    Ok(())
}

#[test]
fn reuse_resolution_only_for_single_existing_module_with_stable_imports() -> anyhow::Result<()> {
    let mut graph = livepage_rs::Graph::new("App.tsx".into());
    let mut apply = |base, changes: serde_json::Value, prior: Option<&livepage_rs::Snapshot>| {
        graph.apply(&serde_json::from_value(
            serde_json::json!({"base":base,"changes":changes}),
        )?)?;
        graph.render_next(prior.map(|s| (s, base)), |_, _| unreachable!())
    };
    let initial = apply(
        0,
        serde_json::json!({"App.tsx":"import n from './n'; export default ()=><h1>{n}</h1>", "n.ts":"export default 1"}),
        None,
    )?;
    let edited = apply(
        1,
        serde_json::json!({"n.ts":"export default 2"}),
        Some(&initial),
    )?;
    assert!(std::sync::Arc::ptr_eq(&initial.links, &edited.links));
    assert_eq!(edited.delta(Some(&initial)).len(), 1);
    let shadow = apply(
        2,
        serde_json::json!({"n.tsx":"export default 3"}),
        Some(&edited),
    )?;
    assert!(shadow.modules.contains_key("n.tsx"));
    let changed = apply(
        3,
        serde_json::json!({"App.tsx":"export default ()=><h1/>"}),
        Some(&shadow),
    )?;
    assert_eq!(changed.modules.len(), 1);
    Ok(())
}

#[test]
fn source_hash_tracks_edits_tails_and_shared_snapshots() -> anyhow::Result<()> {
    use livepage_rs::{Draft, Edit};
    let mut draft = Draft::default();
    let change = |base, change| -> anyhow::Result<Edit> {
        Ok(serde_json::from_value(
            serde_json::json!({"base":base,"changes":{"a.ts":change}}),
        )?)
    };
    draft.apply(&change(0, serde_json::json!("abc"))?)?;
    let original = draft.clone();
    let first = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(draft.sha256("a.ts"), Some(first));
    draft.apply(&change(1, serde_json::json!({"find":"b","replace":"B"}))?)?;
    let second = draft.sha256("a.ts").map(str::to_owned);
    assert_ne!(second.as_deref(), Some(first));
    draft.apply(&change(2, serde_json::json!({"append":"","tail":";"}))?)?;
    assert_ne!(draft.sha256("a.ts"), second.as_deref());
    draft.apply(&change(3, serde_json::json!({"append":""}))?)?;
    assert_eq!(draft.sha256("a.ts"), second.as_deref());
    draft.apply(&change(4, serde_json::Value::Null)?)?;
    assert_eq!(draft.sha256("a.ts"), None);
    assert_eq!(original.sha256("a.ts"), Some(first));
    Ok(())
}
