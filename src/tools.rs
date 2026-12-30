// Keep framework tools warm during a burst. The Rust graph needs none for ordinary TSX edits.
mod build;

use crate::project::Site;
use crate::vite_pool::{Layers, Overlay, delta};
use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{self, SyncSender},
    thread,
    time::Duration,
};

// A sandbox image can install the tools beside the executable. Cargo builds
// still use the checkout. Never resolve the tools from the app being edited.
pub static ROOT: std::sync::LazyLock<std::path::PathBuf> = std::sync::LazyLock::new(|| {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_owned))
        .filter(|dir| dir.join("scripts/site.mjs").is_file())
        .unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())
});

struct Job {
    idle_only: bool,
    input: Value,
    files: Option<Site>,
    reply: SyncSender<Result<Reply>>,
}

#[derive(Clone)]
pub struct Tools(Arc<Worker>);

// Cached pages often need no compiler. Share one worker across workspace
// clones and allocate the thread only when an actual job arrives.
struct Worker {
    dir: std::path::PathBuf,
    script: &'static str,
    layers: Option<Arc<Layers>>,
    deadline: Option<Duration>,
    sender: std::sync::OnceLock<SyncSender<Job>>,
    vue: std::sync::OnceLock<SyncSender<Job>>,
    graph: AtomicBool,
    background: std::sync::OnceLock<Tools>,
}

#[derive(Default, Deserialize)]
struct Reply {
    site: Option<Site>,
    #[serde(default, rename = "siteBytes")]
    site_bytes: Vec<(String, usize)>,
    output: Option<String>,
    error: Option<String>,
    #[serde(default)]
    restart: bool,
    #[serde(default)]
    retained: bool,
    #[serde(default)]
    graph: bool,
}

impl Reply {
    fn checked(self) -> Result<Self> {
        if let Some(error) = self.error {
            bail!("{error}")
        }
        Ok(self)
    }

    fn read(reader: &mut impl BufRead) -> Result<Self> {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let mut reply: Self = serde_json::from_str(&line)?;
        if !reply.site_bytes.is_empty() {
            let mut site = Site::new();
            for (path, size) in std::mem::take(&mut reply.site_bytes) {
                // Keep the same buffered reader for the header, files and next reply.
                // Avoid doubling the allocation for 1–4 MiB chunks. Cap the
                // initial reservation so a truncated frame cannot claim a huge buffer.
                let mut text = String::with_capacity(size.min(4 << 20));
                let read = (&mut *reader).take(size as u64).read_to_string(&mut text)?;
                if read != size {
                    bail!("truncated Vite output for {path}");
                }
                site.insert(path, Arc::new(text));
            }
            reply.site = Some(site);
        }
        Ok(reply)
    }
}

impl Tools {
    pub fn new(root: &Path) -> Self {
        Self::worker(root, "tools.mjs")
    }

    pub fn worker(root: &Path, script: &'static str) -> Self {
        Self::configured(root, script, None, None)
    }

    // All workspace clones of a starter share this separate production
    // queue. No preview transform waits for a background build.
    pub(crate) fn background(&self) -> Self {
        self.0
            .background
            .get_or_init(|| Self::temporary(&self.0.dir))
            .clone()
    }

    fn temporary(root: &Path) -> Self {
        Self::configured(root, "tools.mjs", None, Some(Duration::from_secs(30)))
    }

    fn configured(
        root: &Path,
        script: &'static str,
        layers: Option<Arc<Layers>>,
        deadline: Option<Duration>,
    ) -> Self {
        Self(Arc::new(Worker {
            dir: root.to_owned(),
            script,
            layers,
            deadline,
            sender: Default::default(),
            vue: Default::default(),
            graph: AtomicBool::new(false),
            background: Default::default(),
        }))
    }

    fn start(&self) -> SyncSender<Job> {
        let deadline = self.0.deadline;
        let (tx, rx) = mpsc::sync_channel::<Job>(0);
        let dir = self.0.dir.to_owned();
        let script = self.0.script;
        let layers = self.0.layers.as_ref().map(Arc::clone);
        thread::spawn(move || {
            let mut pending = None;
            while let Some(first) = pending.take().or_else(|| rx.recv().ok()) {
                match batch(&dir, script, first, &rx, layers.as_deref(), deadline) {
                    Ok(next) => pending = next,
                    Err(err) => eprintln!("tools: {err}"),
                }
            }
        });
        tx
    }

