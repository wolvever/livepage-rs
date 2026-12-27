// Keep framework tools warm during a burst. The Rust graph needs none for ordinary TSX edits.
use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{self, SyncSender},
    thread,
    time::Duration,
};

pub const ROOT: &str = env!("CARGO_MANIFEST_DIR");

struct Job {
    input: Value,
    reply: SyncSender<Result<String>>,
}

#[derive(Clone)]
pub struct Tools(SyncSender<Job>);

#[derive(Deserialize)]
struct Reply {
    output: Option<String>,
    error: Option<String>,
}

impl Tools {
    pub fn new(root: &Path) -> Self {
        Self::worker(root, "tools.mjs")
    }

    pub fn worker(root: &Path, script: &'static str) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Job>(0);
        let dir = root.to_owned();
        thread::spawn(move || {
            'worker: while let Ok(mut first) = rx.recv() {
                // Release the compiler heap after the edit burst. No idle Node
                // process or JS context is needed in a React-only workspace.
                let mut vue = crate::vue::Compiler::default();
                while crate::vue::available() && first.input.get("vue").is_some() {
                    let result = vue.compile(&first.input);
                    if first.reply.send(result).is_err() {
                        return;
                    }
                    match rx.recv_timeout(Duration::from_millis(1500)) {
                        Ok(next) => first = next,
                        Err(_) => continue 'worker,
                    }
                }
                drop(vue);
                if let Err(err) = batch(&dir, script, first, &rx) {
                    eprintln!("tools: {err}");
                }
            }
        });
        Self(tx)
    }

    pub fn run(&self, input: Value) -> Result<String> {
        let (reply, result) = mpsc::sync_channel(1);
        self.0
            .send(Job { input, reply })
            .map_err(|_| anyhow!("tool worker stopped"))?;
        result.recv().context("tool stopped before replying")?
    }
}

fn batch(root: &Path, script: &str, mut job: Job, rx: &mpsc::Receiver<Job>) -> Result<()> {
    let workers = crate::limits::workers().to_string();
    // After an idle eviction, ask DevServer to resend the full snapshot.
    if script == "vite-dev.mjs" && job.input.get("changes").is_some() {
        job.reply
            .send(Err(
                std::io::Error::from(std::io::ErrorKind::BrokenPipe).into()
            ))
            .map_err(|_| anyhow!("caller left"))?;
        return Ok(());
    }
    let _budget = if script == "vite-dev.mjs" {
        match crate::limits::Framework::acquire() {
            Ok(lease) => Some(lease),
            Err(error) => {
                job.reply
                    .send(Err(error))
                    .map_err(|_| anyhow!("caller left"))?;
                return Ok(());
            }
        }
    } else {
        None
    };
    let mut child = match Command::new("node")
        .env("RAYON_NUM_THREADS", &workers)
        .env("GOMAXPROCS", &workers)
        .arg(Path::new(ROOT).join("scripts").join(script))
        .arg("--worker")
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
            return Ok(());
        }
    };
    let mut input = child.stdin.take().context("missing tool input")?;
    let mut reader = BufReader::new(child.stdout.take().context("missing tool output")?);
    loop {
        let mut response = String::new();
        let mut request = || -> Result<Reply> {
            let mut line = serde_json::to_vec(&job.input)?;
            line.push(b'\n');
            input.write_all(&line)?;
            reader.read_line(&mut response)?;
            Ok(serde_json::from_str(&response)?)
        };
        let reply = request();
        let stopped = reply.is_err()
            || (script == "vite-dev.mjs" && reply.as_ref().is_ok_and(|r| r.error.is_some()));
        let result = reply.and_then(|reply| {
            if let Some(error) = reply.error {
                bail!("{error}")
            }
            reply.output.context("missing output")
        });
        if job.reply.send(result).is_err() || stopped {
            break;
        }
        let Some(next) = (if script == "vite-dev.mjs" {
            if job.input["warm"] == true {
                let mut next = None;
                for _ in 0..60 {
                    if crate::limits::pressure() {
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(j) => {
                            next = Some(j);
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
                next
            } else {
                rx.recv().ok()
            }
        } else {
            rx.recv_timeout(Duration::from_millis(1500)).ok()
        }) else {
            break;
        };
        job = next;
    }
    drop(input);
    child.wait()?;
    Ok(())
}

// Keep one source index beside the live Vite worker. Most entries are shared
// Arc pointers. Only new bytes and tombstones cross the pipe after the first load.
pub struct DevServer {
    private: bool,
    worker: Tools,
    synced: std::sync::Mutex<Option<crate::project::Site>>,
}
enum Update {
    Warm,
    Edit,
}

impl DevServer {
    pub fn new(root: &Path) -> Self {
        Self {
            private: false,
            worker: Tools::worker(root, "vite-dev.mjs"),
            synced: Default::default(),
        }
    }

    pub fn private(root: &Path) -> Self {
        Self {
            private: true,
            ..Self::new(root)
        }
    }
    pub fn warm(self: &std::sync::Arc<Self>, files: crate::project::Site) {
        let dev = std::sync::Arc::clone(self);
        thread::spawn(move || {
            if let Err(e) = dev.update(&files, Update::Warm) {
                eprintln!("vite warmup: {e}");
            }
        });
    }
    pub fn sync(&self, files: &crate::project::Site) -> Result<u16> {
        self.update(files, Update::Edit)
    }

    fn update(&self, files: &crate::project::Site, update: Update) -> Result<u16> {
        let mut synced = self
            .synced
            .lock()
            .map_err(|_| anyhow!("Vite state unavailable"))?;
        // An edit may have won the race against background startup.
        if matches!(update, Update::Warm) && synced.is_some() {
            return Ok(0);
        }
        let boot = || {
            let binary = files
                .keys()
                .filter(|p| crate::assets::mime(p).is_some())
                .collect::<Vec<_>>();
            self.worker
                .run(serde_json::json!({"files":files,"binary":binary,"private":self.private,"warm":matches!(update,Update::Warm)}))
        };
        let result = if let Some(prev) = synced.take() {
            let mut changes = serde_json::Map::new();
            for (name, text) in files {
                if prev
                    .get(name)
                    .is_none_or(|old| !std::sync::Arc::ptr_eq(old, text) && old != text)
                {
                    changes.insert(name.clone(), Value::String(text.as_ref().clone()));
                }
            }
            for name in prev.keys().filter(|name| !files.contains_key(*name)) {
                changes.insert(name.clone(), Value::Null);
            }
            match self.worker.run(serde_json::json!({"changes":changes})) {
                Err(error) if error.is::<std::io::Error>() || error.is::<serde_json::Error>() => {
                    boot()?
                }
                result => result?,
            }
        } else {
            boot()?
        };
        let port = result.parse()?;
        *synced = Some(files.clone());
        Ok(port)
    }
}
