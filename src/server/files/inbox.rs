// One pending set per materialized checkout. A slow sync cannot queue more
// jobs for that checkout or make the shared watcher wait for its project lock.
use super::{App, Batch, Scope, Shared, Watch, dispatch, helpers};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::Notify,
    task::spawn_blocking,
    time::{Instant, timeout_at},
};

pub(super) struct Inbox {
    app: Weak<App>,
    pending: Mutex<Option<Batch>>,
    wake: Notify,
}

impl Batch {
    fn merge(&mut self, mut next: Self) {
        self.folders.append(&mut next.folders);
        self.rescan |= next.rescan;
        for path in next.paths {
            if let Some(hash) = next.expected.remove(&path) {
                self.add(super::Notice::After(path, hash));
            } else {
                self.observed(path);
            }
        }
    }
}

impl Inbox {
    pub fn new(app: &Shared) -> Arc<Self> {
        Arc::new(Self {
            app: Arc::downgrade(app),
            pending: Mutex::default(),
            wake: Notify::new(),
        })
    }

    pub fn push(self: &Arc<Self>, batch: Batch, root: PathBuf, watch: &Watch, runtime: &Handle) {
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };
        if let Some(next) = pending.as_mut() {
            next.merge(batch);
            self.wake.notify_one();
        } else {
            // Only active checkouts need a task. Some(empty) owns the worker.
            *pending = Some(Batch::default());
            runtime.spawn(Arc::clone(self).drain(batch, root, Arc::clone(watch)));
        }
    }

    async fn drain(self: Arc<Self>, mut batch: Batch, root: PathBuf, watch: Watch) {
        const WINDOW: Duration = Duration::from_millis(60);
        let mut deadline = Instant::now() + WINDOW;
        loop {
            let target = self.app.clone();
            let dir = root.clone();
            let observer = Arc::clone(&watch);
            let result = spawn_blocking(move || {
                batch.expand(&target, &dir, Scope::Project, &observer);
                if deadline > Instant::now()
                    && batch.expected.is_empty()
                    && helpers(&target, &batch.paths)
                {
                    return Some(batch);
                }
                dispatch(&target, batch);
                None
            })
            .await;
            let held = match result {
                Ok(held) => held,
                Err(e) => {
                    eprintln!("watch: {e}");
                    None
                }
            };
            if held.is_some() {
                // An importer or a hash hint wakes this task immediately.
                // Repeated notifications cannot extend the deadline.
                let _ = timeout_at(deadline, self.wake.notified()).await;
            } else {
                deadline = Instant::now() + WINDOW;
            }
            let Ok(mut pending) = self.pending.lock() else {
                return;
            };
            let Some(next) = pending.as_mut() else { return };
            if let Some(mut held) = held {
                if !next.expected.is_empty() {
                    deadline = Instant::now();
                }
                held.merge(std::mem::take(next));
                batch = held;
            } else if next.paths.is_empty() && next.folders.is_empty() && !next.rescan {
                *pending = None;
                return;
            } else {
                batch = std::mem::take(next);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Batch, Notice};
    use std::path::PathBuf;

    #[test]
    fn merge_keeps_scans_and_prefers_observed_paths_to_hints_in_either_order() {
        let a = PathBuf::from("src/a.ts");
        let b = PathBuf::from("src/b.ts");
        let c = PathBuf::from("src/c.ts");
        let mut first = Batch::default();
        first.observed(a.clone());
        first.add(Notice::After(b.clone(), "old".into()));
        first.add(Notice::After(c.clone(), "old".into()));
        let mut next = Batch::default();
        next.add(Notice::After(a.clone(), "old".into()));
        next.observed(b.clone());
        next.add(Notice::After(c.clone(), "new".into()));
        next.add(Notice::Rescan);
        next.add(Notice::Folders(vec!["src/lib".into()]));
        first.merge(next);
        assert!(first.rescan && first.folders.contains(&PathBuf::from("src/lib")));
        assert!(first.paths.contains(&a) && first.paths.contains(&b));
        assert_eq!(first.expected, [(c, "new".into())].into());
    }
}
