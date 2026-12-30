// Only the worker that accepted a full checkout can apply later changes.
// Its index shares the project's source bytes and dies with the process.
use crate::project::Site;
use serde_json::Value;
use std::{
    process::Child,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

// The caller can block on a full pipe in either direction. Keep the Child
// handle on a separate thread so a stalled hook cannot hold the build lock.
pub(super) fn bounded<T>(
    child: &mut Child,
    timeout: Duration,
    request: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    thread::scope(|scope| {
        let (done, wait) = mpsc::channel::<()>();
        let supervisor = scope.spawn(move || {
            if wait.recv_timeout(timeout) == Err(mpsc::RecvTimeoutError::Timeout) {
                child.kill()?;
                child.wait()?;
                anyhow::bail!("background build timed out");
            }
            Ok::<_, anyhow::Error>(())
        });
        let reply = request();
        drop(done);
        supervisor
            .join()
            .map_err(|_| anyhow::anyhow!("build supervisor stopped"))??;
        reply
    })
}

// A project can leave timers running after stdin closes. Give the worker
// time to clean its private tree, then release the compiler reservation.
pub(super) fn retire(child: &mut Child) -> anyhow::Result<()> {
    for _ in 0..20 {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(10));
    }
    child.kill()?;
    child.wait()?;
    Ok(())
}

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
    let mut additions = next.len().checked_sub(previous.len())?;
    let mut edits = Site::new();
    if additions != 0 {
        // Allow a new local helper and its importer in one delta. Deletions
        // and configuration changes must force a clean snapshot.
        for (name, new) in next {
            if let Some(old) = previous.get(name) {
                if Arc::ptr_eq(old, new) || old == new {
                    continue;
                }
            } else {
                additions = additions.checked_sub(1)?;
                if !name.starts_with("src/")
                    || !matches!(
                        name.rsplit_once('.'),
                        Some((_, "ts" | "tsx" | "js" | "jsx"))
                    )
                    || name.ends_with(".d.ts")
                {
                    return None;
                }
            }
            edits.insert(name.clone(), Arc::clone(new));
        }
        return Some(edits);
    }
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
    #[cfg(unix)]
    fn stalled_background_worker_cannot_block_exports() -> anyhow::Result<()> {
        use std::{
            io::Read,
            process::{Command, Stdio},
        };
        let mut child = Command::new("sleep")
            .arg("10")
            .stdout(Stdio::piped())
            .spawn()?;
        let mut pipe = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("missing pipe"))?;
        let result = bounded(&mut child, Duration::from_millis(20), move || {
            pipe.read_to_end(&mut Vec::new())?;
            Ok(())
        });
        assert!(result.is_err_and(|e| e.to_string().contains("timed out")));
        Ok(())
    }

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
        files.insert("src/new.ts".into(), Arc::new("export const n=1".into()));
        let data: Value = serde_json::from_slice(&build.encode(&options, &files)?)?;
        assert_eq!(data["incremental"], true);
        assert_eq!(
            data["vite"],
            json!({"src/app.ts":"b","src/new.ts":"export const n=1"})
        );
        files.insert(
            "vite.config.ts".into(),
            Arc::new("export default {}".into()),
        );
        full(&build, &options, &files)?;
        files.remove("vite.config.ts");
        files.remove("src/new.ts");
        files.remove("src/app.ts");
        full(&build, &options, &files)?;
        files.insert("src/other.ts".into(), Arc::new(String::new()));
        full(&build, &options, &files)?;
        Ok(())
    }
}
