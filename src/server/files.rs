// One watcher for every private directory under a pool. The registry owns no sessions.
use super::{App, Shared};
use anyhow::{Result, anyhow};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
    time::Duration,
};
use tempfile::TempDir;

type Paths = BTreeSet<PathBuf>;
type Registry = Arc<Mutex<BTreeMap<PathBuf, Weak<App>>>>;

pub(super) struct Hub {
    registry: Registry,
    _watcher: RecommendedWatcher,
    root: TempDir,
}

fn dispatch(app: &Weak<App>, paths: Paths) {
    // Only an empty replacement waits. On a busy volume a truncate and
    // its write can arrive several frames apart.
    if let Some(handle) = app.upgrade()
        && let Err(e) = handle.refresh(&paths, Some(Duration::from_millis(72)))
    {
        eprintln!("watch: {e}");
    }
}

impl Hub {
    pub fn new(parent: &Path) -> Result<Self> {
        let root = tempfile::Builder::new()
            .prefix("files-")
            .tempdir_in(parent.canonicalize()?)?;
        let registry: Registry = Arc::default();
        let members = Arc::clone(&registry);
        // Use the same bounded worker pool as API edits. A slow compile in one
        // workspace must not delay file notifications in every other workspace.
        let runtime = tokio::runtime::Handle::try_current()?;
        let base = root.path().to_path_buf();
        let watcher = watch(root.path(), Duration::from_millis(2), move |paths| {
            let mut batches = BTreeMap::<PathBuf, Paths>::new();
            for path in paths {
                if let Ok(tail) = path.strip_prefix(&base)
                    && let Some(id) = tail.iter().next()
                {
                    batches.entry(base.join(id)).or_default().insert(path);
                }
            }
            for (dir, batch) in batches {
                let target = {
                    let Ok(mut registry) = members.lock() else {
                        return;
                    };
                    let Some(handle) = registry.get(&dir) else {
                        continue;
                    };
                    if handle.strong_count() == 0 {
                        registry.remove(&dir);
                        continue;
                    }
                    handle.clone()
                };
                runtime.spawn_blocking(move || dispatch(&target, batch));
            }
        })?;
        Ok(Self {
            registry,
            _watcher: watcher,
            root,
        })
    }

    pub fn attach(&self, app: &Shared) -> Result<Arc<TempDir>> {
        let dir = tempfile::tempdir_in(self.root.path())?;
        self.registry
            .lock()
            .map_err(|_| anyhow!("watch registry unavailable"))?
            .insert(dir.path().to_path_buf(), Arc::downgrade(app));
        Ok(Arc::new(dir))
    }
}

pub(super) fn local(app: &Shared, dir: &Path) -> Result<RecommendedWatcher> {
    let weak = Arc::downgrade(app);
    let root = dir
        .parent()
        .filter(|_| app.entry.starts_with("src/") && dir.ends_with("src"));
    let tasks = root.map(|base| base.join("tasks"));
    let mut task_watch = None;
    let mut watcher = watch(dir, Duration::from_millis(1), move |mut paths| {
        // Watch only src and tasks recursively. A shallow parent watch picks
        // up a new tasks folder without traversing the install.
        if let Some(folder) = &tasks
            && paths.contains(folder)
        {
            drop(task_watch.take());
            if folder.is_dir() && !folder.is_symlink() {
                let handle = weak.clone();
                task_watch = watch(folder, Duration::from_millis(1), move |batch| {
                    dispatch(&handle, batch)
                })
                .ok();
            }
            // A rename can introduce a complete tree before the watcher starts.
            if let Some(app) = weak.upgrade()
                && let Some(frame) = app.latest.borrow().as_ref()
            {
                paths.extend(frame.tasks.keys().map(|p| folder.join(p)));
            }
            collect_pages(folder, &mut paths);
        }
        dispatch(&weak, paths)
    })?;
    if let Some(root) = root {
        watcher.watch(root, RecursiveMode::NonRecursive)?;
        let tasks = root.join("tasks");
        if tasks.is_dir() && !tasks.is_symlink() {
            watcher.watch(&tasks, RecursiveMode::Recursive)?;
        }
    }
    Ok(watcher)
}

fn collect_pages(root: &Path, paths: &mut Paths) {
    if root.is_symlink() {
        return;
    }
    let Ok(items) = std::fs::read_dir(root) else {
        return;
    };
    for file in items.flatten() {
        if paths.len() >= livepage_rs::MAX_FILES {
            break;
        }
        let name = file.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with('.') || matches!(name, "node_modules" | "dist" | "target" | "public") {
            continue;
        }
        let Ok(kind) = file.file_type() else { continue };
        if kind.is_dir() {
            collect_pages(&file.path(), paths)
        } else if kind.is_file() && crate::assets::document(name) {
            paths.insert(file.path());
        }
    }
}

fn watch(
    dir: &Path,
    debounce: Duration,
    mut handle: impl FnMut(Paths) + Send + 'static,
) -> Result<RecommendedWatcher> {
    let (tx, rx) = mpsc::channel();
    let mut watcher =
        notify::recommended_watcher(move |result: notify::Result<notify::Event>| match result {
            Ok(mut event) if !event.kind.is_access() => {
                // Do not wake the compiler for SQLite, session and temp files.
                // Preserve directory removals to retire weak registry entries.
                if !event.kind.is_remove() {
                    event.paths.retain(|path| {
                        path.file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|name| name == "tasks" || livepage_rs::valid_name(name))
                    });
                }
                if !event.paths.is_empty()
                    && let Err(e) = tx.send(event.paths)
                {
                    eprintln!("watch: {e}")
                }
            }
            Err(e) => eprintln!("watch: {e}"),
            _ => {}
        })?;
    watcher.watch(dir, RecursiveMode::Recursive)?;
    thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            thread::sleep(debounce);
            handle(first.into_iter().chain(rx.try_iter().flatten()).collect());
        }
    });
    Ok(watcher)
}