    // The in-process compiler must not queue behind a Vite export, or
    // cause the build worker to load a second copy of Vue's compiler.
    fn start_vue() -> SyncSender<Job> {
        let (tx, rx) = mpsc::sync_channel::<Job>(0);
        thread::spawn(move || {
            while let Ok(mut job) = rx.recv() {
                let mut vue = crate::vue::Compiler::default();
                loop {
                    let result = vue.compile(&job.input).map(|output| Reply {
                        output: Some(output),
                        ..Reply::default()
                    });
                    if job.reply.send(result).is_err() {
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(1500)) {
                        Ok(next) => job = next,
                        Err(_) => break,
                    }
                }
            }
        });
        tx
    }

    pub fn preload(&self, input: Value) {
        if std::env::var_os("LIVEPAGE_VITE_WARM").is_some()
            || std::env::var("LIVEPAGE_BUILD_REUSE").is_ok_and(|v| v == "0")
            || crate::limits::pressure()
        {
            return;
        }
        let tools = self.clone();
        thread::spawn(move || {
            if let Err(error) = tools.run(input)
                && std::env::var("LIVEPAGE_PROFILE").is_ok_and(|v| v == "1")
            {
                eprintln!("livepage compiler preload: {error}");
            }
        });
    }

    pub fn run(&self, input: Value) -> Result<String> {
        self.request(input, None)?.output.context("missing output")
    }

    pub fn site(&self, input: Value, files: Site) -> Result<Site> {
        // An export just after an edit can beat the preview receipt. Offer
        // that delta to the idle production builder, never queue behind an
        // older revision or require spare capacity for a foreground build.
        if input["base"] == "./"
            && input["owner"].is_string()
            && input["preview"] == false
            && input["preset"] == false
            && let Some(sender) = self.0.background.get().and_then(|b| b.0.sender.get())
        {
            let (reply, result) = mpsc::sync_channel(1);
            let job = Job {
                idle_only: true,
                input: input.clone(),
                files: Some(files.clone()),
                reply,
            };
            if sender.try_send(job).is_ok() {
                let answer = result.recv().context("production worker stopped")??;
                if !answer.restart {
                    return answer.site.context("missing site");
                }
            }
        }
        let reply = self.request(input, Some(files))?;
        self.0.graph.store(reply.graph, Ordering::Release);
        reply.site.context("missing site")
    }

    // At most one speculative delta per explicit export. The rendezvous
    // channel never waits for a busy worker or queues edits behind a build.
    pub fn advance(&self, owner: &str, changes: &crate::store::Files) {
        if self.0.background.get().is_some()
            || !self.0.graph.swap(false, Ordering::AcqRel)
            || crate::limits::pressure()
            || changes.is_empty()
            || changes.values().flatten().map(|s| s.len()).sum::<usize>() > 256 * 1024
        {
            return;
        }
        let Some(sender) = self.0.sender.get() else {
            return;
        };
        let (reply, _result) = mpsc::sync_channel(1);
        let input = serde_json::json!({"owner":owner,"preview":false,"advance":changes});
        if sender
            .try_send(Job {
                idle_only: false,
                input,
                files: None,
                reply,
            })
            .is_err()
            && std::env::var("LIVEPAGE_PROFILE").is_ok_and(|v| v == "1")
        {
            eprintln!("livepage production worker busy");
        }
    }

    fn request(&self, input: Value, files: Option<Site>) -> Result<Reply> {
        let (reply, result) = mpsc::sync_channel(1);
        let sender = if input.get("vue").is_some() && crate::vue::available() {
            self.0.vue.get_or_init(Self::start_vue)
        } else {
            self.0.sender.get_or_init(|| self.start())
        };
        sender
            .send(Job {
                idle_only: false,
                input,
                files,
                reply,
            })
            .map_err(|_| anyhow!("tool worker stopped"))?;
        result.recv().context("tool stopped before replying")?
    }
}

