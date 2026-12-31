// Pool workspaces have independent revision chains in one FULL-sync journal.
// The first caller writes immediately. Callers that arrive during its sync
// share the next transaction, without a timer or a permanent writer thread.
use super::{APPEND, Database, transaction};
use anyhow::{Result, anyhow, ensure};
use rusqlite::params;
use std::cell::Cell;
use std::sync::{Mutex, mpsc};

#[derive(Default)]
pub(super) struct Queue {
    writer: Mutex<()>,
    waiting: Mutex<Vec<Append>>,
}

struct Append {
    id: String,
    base: u64,
    revision: u64,
    patch: String,
    inserted: Cell<bool>,
    reply: mpsc::SyncSender<Result<()>>,
}

pub(super) fn save(db: &Database, id: &str, base: u64, revision: u64, patch: String) -> Result<()> {
    let queue = &db.group;
    let waiting = || {
        queue
            .waiting
            .lock()
            .map_err(|_| anyhow!("save queue unavailable"))
    };
    // An isolated edit can use borrowed parameters and return directly from
    // the FULL commit. Do not skip a group already waiting for this writer.
    if let Ok(_writer) = queue.writer.try_lock() {
        let idle = waiting()?.is_empty();
        if idle {
            return transaction(db, |tx| {
                let mut write = tx.prepare_cached(APPEND)?;
                ensure!(
                    write.execute(params![id, revision, patch, "", base])? == 1,
                    "workspace changed in another process"
                );
                Ok(())
            });
        }
    }
    let (reply, ack) = mpsc::sync_channel(1);
    let mut pending = waiting()?;
    let first = pending.is_empty();
    pending.push(Append {
        id: id.to_owned(),
        base,
        revision,
        patch,
        inserted: Cell::new(false),
        reply,
    });
    drop(pending);
    // Only the first caller in the next batch waits for the writer. All
    // other callers return as soon as their own commit is acknowledged.
    if first {
        let _writer = queue
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let batch = std::mem::take(&mut *waiting()?);
        for group in batch.chunks(64) {
            commit(db, group);
        }
    }
    ack.recv()?
}

fn commit(db: &Database, batch: &[Append]) {
    let result = transaction(db, |tx| {
        let mut write = tx.prepare_cached(APPEND)?;
        for row in batch {
            let n = write.execute(params![row.id, row.revision, row.patch, "", row.base])?;
            row.inserted.set(n == 1);
        }
        Ok(())
    });
    // A stale base affects only that writer. A transaction failure rolls
    // back the whole group. No caller sees success before commit returns.
    for row in batch {
        let outcome = match &result {
            Err(error) => Err(anyhow!("{error}")),
            Ok(()) if !row.inserted.get() => Err(anyhow!("workspace changed in another process")),
            Ok(()) => Ok(()),
        };
        if row.reply.send(outcome).is_err() {
            eprintln!("workspace save caller left");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Journal, head, lock};
    use std::sync::Arc;

    fn append(id: &str) -> (Append, mpsc::Receiver<Result<()>>) {
        let (reply, ack) = mpsc::sync_channel(1);
        (
            Append {
                id: id.into(),
                base: 0,
                revision: 1,
                patch: "{}".into(),
                inserted: Cell::new(false),
                reply,
            },
            ack,
        )
    }

    #[test]
    fn concurrent_saves_share_a_commit_and_recover_after_rollback() -> Result<()> {
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir()?;
        let db = Arc::new(Journal {
            path: dir.path().join("store"),
            pool: true,
            ..Default::default()
        });
        lock(&db)?.execute_batch(
            "CREATE TRIGGER fail BEFORE INSERT ON versions WHEN NEW.id='3'
            BEGIN SELECT RAISE(ABORT,'write failed'); END;",
        )?;
        // Hold the writer until every caller is queued. One bad row must
        // roll back even the rows that SQLite had already accepted.
        for fail in [true, false] {
            let writer = db.group.writer.lock().expect("writer");
            let handles: Vec<_> = (0..8)
                .map(|id| {
                    let db = Arc::clone(&db);
                    std::thread::spawn(move || save(&db, &id.to_string(), 0, 1, "{}".into()))
                })
                .collect();
            let until = Instant::now() + Duration::from_secs(5);
            while db.group.waiting.lock().expect("queue").len() != handles.len() {
                assert!(Instant::now() < until, "writers did not queue");
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(writer);
            for h in handles {
                assert_eq!(h.join().expect("save").is_err(), fail);
            }
            let reader = rusqlite::Connection::open(&db.path)?;
            for id in 0..8 {
                assert_eq!(head(&reader, &id.to_string())?, u64::from(!fail));
            }
            if fail {
                lock(&db)?.execute_batch("DROP TRIGGER fail")?;
            }
        }
        Ok(())
    }

    #[test]
    fn stale_writer_cannot_block_another_workspace() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Arc::new(Journal {
            path: dir.path().join("store"),
            pool: true,
            ..Default::default()
        });
        let (first, a) = append("one");
        let (stale, b) = append("one");
        let (other, c) = append("two");
        commit(&db, &[first, stale, other]);
        a.recv()??;
        assert!(b.recv()?.is_err());
        c.recv()??;
        let conn = rusqlite::Connection::open(&db.path)?;
        assert_eq!(head(&conn, "one")?, 1);
        assert_eq!(head(&conn, "two")?, 1);
        // The uncontended path enforces the same revision checks.
        assert!(save(&db, "one", 0, 2, "{}".into()).is_err());
        assert_eq!(head(&conn, "one")?, 1);
        save(&db, "one", 1, 2, "{}".into())?;
        assert_eq!(head(&conn, "one")?, 2);
        Ok(())
    }
}
