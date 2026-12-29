// Only the worker that accepted a full checkout can apply later changes.
// Its index shares the project's source bytes and dies with the process.
use crate::project::Site;
use serde_json::Value;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Build {
    previous: Option<(Value, Site)>,
}

#[derive(serde::Serialize)]
struct Request<'a> {
    #[serde(flatten)]
    options: &'a Value,
    vite: &'a Site,
    binary: Vec<&'a str>,
    incremental: bool,
}

impl Build {
    pub(super) fn remember(&mut self, options: Value, files: Option<Site>) {
        self.previous = files.map(|files| (options, files));
    }

    pub(super) fn encode(&self, options: &Value, files: &Site) -> serde_json::Result<Vec<u8>> {
        let edits = self
            .previous
            .as_ref()
            .filter(|(prior, _)| prior == options)
            .and_then(|(_, prior)| changes(prior, files));
        let vite = edits.as_ref().unwrap_or(files);
        let binary = vite
            .keys()
            .filter(|p| crate::assets::mime(p).is_some())
            .map(String::as_str)
            .collect();
        let bytes = serde_json::to_vec(&Request {
            options,
            vite,
            binary,
            incremental: edits.is_some(),
        })?;
        if std::env::var_os("LIVEPAGE_PROFILE").is_some_and(|v| v == "1") {
            eprintln!(
                "livepage vite-transfer files={} bytes={}",
                vite.len(),
                bytes.len()
            );
        }
        Ok(bytes)
    }
}

fn changes(previous: &Site, next: &Site) -> Option<Site> {
    if previous.len() != next.len() {
        return None;
    }
    let mut edits = Site::new();
    for ((name, old), (path, new)) in previous.iter().zip(next) {
        if name != path {
            return None;
        }
        if !Arc::ptr_eq(old, new) && old != new {
            edits.insert(name.clone(), Arc::clone(new));
        }
    }
    Some(edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_matching_builds_send_changed_files() -> anyhow::Result<()> {
        let mut build = Build::default();
        let mut files = Site::from([
            ("src/app.ts".into(), Arc::new("a".into())),
            ("public/photo.png".into(), Arc::new("x".repeat(100_000))),
        ]);
        let options = json!({"owner":"one","base":"./"});
        let full = |b: &Build, o: &Value, f: &Site| -> anyhow::Result<()> {
            let data: Value = serde_json::from_slice(&b.encode(o, f)?)?;
            assert_eq!(data["incremental"], false);
            assert_eq!(data["binary"], json!(["public/photo.png"]));
            assert_eq!(data["vite"], json!(f));
            Ok(())
        };
        full(&build, &options, &files)?;
        build.remember(options.clone(), Some(files.clone()));
        files.insert("src/app.ts".into(), Arc::new("b".into()));
        let bytes = build.encode(&options, &files)?;
        assert!(bytes.len() < 200);
        let data: Value = serde_json::from_slice(&bytes)?;
        assert_eq!(data["incremental"], true);
        assert_eq!(data["vite"], json!({"src/app.ts":"b"}));
        assert_eq!(data["binary"], json!([]));
        full(&build, &json!({"owner":"two","base":"./"}), &files)?;
        full(&build, &json!({"owner":"one","base":"/cdn/"}), &files)?;
        files.remove("src/app.ts");
        full(&build, &options, &files)?;
        files.insert("src/other.ts".into(), Arc::new(String::new()));
        full(&build, &options, &files)?;
        Ok(())
    }
}
