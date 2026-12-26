// A private DevTools pipe for the sandbox's disposable browser. No debugging
// port, extension, profile reuse or access to the user's installed sessions.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

fn executable() -> Option<PathBuf> {
    let mode = env::var("LIVEPAGE_BROWSER").unwrap_or_default();
    if mode != "chrome" {
        let cache = env::var_os("PLAYWRIGHT_BROWSERS_PATH")
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME").map(|h| {
                    PathBuf::from(h).join(if cfg!(target_os = "macos") {
                        "Library/Caches/ms-playwright"
                    } else {
                        ".cache/ms-playwright"
                    })
                })
            });
        if let Some(cache) = cache
            && let Ok(entries) = fs::read_dir(cache)
        {
            let dir = if cfg!(target_os = "macos") {
                if cfg!(target_arch = "aarch64") {
                    "chrome-headless-shell-mac-arm64"
                } else {
                    "chrome-headless-shell-mac-x64"
                }
            } else {
                "chrome-headless-shell-linux64"
            };
            if let Some(p) = entries
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("chromium_headless_shell-")
                })
                .map(|e| e.path().join(dir).join("chrome-headless-shell"))
                .filter(|p| p.is_file())
                .max()
            {
                return Some(p);
            }
        }
        if mode == "shell" {
            return None;
        }
    }
    [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

type Job = (Value, mpsc::Sender<Result<Value>>);
static READY: AtomicBool = AtomicBool::new(false);

pub fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}

static WORKER: OnceLock<Option<mpsc::Sender<Job>>> = OnceLock::new();

fn worker() -> Option<&'static mpsc::Sender<Job>> {
    WORKER
        .get_or_init(|| {
            let exe = executable()?;
            let (tx, rx) = mpsc::channel::<Job>();
            thread::spawn(move || {
                let warm = enabled();
                let mut last_reply = Instant::now();
                let mut prepared = warm.then(|| Tab::open(&exe)).and_then(Result::ok);
                loop {
                    READY.store(prepared.is_some(), Ordering::Relaxed);
                    let job = if prepared.is_some() && !warm {
                        // Creating a clean context is part of the idle window.
                        let left = Duration::from_millis(1500).saturating_sub(last_reply.elapsed());
                        match rx.recv_timeout(left) {
                            Ok(job) => job,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                READY.store(false, Ordering::Relaxed);
                                prepared = None;
                                continue;
                            }
                            Err(_) => break,
                        }
                    } else if let Ok(job) = rx.recv() {
                        job
                    } else {
                        break;
                    };
                    READY.store(false, Ordering::Relaxed);
                    let (input, reply) = job;
                    let mut tab = match prepared.take().map_or_else(|| Tab::open(&exe), Ok) {
                        Ok(tab) => tab,
                        Err(e) => {
                            if reply.send(Err(e)).is_err() {
                                break;
                            }
                            continue;
                        }
                    };
                    let result = tab.inspect(&input);
                    let reusable = result.is_ok();
                    last_reply = Instant::now();
                    if reply.send(result).is_err() {
                        break;
                    }
                    if reusable {
                        prepared = tab.reset().ok()
                    }
                }
            });
            Some(tx)
        })
        .as_ref()
}

fn enabled() -> bool {
    env::var("LIVEPAGE_BROWSER_WARM").is_ok_and(|v| v == "1")
}

pub fn warm() {
    if enabled() {
        worker();
    }
}

pub fn inspect(input: &Value) -> Option<Result<Value>> {
    let tx = worker()?;
    let (send, recv) = mpsc::channel();
    if tx.send((input.clone(), send)).is_err() {
        return Some(Err(anyhow::anyhow!("browser stopped")));
    }
    Some(
        recv.recv_timeout(Duration::from_secs(35))
            .context("browser unavailable")
            .and_then(|r| r),
    )
}

enum WaitFor {
    Response,
    Document,
}

struct Tab {
    child: Child,
    _dir: tempfile::TempDir,
    pipe: BufReader<UnixStream>,
    seq: u64,
    session: Value,
    context: Value,
    browser: Value,
    errors: Vec<String>,
}

