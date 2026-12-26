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
    let mut child = match Command::new("node")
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
        let stopped = reply.is_err();
        let result = reply.and_then(|reply| {
            if let Some(error) = reply.error {
                bail!("{error}")
            }
            reply.output.context("missing output")
        });
        if job.reply.send(result).is_err() || stopped {
            break;
        }
        let Ok(next) = rx.recv_timeout(Duration::from_millis(1500)) else {
            break;
        };
        job = next;
    }
    drop(input);
    child.wait()?;
    Ok(())
}
