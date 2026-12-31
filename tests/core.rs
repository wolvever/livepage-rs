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
    // Vite prefers .js over .ts, and .ts over .tsx.
    let lower = apply(
        2,
        serde_json::json!({"n.tsx":"export default 3"}),
        Some(&edited),
    )?;
    assert_eq!(lower.links["App.tsx"]["./n"], "n.ts");
    let shadow = apply(
        3,
        serde_json::json!({"n.js":"export default 4"}),
        Some(&lower),
    )?;
    assert_eq!(shadow.links["App.tsx"]["./n"], "n.js");
    assert!(!shadow.modules.contains_key("n.ts"));
    let changed = apply(
        4,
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

#[test]
fn template_text_edits_match_full_transforms() -> anyhow::Result<()> {
    use livepage_rs::Graph;
    let mut graph = Graph::new("App.tsx".into());
    let source = r#"export default () => <main>🌏<b>First</b><i>
      First
    </i><u>First</u></main>"#;
    let change = |base, text: &str| -> anyhow::Result<Edit> {
        Ok(serde_json::from_value(
            serde_json::json!({"base":base,"changes":{"App.tsx":text}}),
        )?)
    };
    graph.apply(&change(0, source)?)?;
    let view = graph.render(|_, _| anyhow::bail!("unexpected SFC"))?;
    let old = &view.modules["App.tsx"];
    graph.freeze()?;
    for label in [
        "New title",
        "不同的文字",
        "First Edited",
        "<em>inline</em>",
        "{42}",
        "&amp;",
        "",
        "next\nline",
        "we're \"here\"",
    ] {
        let mut copy = graph.clone();
        let edited = source.replace("      First", &format!("      {label}"));
        copy.apply(&change(1, &edited)?)?;
        let result = copy.render_next(Some((&view, 1)), |_, _| anyhow::bail!("unexpected SFC"))?;
        let unit = &result.modules["App.tsx"];
        let fresh = compile("App.tsx", &edited)?;
        assert_eq!(unit.code, fresh.code, "{label}");
        assert_eq!(unit.shape, fresh.shape);
        assert_eq!(unit.candidates, fresh.candidates);
        if label == "New title" {
            assert!(std::sync::Arc::ptr_eq(&unit.tokens, &old.tokens));
        }
    }
    Ok(())
}

#[test]
fn streaming_comments_keep_the_preview_until_code_changes() -> anyhow::Result<()> {
    let mut graph = livepage_rs::Graph::new("App.tsx".into());
    graph.apply(&serde_json::from_value(serde_json::json!({
        "base":0,"changes":{"App.tsx":"export default () => <p>Hello</p>"}
    }))?)?;
    let initial = graph.render(|_, _| unreachable!())?;
    graph.freeze()?;
    let append = |graph: &mut livepage_rs::Graph, text: &str, tail: &str| {
        graph.apply(&serde_json::from_value(serde_json::json!({
            "base":graph.draft.revision,"changes":{"App.tsx":{"append":text,"tail":tail}}
        }))?)?;
        graph.render(|_, _| unreachable!())
    };
    for (text, tail) in [("  ", ""), ("\n// note", ""), ("\n/* more", " */")] {
        let view = append(&mut graph, text, tail)?;
        assert!(view.delta(Some(&initial)).is_empty());
    }
    assert!(graph.draft.is_open());
    let code = append(&mut graph, " */\nexport const x=1;", "")?;
    assert!(code.modules["App.tsx"].code.contains("x"));
    assert_eq!(code.delta(Some(&initial)).len(), 1);
    let more = append(&mut graph, "\n/*ok*/ export const value=2;", "")?;
    assert!(more.modules["App.tsx"].code.contains("value"));
    assert!(append(&mut graph, "\n/*unfinished", "").is_err());
    Ok(())
}

#[test]
fn literal_child_expressions_are_not_class_names() -> anyhow::Result<()> {
    let tokens = |source| compile("App.tsx", source).map(|u| u.candidates);
    let plain = tokens("const page=<h1>Title</h1>")?;
    assert_eq!(plain, tokens("const page=<h1>{'New title'}</h1>")?);
    assert_ne!(
        plain,
        tokens("const page=<h1 className={'flex'}>Title</h1>")?
    );
    assert_ne!(plain, tokens("const page=<Widget>{'flex'}</Widget>")?);
    Ok(())
}

#[test]
fn cached_sources_keep_their_allocations_and_draft_limits() -> anyhow::Result<()> {
    use std::sync::Arc;
    let source = Arc::new("export default 42".to_owned());
    let load = |name: &str, text| Draft::from_sources([(name.to_owned(), text)].into());
    let mut draft = load("main.ts", Arc::clone(&source))?;
    assert_eq!(draft.revision, 0);
    assert!(Arc::ptr_eq(&source, &draft.shared_text("main.ts").unwrap()));
    assert!(load("../main.ts", Arc::clone(&source)).is_err());
    assert!(load("main.ts", Arc::new("x".repeat(livepage_rs::MAX_BYTES + 1))).is_err());
    assert!(
        Draft::from_sources(
            (0..=livepage_rs::MAX_FILES)
                .map(|i| (format!("{i}.ts"), Arc::clone(&source)))
                .collect()
        )
        .is_err()
    );
    draft.apply(&serde_json::from_str(
        r#"{"base":0,"changes":{"main.ts":{"append":"!"}}}"#,
    )?)?;
    assert_eq!(source.as_str(), "export default 42");
    assert_eq!(draft.text("main.ts").unwrap(), "export default 42!");
    Ok(())
}

#[test]
fn shared_sources_can_exceed_the_single_file_limit() -> anyhow::Result<()> {
    use std::sync::Arc;
    let unit = Arc::new(" ".repeat(livepage_rs::MAX_BYTES));
    let inputs = |n| {
        (0..n)
            .map(|i| (format!("src/{i}.tsx"), Arc::clone(&unit)))
            .collect()
    };
    let mut draft = Draft::from_sources(inputs(2))?;
    assert!(
        draft
            .apply(&livepage_rs::Edit {
                base: 0,
                changes: [(
                    "src/0.tsx".to_owned(),
                    Some(livepage_rs::Change::Append {
                        append: "x".to_owned(),
                        tail: String::new()
                    })
                )]
                .into()
            })
            .is_err()
    );
    assert_eq!(draft.revision, 0);
    assert!(Draft::from_sources(inputs(5)).is_err());
    Ok(())
}
