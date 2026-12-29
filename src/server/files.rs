// One watcher for every private directory under a pool. The registry owns no sessions.
use super::{App, Shared};
use anyhow::{Result, anyhow};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

type Paths = BTreeSet<PathBuf>;
type Registry = Arc<Mutex<BTreeMap<PathBuf, Weak<App>>>>;

// Remove the weak entry as the workspace closes. An empty directory may
// receive no events, and a worker may keep the directory alive for longer.
pub(super) struct Registration {
    registry: Registry,
    directory: Arc<TempDir>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(mut members) = self.registry.lock() {
            members.remove(self.directory.path());
        }
    }
}

pub(super) struct Hub {
    registry: Registry,
    _watcher: RecommendedWatcher,
    root: TempDir,
}

fn dispatch(app: &Weak<App>, batch: Batch) {
    // Only an empty replacement waits. On a busy volume a truncate and
    // its write can arrive several frames apart.
    if let Some(handle) = app.upgrade()
        && let Err(e) = handle.refresh(&batch, Some(Duration::from_millis(72)))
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
        let watcher = watch(root.path(), None, move |events| {
            let mut batches = BTreeMap::<PathBuf, Paths>::new();
            for path in events.paths {
                if let Ok(tail) = path.strip_prefix(&base)
                    && let Some(id) = tail.iter().next()
                {
                    batches.entry(base.join(id)).or_default().insert(path);
                }
            }
            for (dir, batch) in batches {
                let target = {
                    let Ok(registry) = members.lock() else {
                        return;
                    };
                    let Some(handle) = registry.get(&dir) else {
                        continue;
                    };
                    handle.clone()
                };
                runtime.spawn_blocking(move || {
                    dispatch(
                        &target,
                        Batch {
                            paths: batch,
                            ..Batch::default()
                        },
                    )
                });
            }
        })?;
        Ok(Self {
            registry,
            _watcher: watcher,
            root,
        })
    }

    pub fn attach(&self, app: &Shared) -> Result<Arc<TempDir>> {
        let dir = Arc::new(tempfile::tempdir_in(self.root.path())?);
        app.registration
            .set(Registration {
                registry: Arc::clone(&self.registry),
                directory: Arc::clone(&dir),
            })
            .map_err(|_| anyhow!("checkout already registered"))?;
        self.registry
            .lock()
            .map_err(|_| anyhow!("watch registry unavailable"))?
            .insert(dir.path().to_path_buf(), Arc::downgrade(app));
        Ok(dir)
    }
}

