// Only the process owner can opt into running project build hooks on preview.
use super::{Shared, Status};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::sync::Semaphore;

static WORKER: OnceLock<Semaphore> = OnceLock::new();

pub(crate) fn enable() {
    WORKER.get_or_init(|| Semaphore::new(1));
}

fn current(status: &Status, revision: u64) -> bool {
    status.revision == revision && !status.waiting && status.error.is_none()
}

pub(super) fn schedule(app: &Shared, revision: u64) {
    let Some(worker) = WORKER.get() else { return };
    let mut latest = app.latest.subscribe();
    let quiet = {
        let latest = latest.borrow();
        let Some(frame) = latest.as_ref() else { return };
        if !frame.vite || frame.incomplete || frame.revision != revision || frame.build_ready() {
            return;
        }
        // A dev server can acknowledge a write before Vite has finished
        // reloading the entry. Let that reload and the next write overlap.
        // An explicit export bypasses both timers.
        if revision > 0 && frame.dev_port.is_some() {
            Duration::from_millis(750)
        } else {
            Duration::from_millis(250)
        }
    };
    {
        let mut status = app.status();
        if !current(&status, revision) || status.scheduled == Some(revision) {
            return;
        }
        if status.saved != revision && status.committing.is_none() {
            status.previewed_draft = Some(revision);
            return;
        }
        status.scheduled = Some(revision);
    }
    let app = Arc::downgrade(app);
    tokio::spawn(async move {
        // A burst of edits keeps only its newest confirmed frame. Waiting
        // must not retain a closed workspace or take a compiler slot.
        let _pending = Pending(app.clone(), revision);
        let permit = tokio::select! {
            _ = latest.changed() => return,
            permit = async {
                tokio::time::sleep(quiet).await;
                worker.acquire().await
            } => match permit { Ok(permit) => permit, Err(_) => return },
        };
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let Some(app) = app.upgrade() else { return };
            let project = {
                let Ok(w) = app.project.lock() else { return };
                if *app.closed.borrow()
                    || !current(&app.status(), revision)
                    || !w.latest()
                    || w.saved != revision
                    || w.project
                        .frame
                        .as_ref()
                        .is_some_and(|frame| frame.build_ready())
                {
                    return;
                }
                w.project.clone()
            };
            drop(app);
            if crate::limits::pressure() {
                return;
            }
            if let Err(error) = project.prepare_build()
                && std::env::var("LIVEPAGE_PROFILE").is_ok_and(|s| s == "1")
            {
                eprintln!("livepage background build: {error}");
            }
        })
        .await
        .unwrap_or_else(|error| eprintln!("livepage build task: {error}"));
    });
}

// If capacity was unavailable, another visit may retry on the same revision.
struct Pending(std::sync::Weak<super::App>, u64);

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(app) = self.0.upgrade() {
            let mut status = app.status();
            if status.scheduled == Some(self.1) {
                status.scheduled = None;
            }
        }
    }
}
