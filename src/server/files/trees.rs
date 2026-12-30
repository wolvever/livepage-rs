// A directory notification can be the only event for a whole tree. Reconcile
// it on the consumer, never in notify's callback (which can precede watch setup).
use super::{App, Batch, Paths, Watch};
use notify::{RecursiveMode, Watcher};
use std::{path::Path, sync::Weak};

pub(super) fn subscribe(watch: &Watch, dir: &Path) -> anyhow::Result<()> {
    watch
        .observer
        .lock()
        .map_err(|_| anyhow::anyhow!("watcher unavailable"))?
        .watch(dir, RecursiveMode::Recursive)?;
    Ok(())
}

fn source(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .is_some_and(|p| {
            livepage_rs::valid_path(p)
                && !p.contains('@')
                && p != "public"
                && crate::inputs::source_tree(p)
        })
}

fn collect(
    root: &Path,
    dir: &Path,
    scope: Scope,
    outputs: &mut crate::volume::Checkout,
    batch: &mut Batch,
) {
    if outputs.is_output(root, dir) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for item in entries.flatten() {
        if batch.paths.len() >= livepage_rs::MAX_FILES {
            break;
        }
        let path = item.path();
        let Ok(kind) = item.file_type() else { continue };
        if kind.is_dir() && source(root, &path) {
            collect(root, &path, scope, outputs, batch);
        } else if kind.is_file()
            && path
                .strip_prefix(root)
                .ok()
                .and_then(Path::to_str)
                .is_some_and(|name| {
                    livepage_rs::valid_name(name)
                        && !name.ends_with(".d.ts")
                        && !crate::inputs::project_file(name)
                        && (!matches!(scope, Scope::SrcAndTasks)
                            || !name.starts_with("tasks/")
                            || crate::assets::document(name))
                })
        {
            batch.observed(path);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Scope {
    Project,
    SrcAndTasks,
}

impl Batch {
    pub(super) fn expand(&mut self, app: &Weak<App>, root: &Path, scope: Scope, watch: &Watch) {
        let scoped = matches!(scope, Scope::SrcAndTasks);
        if self.folders.is_empty() && !self.rescan {
            return;
        }
        let mut folders = std::mem::take(&mut self.folders);
        if std::mem::take(&mut self.rescan) {
            if scoped {
                folders.extend([root.join("src"), root.join("tasks")]);
            } else {
                folders.insert(root.to_owned());
            }
        }
        let mut previous = Paths::new();
        let mut outputs = crate::volume::Checkout::default();
        for dir in folders {
            let Ok(relative) = dir.strip_prefix(root) else {
                continue;
            };
            if (dir != root && !source(root, &dir))
                || (scoped && !relative.starts_with("src") && !relative.starts_with("tasks"))
                || dir.ancestors().skip(1).any(|p| previous.contains(p))
            {
                continue;
            }
            match dir.symlink_metadata() {
                Ok(meta) if meta.is_dir() => {
                    if dir.canonicalize().as_deref().ok() != Some(&dir) {
                        continue;
                    }
                    // Linux installs recursive watches *after* the create callback.
                    // Wait for the event loop, including nested watches, before reading.
                    // macOS already observes descendants of each subscribed root.
                    if (cfg!(target_os = "linux")
                        || !cfg!(target_os = "macos") && scoped && relative == Path::new("tasks"))
                        && let Err(e) = subscribe(watch, &dir)
                    {
                        eprintln!("watch: {e}");
                    }
                    collect(root, &dir, scope, &mut outputs, self);
                }
                Ok(meta) if meta.is_file() => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) => {}
                _ => continue,
            }
            previous.insert(dir);
        }
        // A move can replace or remove a subtree without individual removals.
        // Sparse checkouts only own files that have been materialized.
        if !previous.is_empty()
            && let Some(app) = app.upgrade()
            && let Ok(w) = app.project.lock()
        {
            for dir in previous {
                let Ok(relative) = dir.strip_prefix(root) else {
                    continue;
                };
                let prefix = if relative.as_os_str().is_empty() {
                    String::new()
                } else {
                    format!("{}/", relative.display())
                };
                if w.pool {
                    for name in w
                        .tracked
                        .range(prefix.clone()..)
                        .take_while(|name| name.starts_with(&prefix))
                    {
                        self.observed(root.join(name));
                    }
                } else {
                    for name in w.project.graph.draft.under(&prefix) {
                        self.observed(root.join(name));
                    }
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::server::files::{Notice, Observer};
    use std::{
        fs,
        os::unix::fs::symlink,
        sync::{Arc, Mutex, mpsc},
    };

    #[test]
    fn directory_only_and_overflow_notices_respect_the_watch_scope() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let folder = root.join("src/lib");
        for path in [
            "src/lib/nested",
            "src/lib/node_modules",
            "src/lib/.private",
            "src/other",
            "tasks",
            "outside",
        ] {
            fs::create_dir_all(root.join(path))?;
        }
        for path in [
            "src/lib/nested/data.json",
            "src/lib/helper.ts",
            "src/lib/node_modules/no.ts",
            "src/lib/.private/no.ts",
            "src/other/app.vue",
            "tasks/demo.html",
            "tasks/ignore.ts",
            "src/lib/foo.d.ts",
            "outside/no.ts",
        ] {
            fs::write(root.join(path), "hello")?;
        }
        symlink(root.join("outside"), folder.join("link"))?;
        let observer = notify::recommended_watcher(|_| {})?;
        let watch = Arc::new(Observer {
            observer: Mutex::new(observer),
            tx: mpsc::channel().0,
        });
        let mut batch = Batch::default();
        batch.add(Notice::After(folder.join("helper.ts"), "stale".to_owned()));
        batch.add(Notice::Folders(vec![
            folder.clone(),
            folder.join("nested"),
            root.join("outside"),
        ]));
        batch.expand(&Weak::new(), &root, Scope::SrcAndTasks, &watch);
        let mut expected = Paths::from([folder.join("nested/data.json"), folder.join("helper.ts")]);
        assert_eq!(batch.paths, expected);
        assert!(batch.expected.is_empty());
        let mut batch = Batch::default();
        batch.add(Notice::Rescan);
        batch.expand(&Weak::new(), &root, Scope::SrcAndTasks, &watch);
        expected.extend([root.join("src/other/app.vue"), root.join("tasks/demo.html")]);
        assert_eq!(batch.paths, expected);
        Ok(())
    }
}