pub(super) fn local(app: &Shared, dir: &Path) -> Result<RecommendedWatcher> {
    let weak = Arc::downgrade(app);
    let root = dir
        .parent()
        .filter(|_| app.entry.starts_with("src/") && dir.ends_with("src"));
    let tasks = root.map(|base| base.join("tasks"));
    let mut task_watch = None;
    watch(dir, Some(app), move |mut batch| {
        let paths = &mut batch.paths;
        // Watch only src and tasks recursively. A shallow parent watch picks
        // up a new tasks folder without traversing the install.
        if let Some(folder) = &tasks
            && paths.contains(folder)
        {
            drop(task_watch.take());
            if folder.is_dir() && !folder.is_symlink() {
                let handle = weak.clone();
                task_watch = watch(folder, None, move |batch| dispatch(&handle, batch)).ok();
            }
            // A rename can introduce a complete tree before the watcher starts.
            if let Some(app) = weak.upgrade()
                && let Some(frame) = app.latest.borrow().as_ref()
            {
                paths.extend(frame.tasks.keys().map(|p| folder.join(p)));
            }
            collect_pages(folder, paths);
        }
        dispatch(&weak, batch)
    })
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

// New helpers often precede the component importing them. Hold only paths,
// never the workspace lock. A page change or an explicit --after ends the wait.
pub(super) enum Notice {
    Paths(Vec<PathBuf>),
    After(PathBuf, String),
}

#[derive(Default)]
pub(super) struct Batch {
    pub paths: Paths,
    pub expected: BTreeMap<PathBuf, String>,
}

impl Batch {
    fn add(&mut self, notice: Notice) -> bool {
        match notice {
            Notice::Paths(paths) => {
                for path in paths {
                    // A real event takes precedence over a preview hint.
                    self.expected.remove(&path);
                    self.paths.insert(path);
                }
                false
            }
            Notice::After(path, hash) => {
                if self.paths.insert(path.clone()) || self.expected.contains_key(&path) {
                    self.expected.insert(path, hash);
                }
                true
            }
        }
    }
}

fn helpers(app: &Weak<App>, paths: &Paths) -> bool {
    if paths.len() > 8 {
        return false;
    }
    let Some(app) = app.upgrade() else {
        return false;
    };
    let Ok(w) = app.project.lock() else {
        return false;
    };
    w.latest()
        && w.project.prepared_page()
        && w.project
            .frame
            .as_ref()
            .and_then(|f| f.site.as_ref())
            .is_some_and(|site| site.contains_key(crate::prepared::rewrite::INDEX))
        && paths.iter().all(|path| {
            path.strip_prefix(&w.project.root)
                .ok()
                .and_then(|p| p.to_str())
                .is_some_and(|name| {
                    name.starts_with("src/")
                        && matches!(name.rsplit_once('.'), Some((_, "ts" | "js" | "css")))
                        && !w.project.graph.draft.contains(name)
                })
        })
}

fn collect(rx: &mpsc::Receiver<Notice>, local: Option<&Weak<App>>, first: Notice) -> Batch {
    let mut last_new = Instant::now();
    let mut batch = Batch::default();
    let mut flush = batch.add(first);
    let mut count = batch.paths.len();
    // Keep the short coalescing window for ordinary saves and atomic renames.
    thread::sleep(Duration::from_millis(if local.is_some() { 1 } else { 2 }));
    loop {
        for msg in rx.try_iter().take(256) {
            flush |= batch.add(msg);
        }
        if flush || !local.is_some_and(|app| helpers(app, &batch.paths)) {
            break;
        }
        // Only a distinct new helper extends the wait. Repeated filesystem
        // events cannot delay a save indefinitely. helpers() caps this at eight.
        if batch.paths.len() > count {
            count = batch.paths.len();
            last_new = Instant::now();
        }
        let Some(left) = Duration::from_millis(200).checked_sub(last_new.elapsed()) else {
            break;
        };
        let Ok(msg) = rx.recv_timeout(left) else {
            break;
        };
        flush = batch.add(msg);
    }
    batch
}

fn consume(
    rx: mpsc::Receiver<Notice>,
    local: Option<Weak<App>>,
    mut handle: impl FnMut(Batch) + Send + 'static,
) {
    thread::spawn(move || {
        while let Ok(first) = rx.recv() {
            handle(collect(&rx, local.as_ref(), first));
        }
    });
}

#[cfg(test)]
pub(super) fn without_notifications(app: &Shared) {
    let (tx, rx) = mpsc::channel();
    assert!(app.flush.set(tx).is_ok());
    let local = Arc::downgrade(app);
    consume(rx, Some(local.clone()), move |batch| {
        dispatch(&local, batch)
    });
}

// Some inputs (Markdown, JSON, styles, .mts) are valid only below src.
// A basename alone loses that context. refresh validates the full path again.
fn watch_input(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    name == "tasks"
        || livepage_rs::valid_name(name)
        || path
            .ancestors()
            .find(|dir| dir.ends_with("src"))
            .and_then(Path::parent)
            .and_then(|root| path.strip_prefix(root).ok())
            .and_then(Path::to_str)
            .is_some_and(livepage_rs::valid_name)
}

fn watch(
    dir: &Path,
    local: Option<&Shared>,
    handle: impl FnMut(Batch) + Send + 'static,
) -> Result<RecommendedWatcher> {
    let (tx, rx) = mpsc::channel();
    if let Some(app) = local {
        app.flush
            .set(tx.clone())
            .map_err(|_| anyhow!("watcher already registered"))?;
    }
    let weak = local.map(Arc::downgrade);
    let mut watcher =
        notify::recommended_watcher(move |result: notify::Result<notify::Event>| match result {
            Ok(mut event) if !event.kind.is_access() => {
                // Do not wake the compiler for SQLite, session and temp files.
                // Removals can include source files on either side of a rename.
                if !event.kind.is_remove() {
                    event.paths.retain(|path| watch_input(path));
                }
                if !event.paths.is_empty()
                    && let Err(e) = tx.send(Notice::Paths(event.paths))
                {
                    eprintln!("watch: {e}")
                }
            }
            Err(e) => eprintln!("watch: {e}"),
            _ => {}
        })?;
    // Adding paths separately stops and restarts the FSEvents stream each
    // time. Commit the complete watch set before advertising the URL.
    let mut paths = watcher.paths_mut();
    paths.add(dir, RecursiveMode::Recursive)?;
    if local.is_some_and(|app| app.entry.starts_with("src/"))
        && dir.ends_with("src")
        && let Some(root) = dir.parent()
    {
        paths.add(root, RecursiveMode::NonRecursive)?;
        let tasks = root.join("tasks");
        if tasks.is_dir() && !tasks.is_symlink() {
            paths.add(&tasks, RecursiveMode::Recursive)?;
        }
    }
    paths.commit()?;
    consume(rx, weak, handle);
    Ok(watcher)
}

// Open once, refuse symlinks through the entire path and read the handle
// we checked. A transient error must never turn into a deletion.
pub(super) enum Source {
    Ignore,
    Missing,
    Text(String),
}

pub(super) fn read(path: &Path) -> Result<Source> {
    use livepage_rs::MAX_BYTES;
    use std::{
        fs::File,
        io::{ErrorKind, Read},
    };
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let file = {
        use rustix::{
            fs::{Mode, OFlags},
            io::Errno,
        };
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK;
        #[cfg(target_os = "macos")]
        let opened = rustix::fs::open(path, flags | OFlags::NOFOLLOW_ANY, Mode::empty());
        #[cfg(target_os = "linux")]
        let opened = rustix::fs::openat2(
            rustix::fs::CWD,
            path,
            flags,
            Mode::empty(),
            rustix::fs::ResolveFlags::NO_SYMLINKS,
        );
        match opened {
            Ok(fd) => Some(File::from(fd)),
            Err(Errno::NOENT) => return Ok(Source::Missing),
            Err(Errno::LOOP | Errno::NXIO) => return Ok(Source::Ignore),
            // Older kernels and container profiles may not provide openat2.
            Err(Errno::NOSYS | Errno::INVAL | Errno::PERM) => None,
            Err(e) => return Err(e.into()),
        }
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let file: Option<File> = None;
    let file = if let Some(f) = file {
        f
    } else {
        match path.symlink_metadata() {
            Ok(m) if m.is_symlink() => return Ok(Source::Ignore),
            Ok(m) if !m.is_file() => return Ok(Source::Missing),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Source::Missing),
            Err(e) => return Err(e.into()),
        }
        if path.canonicalize()? != path {
            return Ok(Source::Ignore);
        }
        File::open(path)?
    };
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Ok(Source::Missing);
    }
    let limit = u64::try_from(MAX_BYTES)?;
    if meta.len() > limit {
        return Ok(Source::Ignore);
    }
    let mut text = String::with_capacity(usize::try_from(meta.len())?);
    file.take(limit + 1).read_to_string(&mut text)?;
    Ok(if text.len() > MAX_BYTES {
        Source::Ignore
    } else {
        Source::Text(text)
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn closing_a_checkout_retires_its_registration_without_any_file_event() -> Result<()> {
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let _guard = runtime.enter();
        let root = tempfile::tempdir()?;
        let dir = root.path().canonicalize()?;
        std::fs::write(dir.join("index.html"), "App")?;
        let project = super::super::Project::open(dir.clone(), "index.html".into())?;
        let (workspace, error) = super::super::local(project, crate::store::Storage::Local, None)?;
        let app = App::new(workspace, "127.0.0.1:1234".into(), "test", None, error)?;
        let hub = Hub::new(&dir)?;
        let dir = hub.attach(&app)?;
        drop(app);
        // A worker can still hold the directory open. The watcher cannot
        // depend on the operating system sending a removal notification.
        assert!(dir.path().exists());
        assert!(
            hub.registry
                .lock()
                .map_err(|_| anyhow!("registry"))?
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn watch_src_only_files_without_waking_for_session_data() {
        for file in [
            "src/data.json",
            "src/docs/en/note.md",
            "src/base.scss",
            "src/price.mts",
            "App.tsx",
            "tasks",
        ] {
            assert!(watch_input(&Path::new("/pool/id").join(file)), "{file}");
        }
        for file in [
            ".livepage/session.json",
            "package.json",
            "COPYING.md",
            "src/types.d.mts",
        ] {
            assert!(!watch_input(&Path::new("/pool/id").join(file)), "{file}");
        }
    }

    #[test]
    fn checked_read_rejects_symlinks_and_tracks_real_deletions() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        std::fs::create_dir(root.join("src"))?;
        let path = root.join("src/page.ts");
        std::fs::write(&path, "hello")?;
        symlink(&path, root.join("direct.ts"))?;
        symlink(root.join("src"), root.join("alias"))?;
        assert!(matches!(read(&path)?,Source::Text(ref t) if t=="hello"));
        for name in ["direct.ts", "alias/page.ts"] {
            assert!(matches!(read(&root.join(name))?, Source::Ignore));
        }
        std::fs::remove_file(&path)?;
        assert!(matches!(read(&path)?, Source::Missing));
        Ok(())
    }
}
