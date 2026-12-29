// One journal per pool. Workspace creation needs no private file tree.
mod group;
use crate::project::Project;
use anyhow::{Context, Result, ensure};
use livepage_rs::{Change, Draft, Edit, valid_name};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(crate) type Files = BTreeMap<String, Option<Arc<String>>>;
pub type Database = Arc<Journal>;
#[derive(Default)]
pub struct Journal {
    group: group::Queue,
    path: PathBuf,
    pool: bool,
    warming: std::sync::atomic::AtomicBool,
    connection: once_cell::sync::OnceCell<Mutex<Connection>>,
    // Drop the directory lease after SQLite closes, including when a background
    // warmup still owns the journal after the HTTP session has shut down.
    #[cfg(unix)]
    pub(crate) lease: std::sync::OnceLock<Arc<fs::File>>,
}

impl Journal {
    pub(crate) fn directory(&self) -> Result<&Path> {
        let dir = self.path.parent().context("missing storage directory")?;
        ensure!(!dir.is_symlink(), "symlinked storage directory");
        Ok(dir)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Storage {
    Local,
    Auto,
    Pool,
}
pub enum Session {
    Local,
    New,
    Reopen,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Origin {
    Agent,
    Watcher,
}
pub fn open(project: &Project, storage: Storage) -> Result<Database> {
    let pool = storage == Storage::Pool;
    let root = &project.root;
    let dir = std::env::var_os("LIVEPAGE_STORE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            if pool {
                root.parent().unwrap_or(root).join(".livepage-workspaces")
            } else {
                root.join(".livepage")
            }
        });
    ensure!(!dir.is_symlink(), "symlinked storage directory");
    if pool {
        fs::create_dir_all(&dir)?;
    }
    let mut hash = blake3::Hasher::new();
    hash.update(root.as_os_str().as_encoded_bytes())
        .update(&[u8::from(pool)])
        // An empty directory can acquire its first entry after startup.
        .update(if storage == Storage::Auto {
            b"<auto>"
        } else {
            project.graph.entry.as_bytes()
        });
    if let Some(id) = project.cache_digest {
        hash.update(&id);
    } else if pool {
        for name in project.graph.draft.names() {
            hash.update(name.as_bytes()).update(&[0]);
            hash.update(
                blake3::hash(
                    project
                        .graph
                        .draft
                        .text(name)
                        .context("missing source")?
                        .as_bytes(),
                )
                .as_bytes(),
            );
        }
    }
    let path = dir.join(format!("{}.sqlite", hash.finalize()));
    let db = Arc::new(Journal {
        path,
        pool,
        ..Default::default()
    });
    // Existing local files must recover before serving. A pool only needs
    // history for a named workspace. A new workspace can defer the first
    // FULL sync until its first durable write.
    if db.path.is_symlink() || !pool && db.path.try_exists()? {
        drop(lock(&db)?);
    }
    Ok(db)
}

// Compare and append on the same connection inside the write transaction.
const APPEND: &str = "INSERT INTO versions(id,rev,patch,prior)
    SELECT ?1,?2,?3,?4 WHERE ?5=(SELECT coalesce(max(rev),0) FROM versions WHERE id=?1)";

enum FirstAccess {
    Open,
    Append,
}

fn connect(
    journal: &Journal,
    access: FirstAccess,
    initialize: impl FnOnce(&Connection) -> Result<()>,
) -> Result<Mutex<Connection>> {
    let mut timing = crate::profile::Startup::start();
    let path = &journal.path;
    let pool = journal.pool;
    ensure!(!path.is_symlink(), "symlinked storage file");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
        ensure!(!dir.is_symlink(), "symlinked storage directory");
    }
    let mut db = Connection::open(path)?;
    if !pool {
        db.execute_batch("PRAGMA locking_mode=EXCLUSIVE;")?;
    }
    // A first write to an unprepared local project can share the schema commit.
    // A preopened connection uses WAL for a single FULL sync per edit.
    // Keep the rollback journal open across saves. Never change an existing
    // WAL before SQLite has recovered it.
    if !pool && matches!(access, FirstAccess::Append) && path.metadata()?.len() == 0 {
        db.execute_batch("PRAGMA journal_mode=PERSIST;")?;
    } else if pool {
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=8192;")?;
    } else {
        // Reuse the local log across preview restarts. Recreating its header
        // adds a second sync to the first edit. Checkpoint during writes.
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=256;")?;
        db.set_db_config(
            rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
            true,
        )?;
    }
    db.execute_batch("PRAGMA synchronous=FULL;")?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS versions(id TEXT,rev INTEGER,patch TEXT,prior TEXT,PRIMARY KEY(id,rev)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS recovery(id TEXT PRIMARY KEY,prior TEXT,patch TEXT);
        CREATE TABLE IF NOT EXISTS assets(hash TEXT PRIMARY KEY,content TEXT);
        CREATE TABLE IF NOT EXISTS pins(id TEXT, rev INTEGER, mode TEXT, manifest TEXT, PRIMARY KEY(id,rev,mode));
        CREATE TABLE IF NOT EXISTS notes(id TEXT,rev INTEGER,body TEXT);
        ")?;
    timing.mark("journal-open");
    if pool && matches!(access, FirstAccess::Open) {
        drop(tx.prepare_cached(APPEND)?);
    }
    initialize(&tx)?;
    timing.mark("journal-first-write");
    tx.commit()?;
    timing.mark("journal-first-sync");
    Ok(Mutex::new(db))
}

// Overlap schema setup with the first load. A racing write joins the same
// OnceCell and must still complete its FULL commit before returning.
pub fn warm(db: &Database) {
    use std::sync::atomic::Ordering;
    // One shared connection can have thousands of concurrent readers. Never
    // queue a separate blocking task per reader during a slow first sync.
    if db.connection.get().is_none() && !db.warming.swap(true, Ordering::Relaxed) {
        let journal = Arc::clone(db);
        tokio::task::spawn_blocking(move || {
            if let Err(error) = lock(&journal) {
                journal.warming.store(false, Ordering::Relaxed);
                eprintln!("journal warmup: {error}");
            }
        });
    }
}

pub fn lock(db: &Database) -> Result<std::sync::MutexGuard<'_, Connection>> {
    db.connection
        .get_or_try_init(|| connect(db, FirstAccess::Open, |_| Ok(())))?
        .lock()
        .map_err(|_| anyhow::anyhow!("store unavailable"))
}

