// A shared table of real Tailwind output. An unknown candidate always goes back to Tailwind.
use livepage_rs::Snapshot;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Serialize, Deserialize)]
pub struct Index {
    #[serde(skip_serializing, default)]
    pub css: Arc<String>,
    rules: Vec<(String, usize, String)>,
    #[serde(default)]
    numbers: bool,
}

pub struct Prepared {
    pub index: Arc<Index>,
    source: Arc<String>,
    known: BTreeSet<String>,
}

fn tokens(view: &Snapshot) -> impl Iterator<Item = &str> {
    view.modules
        .values()
        .flat_map(|unit| unit.tokens.split_whitespace())
}

impl Prepared {
    pub fn new(index: Arc<Index>, view: &Snapshot) -> Self {
        Self {
            index,
            source: Arc::clone(&view.css),
            known: tokens(view).map(str::to_owned).collect(),
        }
    }

    pub fn apply(&self, view: &Snapshot) -> Option<Arc<String>> {
        if view.css != self.source || self.index.rules.is_empty() {
            return None;
        }
        let mut added: BTreeSet<_> = tokens(view)
            .filter(|t| !(self.index.numbers && t.bytes().all(|c| c.is_ascii_digit())))
            .filter(|t| !self.known.contains(*t))
            .collect();
        if added.is_empty() {
            return Some(Arc::clone(&self.index.css));
        }
        let base = &self.index.css;
        let mut output = String::with_capacity(base.len() + 512);
        let mut last = 0;
        for (name, offset, rule) in &self.index.rules {
            if let Some(prefix) = name.strip_suffix("987654px]") {
                let matches: Vec<_> = added
                    .iter()
                    .copied()
                    .filter_map(|key| {
                        let value = key.strip_prefix(prefix)?.strip_suffix("px]")?;
                        (!value.is_empty()
                            && value.len() <= 6
                            && value.bytes().all(|b| b.is_ascii_digit()))
                        .then_some((key, value))
                    })
                    .collect();
                for (key, value) in matches {
                    output.push_str(base.get(last..*offset)?);
                    last = *offset;
                    output.push_str(&rule.replace("987654", value));
                    added.remove(key);
                }
            } else if added.remove(name.as_str()) {
                output.push_str(base.get(last..*offset)?);
                last = *offset;
                output.push_str(rule);
            }
        }
        if !added.is_empty() {
            return None;
        }
        output.push_str(base.get(last..)?);
        Some(Arc::new(output))
    }
}
