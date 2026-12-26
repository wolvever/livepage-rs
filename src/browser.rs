use crate::{Change, Edit, Graph, Imports, Sfc, Snapshot};
use serde_json::json;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
#[derive(Debug)]
pub struct Session {
    graph: Graph,
    previous: Option<Snapshot>,
}

fn error(err: impl ToString) -> JsValue {
    JsValue::from_str(&err.to_string())
}

#[wasm_bindgen]
impl Session {
    #[wasm_bindgen(constructor)]
    pub fn new(entry: String, manifest: &str) -> Result<Self, JsValue> {
        // Match the already rendered modules without parsing their code a second time.
        let mut graph = Graph::new(entry);
        let files: BTreeMap<String, (String, Imports, String)> =
            serde_json::from_str(manifest).map_err(error)?;
        let mut changes = BTreeMap::new();
        for (path, (source, imports, css)) in files {
            changes.insert(path.to_owned(), Some(Change::Set(source)));
            graph.seed(path, imports, css);
        }
        graph
            .draft
            .apply(&Edit { base: 0, changes })
            .map_err(error)?;
        graph.draft.revision = 0;
        let previous = Some(
            graph
                .render(|_, _| anyhow::bail!("missing seed"))
                .map_err(error)?,
        );
        Ok(Self { graph, previous })
    }

    pub fn source(&self, path: &str) -> Option<String> {
        self.graph.draft.text(path).map(|s| s.into_owned())
    }

    // Validation errors do not advance the draft. Compile errors do, so agents can append a fix.
    pub fn edit(&mut self, input: &str, sfc: &js_sys::Function) -> Result<String, JsValue> {
        let edit: Edit = serde_json::from_str(input).map_err(error)?;
        self.graph.apply(&edit).map_err(error)?;
        let revision = self.graph.draft.revision;
        let result = self.graph.render(|path, source| {
            let value = sfc
                .call2(
                    &JsValue::NULL,
                    &JsValue::from_str(path),
                    &JsValue::from_str(source),
                )
                .map_err(|e| anyhow::anyhow!("{path}: {e:?}"))?;
            Ok(serde_json::from_str::<Sfc>(
                &value.as_string().unwrap_or_default(),
            )?)
        });
        let frame = match result {
            Ok(frame) => frame,
            Err(e) => return Ok(json!({"revision":revision,"error":e.to_string()}).to_string()),
        };
        let patch = json!({"revision":revision,"incomplete":self.graph.draft.is_open(), "changes":frame.delta(self.previous.as_ref()),
            "packages":frame.packages, "css":frame.css});
        self.previous = Some(frame);
        Ok(patch.to_string())
    }
}