fn batch(
    root: &Path,
    script: &str,
    mut job: Job,
    rx: &mpsc::Receiver<Job>,
    layers: Option<&Layers>,
    deadline: Option<Duration>,
) -> Result<Option<Job>> {
    if job.idle_only {
        job.reply
            .send(Ok(Reply {
                restart: true,
                ..Reply::default()
            }))
            .map_err(|_| anyhow!("caller left"))?;
        return Ok(None);
    }
    // An idle eviction invalidates the graph. Never spawn a new process
    // to handle a speculative edit or load a new project configuration.
    if job.input.get("advance").is_some() {
        return Ok(None);
    }
    let workers = crate::limits::workers().to_string();
    // After an idle eviction, ask DevServer to resend the full snapshot.
    if script == "vite-dev.mjs" && job.input.get("changes").is_some() {
        job.reply
            .send(Err(
                std::io::Error::from(std::io::ErrorKind::BrokenPipe).into()
            ))
            .map_err(|_| anyhow!("caller left"))?;
        return Ok(None);
    }
    // A cache hit can decode a production release without starting Node.
    // Reserve spare compiler capacity only when we actually need a process.
    let _budget = if script == "vite-dev.mjs" || deadline.is_some() || job.input["preload"] == true
    {
        let slot = if script == "vite-dev.mjs" {
            crate::limits::Framework::acquire()
        } else {
            crate::limits::Framework::preload()
        };
        match slot {
            Ok(lease) => Some(lease),
            Err(error) => {
                job.reply
                    .send(Err(error))
                    .map_err(|_| anyhow!("caller left"))?;
                return Ok(None);
            }
        }
    } else {
        None
    };
    let slot = match layers.map(|l| l.lease(&mut job.input)).transpose() {
        Ok(value) => value,
        Err(error) => {
            job.reply
                .send(Err(error))
                .map_err(|_| anyhow!("caller left"))?;
            return Ok(None);
        }
    };
    // A separate stylesheet worker can overlap PostCSS with dependency
    // optimization. Reserve it only on an unconstrained local preview.
    if script == "vite-dev.mjs"
        && layers.is_none()
        && crate::limits::workers() >= 4
        && !crate::limits::pressure()
        && crate::limits::available_mib() >= 1536
    {
        job.input["parallelStyles"] = true.into();
    }
    let mut command = Command::new("node");
    // A retained development graph can outlive many browser origins.
    // Favor smaller V8 heaps for the standard sandbox reservation.
    let small_heap = crate::limits::Framework::budget_mib() <= 512;
    let custom_heap = std::env::var("NODE_OPTIONS")
        .is_ok_and(|s| s.contains("--max-semi-space-size") || s.contains("--max_semi_space_size"));
    if layers.is_some() && small_heap {
        command.arg("--optimize-for-size");
        if !custom_heap {
            command.arg("--max-semi-space-size=4");
        }
    } else if small_heap
        && !custom_heap
        && script == "tools.mjs"
        && (job.input["preload"] == true || job.files.is_some())
    {
        // Limit the young generation for Vite. Do not cap the old heap
        // needed to finish larger builds.
        // One-shot builds churn through thousands of short-lived module
        // objects. Keep the small sandbox limit for low-memory pods.
        crate::limits::monitor();
        if job.files.is_some()
            && job.input["preview"] == false
            && !crate::limits::pressure()
            && crate::limits::available_mib() >= 2048
        {
            command.arg("--max-semi-space-size=8");
        } else {
            command.arg("--max-semi-space-size=2");
        }
    }
    if let Some(cache) = std::env::var_os("LIVEPAGE_CACHE_DIR").filter(|dir| !dir.is_empty()) {
        command.env("LIVEPAGE_CACHE_DIR", std::path::absolute(cache)?);
    }
    let mut child = match command
        .env("RAYON_NUM_THREADS", &workers)
        .env("GOMAXPROCS", &workers)
        .arg(ROOT.join("scripts").join(script))
        .arg("--worker")
        .args((script == "tools.mjs").then_some("--site-bytes"))
        .env_remove("LIVEPAGE_TOKEN")
        .env_remove("LIVEPAGE_URL")
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => {
            job.reply
                .send(Err(err.into()))
                .map_err(|_| anyhow!("caller left"))?;
            return Ok(None);
        }
    };
    let mut input = child.stdin.take().context("missing tool input")?;
    let mut reader = BufReader::new(child.stdout.take().context("missing tool output")?);
    let mut build = build::Build::default();
    let mut first = true;
    let pending = loop {
        let request = |input: &mut std::process::ChildStdin,
                       reader: &mut BufReader<std::process::ChildStdout>|
         -> Result<Reply> {
            let mut line = match &job.files {
                Some(files) => build.encode(&job.input, files)?,
                None => serde_json::to_vec(&job.input)?,
            };
            line.push(b'\n');
            input.write_all(&line)?;
            Reply::read(reader)
        };
        // A foreground export that borrowed an idle worker has the same
        // deadline as a foreground export that started its own worker.
        let reply = if let Some(timeout) = deadline.filter(|_| !job.idle_only) {
            build::bounded(&mut child, timeout, || request(&mut input, &mut reader))
        } else {
            request(&mut input, &mut reader)
        };
        // The worker can decline a new build before loading its config. Send
        // that job to a fresh process before accepting the next request.
        if !first && script == "tools.mjs" && reply.as_ref().is_ok_and(|r| r.restart) {
            break Some(job);
        }
        let stopped = reply.is_err()
            || (deadline.is_some()
                && reply
                    .as_ref()
                    .is_ok_and(|r| r.error.is_some() || !r.retained))
            || (script == "vite-dev.mjs" && reply.as_ref().is_ok_and(|r| r.error.is_some()));
        let result = reply.and_then(Reply::checked);
        let idle_ms = match script {
            "vite-dev.mjs" if job.input["warm"] != true => None,
            "vite-dev.mjs" => Some(15000),
            "check.mjs" => Some(60000),
            "tools.mjs" if job.input["owner"].is_string() && job.input["preview"] == false => {
                Some(5000)
            }
            _ => Some(1500),
        };
        let advance = job.input.get("advance").is_some();
        if job.files.is_some() {
            let retained = result.as_ref().is_ok_and(|r| r.retained);
            build.remember(job.input, job.files.filter(|_| retained));
        } else {
            drop(job.input);
        }
        if (!advance && job.reply.send(result).is_err()) || stopped {
            break None;
        }
        let Some(next) = next_job(rx, idle_ms) else {
            break None;
        };
        first = false;
        job = next;
    };
    drop(input);
    // A rejected frame can leave the writer blocked on a full pipe.
    drop(reader);
    if deadline.is_some() {
        build::retire(&mut child)?;
    } else if child.wait()?.success()
        && let Some(slot) = slot
    {
        slot.recycle();
    }
    Ok(pending)
}