impl Drop for Tab {
    fn drop(&mut self) {
        // Closing the pipe also closes Chrome if the server itself exits.
        drop(self.pipe.get_ref().shutdown(std::net::Shutdown::Both));
        for _ in 0..25 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        drop(self.child.kill());
        drop(self.child.wait());
    }
}
impl Tab {
    fn open(exe: &std::path::Path) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let (parent, child) = UnixStream::pair()?;
        parent.set_read_timeout(Some(Duration::from_secs(12)))?;
        parent.set_write_timeout(Some(Duration::from_secs(3)))?;
        // Chrome expects its control streams on file descriptors 3 and 4.
        // All arguments, including the binary path, are passed positionally.
        let process = Command::new("/bin/sh")
            .args([
                "-c",
                r#"exec "$@" 3<&0 4>&1 </dev/null >/dev/null"#,
                "livepage",
            ])
            .arg(exe)
            .args([
                "--headless",
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-field-trial-config",
                "--disable-component-extensions-with-background-pages",
                "--disable-component-update",
                "--disable-features=MediaRouter,OptimizationHints,NetworkTimeServiceQuerying,AimEnabled,PreconnectToSearch",
                "--no-service-autorun",
                "--use-mock-keychain",
                "--enable-automation",
                "--disable-extensions",
                "--disable-default-apps",
                "--disable-sync",
                "--no-startup-window",
                "--disable-gpu-compositing",
                "--disable-gpu-shader-disk-cache",
                "--num-raster-threads=1",
                "--disk-cache-size=1",
                "--media-cache-size=1",
                "--enable-low-end-device-mode",
                "--js-flags=--optimize-for-size",
            ])
            .arg(format!("--user-data-dir={}", dir.path().display()))
            .env_remove("LIVEPAGE_TOKEN")
            .env_remove("LIVEPAGE_URL")
            .stdin(Stdio::from(OwnedFd::from(child.try_clone()?)))
            .stdout(Stdio::from(OwnedFd::from(child)))
            .stderr(Stdio::null())
            .spawn()?;
        let mut tab = Self {
            child: process,
            _dir: dir,
            pipe: BufReader::new(parent),
            seq: 0,
            session: Value::Null,
            context: Value::Null,
            browser: Value::Null,
            errors: Vec::new(),
        };
        let version = tab.call("Browser.getVersion", json!({}))?;
        tab.browser = json!(
            version["product"]
                .as_str()
                .unwrap_or_default()
                .split('/')
                .next_back()
        );
        tab.reset()
    }

    fn reset(mut self) -> Result<Self> {
        self.session = Value::Null;
        if !self.context.is_null() {
            self.call(
                "Target.disposeBrowserContext",
                json!({"browserContextId":self.context}),
            )?;
        }
        self.context = self.call(
            "Target.createBrowserContext",
            json!({"disposeOnDetach":true}),
        )?["browserContextId"]
            .take();
        let target = self.call(
            "Target.createTarget",
            json!({"browserContextId":self.context,"url":"about:blank"}),
        )?;
        self.session = self.call(
            "Target.attachToTarget",
            json!({"targetId":target["targetId"],"flatten":true}),
        )?["sessionId"]
            .take();
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width":1280,"height":720,"deviceScaleFactor":1,"mobile":false}),
        )?;
        self.call(
            "Network.enable",
            json!({"maxTotalBufferSize":0,"maxResourceBufferSize":0}),
        )?;
        self.call("Page.enable", json!({}))?;
        self.call(
            "Runtime.evaluate",
            json!({"expression":"document.readyState"}),
        )?;
        self.errors.clear();
        Ok(self)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.seq += 1;
        let mut cmd = json!({"id":self.seq,"method":method,"params":params});
        if !self.session.is_null() {
            cmd["sessionId"] = self.session.clone()
        }
        let mut line = serde_json::to_vec(&cmd)?;
        line.push(0);
        self.pipe.get_mut().write_all(&line)?;
        self.read(WaitFor::Response)
    }

    fn read(&mut self, until: WaitFor) -> Result<Value> {
        let start = Instant::now();
        let mut data = Vec::new();
        loop {
            ensure!(
                start.elapsed() < Duration::from_secs(12),
                "browser timed out"
            );
            data.clear();
            self.pipe.by_ref().take(8 << 20).read_until(0, &mut data)?;
            ensure!(
                data.pop() == Some(0),
                "browser closed or response too large"
            );
            let mut msg: Value = serde_json::from_slice(&data)?;
            if matches!(until, WaitFor::Response) && msg["id"] == self.seq {
                ensure!(
                    msg.get("error").is_none(),
                    "browser: {}",
                    msg["error"]["message"]
                );
                return Ok(msg["result"].take());
            }
            if msg["sessionId"] != self.session {
                continue;
            }
            if matches!(until, WaitFor::Document) && msg["method"] == "Page.domContentEventFired" {
                return Ok(Value::Null);
            }
            if msg["method"] == "Network.responseReceived" && self.errors.len() < 12 {
                let r = &msg["params"]["response"];
                if let Some(status) = r["status"].as_u64().filter(|s| *s >= 400)
                    && let Some(url) = r["url"]
                        .as_str()
                        .and_then(|s| s.parse::<axum::http::Uri>().ok())
                {
                    self.errors.push(format!(
                        "{status} {}",
                        url.path().chars().take(250).collect::<String>()
                    ));
                }
            }
        }
    }

    fn inspect(&mut self, input: &Value) -> Result<Value> {
        let nav = self.call("Page.navigate", json!({"url":input["url"]}))?;
        ensure!(nav["errorText"].is_null(), "navigation failed");
        self.read(WaitFor::Document)?;
        let expr = format!("globalThis.livepageCheck({})", input["query"]);
        let mut msg = self.call(
            "Runtime.evaluate",
            json!({"expression":expr,"awaitPromise":true,"returnByValue":true}),
        )?;
        let mut result = msg["result"]["value"].take();
        ensure!(
            result.is_object() && result["revision"].is_u64(),
            "page did not mount"
        );
        result["browser"] = self.browser.clone();
        if !self.errors.is_empty() {
            result["ok"] = json!(false);
            if let Some(items) = result["issues"].as_array_mut() {
                items.extend(self.errors.drain(..).map(Value::String));
            }
        }
        Ok(result)
    }
}