// Pinned releases add whole production chunks to the local edit journal.
// Let SQLite batch about 4 MiB of pages before copying them back. Commits
// still sync the WAL in FULL mode. Pools have a separate, larger interval.
pub fn build_lock(db: &Database) -> Result<std::sync::MutexGuard<'_, Connection>> {
    let conn = lock(db)?;
    if !db.pool {
        conn.pragma_update(None, "wal_autocheckpoint", 1000)?;
    }
    Ok(conn)
}

// When this is the first write, include it in the schema transaction.
// OnceCell also serializes this with readers opening the same journal.
fn transaction(db: &Database, apply: impl Fn(&Connection) -> Result<()>) -> Result<()> {
    if db.connection.get().is_none() {
        let mut initialized = false;
        db.connection.get_or_try_init(|| {
            initialized = true;
            connect(db, FirstAccess::Append, &apply)
        })?;
        if initialized {
            return Ok(());
        }
    }
    let mut timing = crate::profile::Startup::start();
    let mut conn = lock(db)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    timing.mark("journal-wait");
    apply(&tx)?;
    timing.mark("journal-write");
    tx.commit()?;
    timing.mark("journal-sync");
    Ok(())
}

fn head(db: &Connection, id: &str) -> Result<u64> {
    Ok(db
        .prepare_cached("SELECT coalesce(max(rev),0) FROM versions WHERE id=?")?
        .query_row([id], |row| row.get(0))?)
}