fn next_job(rx: &mpsc::Receiver<Job>, idle_ms: Option<u64>) -> Option<Job> {
    let Some(ms) = idle_ms else {
        return rx.recv().ok();
    };
    for _ in 0..ms / 250 {
        if crate::limits::pressure() {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(j) => return Some(j),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    None
}

// Keep one source index beside the live Vite worker. Most entries are shared
// Arc pointers. Only new bytes and tombstones cross the pipe after the first load.
pub struct DevServer {
    pub layers: Arc<Layers>,
    private: bool,
    worker: Tools,
    synced: std::sync::Mutex<Option<Overlay>>,
}
enum Update<'a> {
    Warm,
    Reset,
    Edit(Option<&'a str>),
}

impl DevServer {
    pub fn new(root: &Path, layers: Arc<Layers>) -> Self {
        Self {
            layers,
            private: false,
            worker: Tools::worker(root, "vite-dev.mjs"),
            synced: Default::default(),
        }
    }

    pub fn private(root: &Path, layers: Arc<Layers>) -> Self {
        Self {
            worker: Tools::configured(root, "vite-dev.mjs", Some(Arc::clone(&layers)), None),
            layers,
            private: true,
            synced: Default::default(),
        }
    }
    pub fn warm(self: &std::sync::Arc<Self>, files: Overlay) {
        let dev = std::sync::Arc::clone(self);
        thread::spawn(move || {
            if let Err(e) = dev.update(files, Update::Warm) {
                eprintln!("vite warmup: {e}");
            }
        });
    }
    pub fn sync(&self, files: Overlay, host: Option<&str>) -> Result<u16> {
        self.update(files, Update::Edit(host))
    }

    pub fn reset(&self) -> bool {
        self.private && self.update(Overlay::new(), Update::Reset).is_ok()
    }

    fn update(&self, files: Overlay, update: Update) -> Result<u16> {
        let mut synced = self
            .synced
            .lock()
            .map_err(|_| anyhow!("Vite state unavailable"))?;
        // An edit may have won the race against background startup.
        if matches!(update, Update::Warm) && synced.is_some() {
            return Ok(0);
        }
        let reset = matches!(update, Update::Reset);
        let host = match update {
            Update::Edit(host) => host,
            _ => None,
        };
        if reset && synced.is_none() {
            bail!("no active worker");
        }
        let boot = || {
            // Pooled workers receive their base through a mounted layer.
            // A local worker needs the whole tree only on boot or restart.
            let mut snapshot = serde_json::to_value(&files)?;
            let mut binary = Vec::new();
            if !self.private {
                let values = snapshot
                    .as_object_mut()
                    .ok_or_else(|| anyhow!("invalid overlay"))?;
                for (name, text) in &self.layers.files {
                    if !files.contains_key(name) {
                        values.insert(name.clone(), serde_json::json!(text));
                    }
                    if crate::assets::mime(name).is_some() {
                        binary.push(name);
                    }
                }
                values.retain(|_, data| !data.is_null());
            }
            let mut input = serde_json::json!({
                "binary":binary,"private":self.private,
                "host":host,"warm":matches!(update,Update::Warm)
            });
            input["files"] = snapshot;
            self.worker.run(input)
        };
        let result = if let Some(prev) = synced.take() {
            let (changes, added) = delta(Some(&self.layers), &prev, &files);
            match self
                .worker
                .run(serde_json::json!({"changes":changes,"added":added,"binary":[],"host":host,"reset":reset,"warm":reset}))
            {
                Err(error) if !reset && (error.is::<std::io::Error>() || error.is::<serde_json::Error>()) => {
                    boot()?
                }
                result => result?,
            }
        } else {
            boot()?
        };
        let port = result.parse()?;
        *synced = Some(files);
        Ok(port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vite_output_uses_utf8_byte_lengths_and_preserves_following_replies() -> Result<()> {
        let input = concat!(
            r#"{"siteBytes":[["empty",0],["🎨.js",6],["img.png",4]],"retained":true,"graph":true}"#,
            "\n界\n\"\0AAEC",
            "{\"site\":{\"small\":\"OK\"}}\n"
        );
        let mut reader = BufReader::with_capacity(2, input.as_bytes());
        let reply = Reply::read(&mut reader)?;
        assert!(reply.retained && reply.graph);
        let files = reply.site.context("missing files")?;
        assert_eq!(*files["empty"], "");
        assert_eq!(*files["🎨.js"], "界\n\"\0");
        assert_eq!(*files["img.png"], "AAEC");
        let next = Reply::read(&mut reader)?
            .site
            .context("missing next site")?;
        assert_eq!(*next["small"], "OK");
        Ok(())
    }

    #[test]
    fn vite_output_avoids_doubling_large_chunks() -> Result<()> {
        let size = (1 << 20) + 1;
        let mut input = format!("{}\n", serde_json::json!({"siteBytes":[["app.js",size]]}));
        input.push_str(&"x".repeat(size));
        let mut reader = BufReader::new(input.as_bytes());
        let site = Reply::read(&mut reader)?.site.context("missing site")?;
        assert_eq!(site["app.js"].len(), size);
        assert!(site["app.js"].capacity() < 2 << 20);
        Ok(())
    }

    #[test]
    fn vite_output_rejects_truncation_and_invalid_utf8() {
        for mut bytes in [
            &b"{\"siteBytes\":[[\"a\",2]]}\nx"[..],
            &b"{\"siteBytes\":[[\"a\",1]]}\n\xff"[..],
        ] {
            assert!(Reply::read(&mut bytes).is_err());
        }
    }

    #[test]
    fn cached_preparation_needs_no_worker_thread() {
        let tools = Tools::temporary(Path::new("."));
        assert!(tools.0.sender.get().is_none());
    }

    #[test]
    fn vue_edits_leave_the_vite_worker_free() -> Result<()> {
        if !crate::vue::available() {
            return Ok(());
        }
        let tools = Tools::new(Path::new("."));
        for text in ["first", "second"] {
            let output = tools.run(serde_json::json!({
                "vue": "App.vue",
                "source": format!("<template><p>{text}</p></template>")
            }))?;
            assert!(output.contains(text));
            assert!(tools.0.sender.get().is_none());
        }
        Ok(())
    }
}
