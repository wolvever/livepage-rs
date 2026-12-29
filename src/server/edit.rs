// The inline, exact UTF-8 subset of Tool Worker's fs.edit.
use anyhow::{Result, ensure};
use livepage_rs::{Change, Draft, Edit, MAX_BYTES, valid_name};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    fmt,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hunk {
    old: String,
    new: String,
    #[serde(default)]
    replace_all: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    path: String,
    edits: Vec<Hunk>,
    #[serde(default)]
    if_sha256: String,
    base: Option<u64>,
}

#[derive(PartialEq)]
pub(super) enum Mode {
    Source,
    Watcher,
    Save,
    Draft,
    DryRun,
}

impl Mode {
    pub fn take(input: &mut Value) -> Result<Self> {
        let fields = input
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("expected edit object"))?;
        let mut flag = |key: &str| -> Result<bool> {
            match fields.remove(key) {
                None => Ok(false),
                Some(Value::Bool(value)) => Ok(value),
                _ => anyhow::bail!("{key} must be a boolean"),
            }
        };
        Ok(match (flag("dryRun")?, flag("draft")?) {
            (true, _) => Self::DryRun,
            (_, true) => Self::Draft,
            _ => Self::Save,
        })
    }
}

#[derive(Debug)]
pub(super) struct Conflict(pub &'static str, pub String, pub Value);

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.1.fmt(f)
    }
}
impl std::error::Error for Conflict {}

impl Request {
    pub fn parse(mut input: Value) -> Result<(Self, Mode)> {
        let mode = Mode::take(&mut input)?;
        let fields = input
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("expected edit object"))?;
        if let Some(mode) = fields.remove("match_mode") {
            ensure!(mode == "exact", "only match_mode=exact is supported");
        }
        ensure!(
            !fields.get("base").is_some_and(Value::is_null),
            "invalid base revision"
        );
        if !fields.contains_key("edits") {
            let hunk = ["old", "new", "replace_all"]
                .into_iter()
                .filter_map(|key| fields.remove_entry(key))
                .collect();
            fields.insert("edits".into(), Value::Array(vec![Value::Object(hunk)]));
        }
        let guarded = fields.contains_key("if_sha256");
        let req: Self = serde_json::from_value(input)?;
        ensure!(valid_name(&req.path), "invalid source path");
        ensure!(
            (1..=100).contains(&req.edits.len()),
            "expected 1 to 100 edits"
        );
        for h in &req.edits {
            ensure!(!h.old.is_empty(), "old must be nonempty");
            ensure!(
                !h.old.contains('\0') && !h.new.contains('\0'),
                "NUL in edit"
            );
        }
        let hash = &req.if_sha256;
        ensure!(
            !guarded || (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())),
            "if_sha256 must be 64 hexadecimal digits"
        );
        Ok((req, mode))
    }

    pub fn prepare(&self, draft: &Draft) -> Result<(Edit, Value)> {
        let base = draft.revision;
        ensure!(self.base.is_none_or(|rev| rev == base), "revision conflict");
        let path = &self.path;
        let text = draft
            .text(path)
            .ok_or_else(|| anyhow::anyhow!("unknown source file: {path}"))?;
        // A streaming tail is provisional syntax. Never turn it into saved source.
        ensure!(
            matches!(text, Cow::Borrowed(_)),
            "finish the open tail in {path} first"
        );
        if !self.if_sha256.is_empty() {
            let hash = draft
                .sha256(path)
                .ok_or_else(|| anyhow::anyhow!("unknown source file"))?;
            if !self.if_sha256.eq_ignore_ascii_case(hash) {
                return Err(Conflict(
                    "sha_mismatch",
                    format!("file changed: {path}"),
                    json!({
                        "actual_sha256":hash,"expected_sha256":self.if_sha256.to_ascii_lowercase()
                    }),
                )
                .into());
            }
        }
        let (updated, count) = self.replace(&text)?;
        let meta = json!({"path":path,"size":updated.len(),"sha256":crate::project::sha256(&updated),
            "edits_applied":self.edits.len(),"replacements":count});
        let changes = BTreeMap::from([(path.clone(), Some(Change::Set(updated)))]);
        Ok((Edit { base, changes }, meta))
    }

    fn replace(&self, text: &str) -> Result<(String, usize)> {
        // Match every hunk against the same input. Keep one cursor per hunk
        // even when replace_all matches millions of single-byte strings.
        let mut cursors = Vec::with_capacity(self.edits.len());
        let mut queue = BinaryHeap::new();
        for (i, h) in self.edits.iter().enumerate() {
            let mut matches = text.match_indices(&h.old);
            let Some((start, _)) = matches.next() else {
                return Err(Conflict(
                    "no_match",
                    format!("no match in {}", self.path),
                    json!({"edit_index":i,"matches":0}),
                )
                .into());
            };
            if !h.replace_all && matches.next().is_some() {
                let n = 2 + matches.count();
                return Err(Conflict(
                    "ambiguous_match",
                    format!(
                        "{n} matches in {}. Supply unique text or replace_all",
                        self.path
                    ),
                    json!({"edit_index":i,"matches":n}),
                )
                .into());
            }
            cursors.push(matches);
            queue.push(Reverse((start, i)));
        }
        let mut out = String::with_capacity(text.len());
        let mut end = 0;
        let mut previous = 0;
        let mut count = 0;
        while let Some(Reverse((start, i))) = queue.pop() {
            let h = &self.edits[i];
            if start < end {
                return Err(Conflict(
                    "edit_overlap",
                    format!("edits[{previous}] and edits[{i}] overlap in {}", self.path),
                    json!({"edit_a":previous.min(i),"edit_b":previous.max(i)}),
                )
                .into());
            }
            ensure!(
                out.len() + start - end + h.new.len() <= MAX_BYTES,
                "draft limit exceeded"
            );
            out.push_str(&text[end..start]);
            out.push_str(&h.new);
            end = start + h.old.len();
            previous = i;
            count += 1;
            if let Some((next, _)) = cursors[i].next() {
                queue.push(Reverse((next, i)));
            }
        }
        ensure!(
            out.len() + text.len() - end <= MAX_BYTES,
            "draft limit exceeded"
        );
        out.push_str(&text[end..]);
        Ok((out, count))
    }
}