// A stored span always refers to the immutable template, never a previous edit.
// The last record for each path is sufficient, including after a restore.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Stored<'a> {
    Full(std::borrow::Cow<'a, str>),
    Span(usize, usize, std::borrow::Cow<'a, str>),
}

impl<'a> Stored<'a> {
    fn between(original: Option<&str>, new: &'a str) -> Self {
        let Some(old) = original else {
            return Self::Full(new.into());
        };
        let mut start = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        while !new.is_char_boundary(start) {
            start -= 1;
        }
        let mut common = old[start..]
            .bytes()
            .rev()
            .zip(new[start..].bytes().rev())
            .take_while(|(a, b)| a == b)
            .count();
        while !new.is_char_boundary(new.len() - common) {
            common -= 1;
        }
        if start + common < 24 {
            return Self::Full(new.into());
        }
        Self::Span(
            start,
            old.len() - common,
            new[start..new.len() - common].into(),
        )
    }

    fn expand(self, original: Option<&str>) -> Result<String> {
        match self {
            Self::Full(text) => Ok(text.into_owned()),
            Self::Span(start, end, text) => {
                let old = original.context("missing original source")?;
                ensure!(
                    start <= end && old.is_char_boundary(start) && old.is_char_boundary(end),
                    "invalid stored range"
                );
                Ok(format!("{}{}{}", &old[..start], text, &old[end..]))
            }
        }
    }
}

fn overlay(db: &Connection, id: &str, rev: u64, draft: &Draft) -> Result<Files> {
    let mut state = BTreeMap::new();
    let mut statement =
        db.prepare("SELECT patch FROM versions WHERE id=? AND rev<=? ORDER BY rev")?;
    for row in statement.query_map(params![id, rev], |r| r.get::<_, String>(0))? {
        state.extend(serde_json::from_str::<BTreeMap<String, Option<Stored>>>(
            &row?,
        )?);
    }
    state
        .into_iter()
        .map(|(key, record)| {
            let source = record
                .map(|v| v.expand(draft.template_text(&key)))
                .transpose()?;
            Ok((key, source.map(Arc::new)))
        })
        .collect()
}

fn edit(base: u64, files: Files) -> Edit {
    Edit {
        base,
        changes: files
            .into_iter()
            .map(|(k, v)| (k, v.map(Arc::unwrap_or_clone).map(Change::Set)))
            .collect(),
    }
}

fn source_path(name: &str) -> bool {
    valid_name(name)
        && !name.ends_with(".d.ts")
        && !name
            .split('/')
            .any(|p| matches!(p, "node_modules" | "dist" | "public" | "target"))
}

fn read(root: &Path, name: &str) -> Result<Option<Arc<String>>> {
    ensure!(source_path(name), "invalid source path {name}");
    let mut path = root.to_owned();
    for part in name.split('/') {
        path.push(part);
        ensure!(!path.is_symlink(), "symlink in {name}");
    }
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(Arc::new(text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

// Stage local source bytes while SQLite prepares the undo record. No
// destination changes until both the journal and temp files have synced.
type Staged = BTreeMap<String, tempfile::NamedTempFile>;

fn prepare(path: &Path, text: &str) -> Result<tempfile::NamedTempFile> {
    let dir = path.parent().context("missing parent")?;
    // Most saves target existing directories. Avoid a failed mkdir and a
    // metadata check for each file in the batch.
    let mut tmp = match tempfile::NamedTempFile::new_in(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(dir)?;
            tempfile::NamedTempFile::new_in(dir)?
        }
        result => result?,
    };
    match path.metadata() {
        Ok(old) => tmp.as_file().set_permissions(old.permissions())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}

fn stage(root: &Path, changes: &Files) -> Result<Staged> {
    let mut files = Staged::new();
    for (name, value) in changes {
        if let Some(text) = value {
            files.insert(name.to_owned(), prepare(&root.join(name), text)?);
        }
    }
    Ok(files)
}

fn write(root: &Path, expected: &Files, changes: &Files, mut staged: Staged) -> Result<()> {
    for (name, value) in changes {
        let current = read(root, name)?;
        if current == *value {
            continue;
        }
        ensure!(
            expected.get(name) == Some(&current),
            "external change in {name}"
        );
        let path = root.join(name);
        if let Some(text) = value {
            let tmp = match staged.remove(name) {
                Some(tmp) => tmp,
                None => prepare(&path, text)?,
            };
            tmp.persist(path)?;
        } else {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

pub fn recover(db: &Database, root: &Path) -> Result<bool> {
    if db.connection.get().is_none() {
        return Ok(false);
    }
    let db = lock(db)?;
    let record = db
        .query_row(
            "SELECT prior,patch FROM recovery WHERE id='local'",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((prior, patch)) = record {
        write(
            root,
            &serde_json::from_str(&patch)?,
            &serde_json::from_str(&prior)?,
            Staged::new(),
        )?;
        db.execute("DELETE FROM recovery WHERE id='local'", [])?;
        return Ok(true);
    }
    Ok(false)
}

#[derive(Clone)]
pub struct Workspace {
    pub project: Project,
    pub db: Database,
    pub id: String,
    pub saved: u64,
    pub pool: bool,
    prior: Files,
    pub checkout: Option<Arc<tempfile::TempDir>>,
    pub tracked: Arc<BTreeSet<String>>,
    pub disk_pending: bool,
}

impl Workspace {
    pub fn new(mut project: Project, db: Database, id: String, session: Session) -> Result<Self> {
        let pool = !matches!(session, Session::Local);
        let resume = !matches!(session, Session::New);
        let mut saved = 0;
        // Another pool may have created the file since this process started.
        if resume && (db.connection.get().is_some() || pool && db.path.try_exists()?) {
            let conn = lock(&db)?;
            saved = head(&conn, &id)?;
            if saved > 0 {
                if pool {
                    // Replay the entire saved overlay as one change from the
                    // immutable page, even when it spans several revisions.
                    let patch = edit(0, overlay(&conn, &id, saved, &project.graph.draft)?);
                    if project.prepared_page() {
                        project.pending = crate::prepared::component::Pending::new(
                            &project.graph.draft,
                            &patch,
                            None,
                        );
                    }
                    project.graph.apply(&patch)?;
                }
                project.graph.draft.revision = saved;
            }
        }
        if pool && saved > 0 {
            project.render()?;
        }
        Ok(Self {
            project,
            db,
            id,
            saved,
            pool,
            prior: Files::new(),
            checkout: None,
            tracked: Arc::default(),
            disk_pending: false,
        })
    }

    pub fn materialize(&mut self, paths: &[String]) -> Result<Value> {
        let Some(checkout) = &self.checkout else {
            return Ok(json!({"directory":self.project.root,"revision":self.saved}));
        };
        ensure!(self.latest(), "finish or discard the current draft first");
        let dir = checkout.path();
        let mut files = Files::new();
        for name in paths {
            ensure!(valid_name(name), "invalid source path");
            if !self.tracked.contains(name) {
                let value = self
                    .project
                    .graph
                    .draft
                    .shared_text(name)
                    .context("unknown source file")?;
                ensure!(read(dir, name)?.is_none(), "untracked file already exists");
                files.insert(name.to_owned(), Some(value));
            }
        }
        for (name, value) in &files {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().context("missing parent")?)?;
            if let Some(text) = value {
                fs::File::create_new(path)?.write_all(text.as_bytes())?;
            }
        }
        Arc::make_mut(&mut self.tracked).extend(files.into_keys());
        Ok(json!({"directory":dir,"paths":self.tracked,"revision":self.saved}))
    }

    pub fn latest(&self) -> bool {
        self.project.graph.draft.revision == self.saved
    }

    pub fn watch_echo(&self, name: &str, bytes: Option<&str>) -> bool {
        !self.disk_pending
            && self
                .prior
                .get(name)
                .is_some_and(|prior| prior.as_deref().map(String::as_str) == bytes)
    }

    pub fn diff(&self) -> Files {
        self.prior
            .iter()
            .filter_map(|(name, old)| {
                let new = self.project.graph.draft.shared_text(name);
                (new != *old).then(|| (name.to_owned(), new))
            })
            .collect()
    }

    pub(crate) fn editable(&self, name: &str) -> bool {
        source_path(name)
            && !crate::inputs::project_file(name)
            && (!self.project.graph.entry.starts_with("src/")
                || name.starts_with("src/")
                || name.starts_with("tasks/") && crate::assets::document(name))
    }

    pub fn apply(&mut self, edit: &Edit) -> Result<()> {
        let original = &self.project.graph.draft;
        for name in edit.changes.keys() {
            ensure!(self.editable(name), "invalid source path {name}");
        }
        let before: Files = edit
            .changes
            .keys()
            .filter(|name| !self.prior.contains_key(*name))
            .map(|name| (name.clone(), original.shared_text(name)))
            .collect();
        let pending = self
            .project
            .prepared_page()
            .then(|| {
                crate::prepared::component::Pending::new(
                    original,
                    edit,
                    self.project.pending.as_ref(),
                )
            })
            .flatten();
        self.project.graph.apply(edit)?;
        self.project.pending = pending;
        self.prior.extend(before);
        Ok(())
    }

    pub fn restore(&self, revision: u64) -> Result<Edit> {
        let mut changes = self.prior.clone();
        let draft = &self.project.graph.draft;
        // Discarding a draft only needs the before-images already in memory.
        // A no-op discard must not create an otherwise unused pool journal.
        if revision == self.saved {
            return Ok(edit(draft.revision, changes));
        }
        let db = lock(&self.db)?;
        if revision != 0 {
            ensure!(
                db.prepare("SELECT 1 FROM versions WHERE id=? AND rev=?")?
                    .exists(params![self.id, revision])?,
                "unknown checkpoint"
            );
        }
        if self.pool {
            // Only paths touched since the checkpoint need undoing. Reading
            // the full current overlay again would also invalidate unrelated
            // modules and revisit their mirrors on disk.
            let mut paths = BTreeSet::new();
            let mut stmt =
                db.prepare("SELECT patch FROM versions WHERE id=? AND rev>? AND rev<=?")?;
            for row in stmt.query_map(params![self.id, revision, self.saved], |r| {
                r.get::<_, String>(0)
            })? {
                let patch = serde_json::from_str::<BTreeMap<String, serde::de::IgnoredAny>>(&row?)?;
                paths.extend(patch.into_keys());
            }
            let mut old = overlay(&db, &self.id, revision, draft)?;
            for key in paths {
                let value = old
                    .remove(&key)
                    .unwrap_or_else(|| draft.template_text(&key).map(|s| Arc::new(s.to_owned())));
                changes.insert(key, value);
            }
        } else {
            let mut stmt =
                db.prepare("SELECT prior FROM versions WHERE id=? AND rev>? ORDER BY rev DESC")?;
            for row in stmt.query_map(params![self.id, revision], |r| r.get::<_, String>(0))? {
                changes.extend(serde_json::from_str::<Files>(&row?)?);
            }
        }
        Ok(edit(draft.revision, changes))
    }

    // A syntactically broken, as-yet unimported module must not be persisted
    // just because the entry still compiles. Only inspect pending source paths.
    pub fn render_checked(&mut self) -> Result<Arc<crate::project::Frame>> {
        let previous = self.project.frame.clone();
        let frame = self.project.render()?;
        if !frame.incomplete && frame.site.is_none() {
            for name in self.prior.keys() {
                if frame.view.modules.contains_key(name) {
                    continue;
                }
                if let Some(text) = self.project.graph.draft.text(name) {
                    let result = if name.ends_with(".vue") {
                        self.project
                            .tools
                            .run(json!({"vue":name,"source":text}))
                            .map(|_| ())
                    } else if matches!(
                        name.rsplit_once('.'),
                        Some((_, "js" | "ts" | "jsx" | "tsx" | "mjs" | "mts"))
                    ) {
                        livepage_rs::compile(name, &text).map(|_| ())
                    } else {
                        Ok(())
                    };
                    if let Err(error) = result {
                        self.project.frame = previous;
                        return Err(error);
                    }
                }
            }
        }
        Ok(frame)
    }

    pub fn save(&mut self, origin: Origin) -> Result<()> {
        self.commit(origin, &self.diff())
    }

    pub(crate) fn commit(&mut self, origin: Origin, changes: &Files) -> Result<()> {
        let revision = self.project.graph.draft.revision;
        ensure!(
            self.project
                .frame
                .as_ref()
                .is_some_and(|f| !f.incomplete && f.revision == revision),
            "incomplete or invalid draft"
        );
        if revision == self.saved {
            return Ok(());
        }
        let patch = if self.pool {
            let spans: BTreeMap<_, _> = changes
                .iter()
                .map(|(name, text)| {
                    let old = self.project.graph.draft.template_text(name);
                    (name, text.as_deref().map(|s| Stored::between(old, s)))
                })
                .collect();
            serde_json::to_string(&spans)?
        } else {
            serde_json::to_string(changes)?
        };
        let disk = !self.pool && origin == Origin::Agent && !changes.is_empty();
        // A checkout is a disposable mirror. Never write the template.
        let mirror = self
            .checkout
            .as_ref()
            .filter(|_| origin == Origin::Agent)
            .map(|checkout| {
                let subset = |files: &Files| -> Files {
                    files
                        .iter()
                        .filter(|(name, _)| self.tracked.contains(*name))
                        .map(|(k, v)| (k.to_owned(), v.clone()))
                        .collect()
                };
                (checkout.path(), subset(&self.prior), subset(changes))
            });
        if let Some((dir, before, _)) = &mirror {
            for (name, old) in before {
                ensure!(read(dir, name)? == *old, "external change in {name}");
            }
        }
        let prior = if self.pool {
            String::new()
        } else {
            serde_json::to_string(&self.prior)?
        };
        let root = &self.project.root;
        if disk {
            for (name, old) in &self.prior {
                ensure!(read(root, name)? == *old, "external change in {name}");
            }
        }
        let staged = if disk {
            Some(std::thread::scope(|scope| -> Result<_> {
                let job =
                    std::thread::Builder::new().spawn_scoped(scope, || stage(root, changes))?;
                transaction(&self.db, |db| {
                    ensure!(
                        head(db, &self.id)? == self.saved,
                        "workspace changed in another process"
                    );
                    db.execute(
                        "INSERT INTO recovery VALUES(?,?,?)",
                        params![self.id, prior, patch],
                    )?;
                    Ok(())
                })?;
                Ok(job
                    .join()
                    .map_err(|_| anyhow::anyhow!("source staging failed"))
                    .and_then(|r| r))
            })?)
        } else {
            None
        };
        let commit = || -> Result<()> {
            if let Some(files) = staged {
                write(root, &self.prior, changes, files?)?;
            }
            if let Some((dir, before, after)) = &mirror {
                write(dir, before, after, Staged::new())?;
            }
            if self.pool {
                return group::save(&self.db, &self.id, self.saved, revision, patch);
            }
            transaction(&self.db, |tx| {
                ensure!(
                    tx.prepare_cached(APPEND)?
                        .execute(params![self.id, revision, patch, prior, self.saved])?
                        == 1,
                    "workspace changed in another process"
                );
                if disk {
                    tx.execute("DELETE FROM recovery WHERE id=?", [&self.id])?;
                }
                Ok(())
            })
        };

        if let Err(error) = commit() {
            if disk {
                write(root, changes, &self.prior, Staged::new())?;
                lock(&self.db)?.execute("DELETE FROM recovery WHERE id=?", [&self.id])?;
            }
            if let Some((dir, before, after)) = &mirror {
                write(dir, after, before, Staged::new())?;
            }
            return Err(error);
        }
        self.disk_pending = false;
        self.saved = revision;
        self.prior.clear();
        if !self.pool
            && let Some(owner) = &self.project.host
        {
            self.project.tools.advance(owner, changes);
        }
        Ok(())
    }

    pub fn changes(&self, base: u64) -> Result<Value> {
        ensure!(
            self.project.graph.draft.revision == base,
            "revision conflict"
        );
        Ok(
            json!({"revision":base,"savedRevision":self.saved,"changes":self.diff(),"before":self.prior}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pool_restore_only_touches_paths_changed_after_the_checkpoint() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        fs::write(root.join("index.html"), "ok")?;
        let mut project = Project::open(root.clone(), "index.html".into())?;
        project.graph.freeze()?;
        let db = Arc::new(Journal {
            path: root.join("pool.sqlite"),
            pool: true,
            ..Default::default()
        });
        let mut w = Workspace::new(project, db, "one".into(), Session::New)?;
        assert!(w.restore(0)?.changes.is_empty());
        assert!(w.db.connection.get().is_none());
        for (base, name) in [(0, "first.ts"), (1, "second.ts")] {
            w.apply(&edit(
                base,
                Files::from([(name.into(), Some(Arc::new("export {}".into())))]),
            ))?;
            w.render_checked()?;
            w.save(Origin::Agent)?;
        }
        assert!(w.restore(2)?.changes.is_empty());
        let undo = w.restore(1)?;
        assert_eq!(undo.changes.len(), 1);
        assert!(matches!(undo.changes.get("second.ts"), Some(None)));
        assert_eq!(w.restore(0)?.changes.len(), 2);
        assert!(w.restore(3).is_err());
        Ok(())
    }

    #[test]
    fn pool_defaults_to_full_sync() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Arc::new(Journal {
            path: dir.path().join("pool.sqlite"),
            pool: true,
            ..Default::default()
        });
        let conn = lock(&db)?;
        assert_eq!(
            conn.query_row("PRAGMA synchronous", [], |row| row.get::<_, i64>(0))?,
            2
        );
        Ok(())
    }

    #[test]
    fn guarded_append_rejects_a_stale_writer_even_with_a_new_revision() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Arc::new(Journal {
            path: dir.path().join("pool.sqlite"),
            pool: true,
            ..Default::default()
        });
        let conn = lock(&db)?;
        let mut append = conn.prepare_cached(APPEND)?;
        assert_eq!(append.execute(params!["a", 3, "{}", "{}", 0])?, 1);
        assert_eq!(append.execute(params!["a", 7, "{}", "{}", 0])?, 0);
        assert_eq!(append.execute(params!["b", 1, "{}", "{}", 0])?, 1);
        assert_eq!(append.execute(params!["a", 9, "{}", "{}", 3])?, 1);
        assert_eq!(head(&conn, "a")?, 9);
        Ok(())
    }

    #[test]
    fn build_checkpoints_preserve_full_sync_and_pool_settings() -> Result<()> {
        let temp = tempfile::tempdir()?;
        for (pool, initial, after) in [(false, 256, 1000), (true, 8192, 8192)] {
            let db = Arc::new(Journal {
                path: temp.path().join(format!("{pool}.sqlite")),
                pool,
                ..Default::default()
            });
            let interval = |conn: &Connection| {
                conn.query_row("PRAGMA wal_autocheckpoint", [], |r| r.get::<_, i64>(0))
            };
            {
                let conn = lock(&db)?;
                assert_eq!(interval(&conn)?, initial);
            }
            let conn = build_lock(&db)?;
            assert_eq!(interval(&conn)?, after);
            assert_eq!(
                conn.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0))?,
                2
            );
        }
        Ok(())
    }

    #[test]
    fn warm_reopen_keeps_local_wal_and_full_sync() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let journal = || {
            Arc::new(Journal {
                path: temp.path().join("project.sqlite"),
                pool: false,
                ..Default::default()
            })
        };
        let db = journal();
        lock(&db)?.execute("INSERT INTO notes VALUES('local',1,'test')", [])?;
        drop(db);
        assert!(temp.path().join("project.sqlite-wal").is_file());
        let db = journal();
        let conn = lock(&db)?;
        assert!(conn.db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE)?);
        assert_eq!(
            conn.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0))?,
            2
        );
        assert_eq!(
            conn.query_row("SELECT body FROM notes WHERE rev=1", [], |r| r
                .get::<_, String>(0))?,
            "test"
        );
        Ok(())
    }

    #[test]
    fn interrupted_first_batch_rolls_back_on_reopen() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let path = root.join("project.sqlite");
        let journal = || {
            Arc::new(Journal {
                path: path.clone(),
                pool: false,
                ..Default::default()
            })
        };
        let db = journal();
        transaction(&db, |conn| {
            assert_eq!(
                conn.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0))?,
                2
            );
            conn.execute(
                "INSERT INTO recovery VALUES('local',?,?)",
                params![
                    r#"{"a.ts":"before","b.ts":null}"#,
                    r#"{"a.ts":"after","b.ts":"new"}"#
                ],
            )?;
            Ok(())
        })?;
        fs::write(root.join("a.ts"), "after")?;
        drop(db);
        let reopened = journal();
        drop(lock(&reopened)?);
        assert!(recover(&reopened, root)?);
        assert_eq!(fs::read_to_string(root.join("a.ts"))?, "before");
        assert!(!root.join("b.ts").exists());
        assert!(!recover(&reopened, root)?);
        Ok(())
    }

    #[test]
    fn spans_round_trip_utf8() -> Result<()> {
        let old = "header long enough for a span 你好 rest of the module";
        for text in [
            "header long enough for a span 他们 rest of the module",
            old,
            "",
            "new file",
            "header long enough for a span 👩‍🔬",
        ] {
            let saved = serde_json::to_string(&Stored::between(Some(old), text))?;
            let restored: Stored = serde_json::from_str(&saved)?;
            assert_eq!(restored.expand(Some(old))?, text);
        }
        Ok(())
    }
}
