// A private DevTools pipe for the sandbox's disposable browser. No debugging
// port, extension, profile reuse or access to the user's installed sessions.
use crate::project::Frame;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

fn executable() -> Option<PathBuf> {
    let mode = env::var("LIVEPAGE_BROWSER").unwrap_or_default();
    let mac_chrome = PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
    // macOS Headless Shell can answer DOM queries but stalls on compositor frames.
    if cfg!(target_os = "macos") && mode != "shell" && mac_chrome.is_file() {
        return Some(mac_chrome);
    }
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
    ["/usr/bin/google-chrome", "/usr/bin/chromium"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

pub struct Page {
    pub host: String,
    pub id: String,
    pub template: bool,
    pub closed: tokio::sync::watch::Receiver<bool>,
    pub frame: Arc<Frame>,
}

struct Job {
    page: Page,
    query: Value,
    reply: Option<tokio::sync::oneshot::Sender<Result<Value>>>,
}

// Keep ownership through startup, inspections and idle context eviction.
// Only the owner's close should schedule another template in a busy pool.
struct Slot {
    owner: Option<String>,
    ready: bool,
}
static SLOT: Mutex<Slot> = Mutex::new(Slot {
    owner: None,
    ready: false,
});
static WORKER: OnceLock<Option<mpsc::SyncSender<Option<Job>>>> = OnceLock::new();

pub fn ready(id: &str) -> bool {
    SLOT.lock()
        .is_ok_and(|s| s.ready && s.owner.as_deref() == Some(id))
}

pub fn enabled() -> bool {
    !env::var("LIVEPAGE_BROWSER_WARM").is_ok_and(|s| s == "0")
}

pub fn warm() {
    if enabled() {
        worker();
    }
}

// Use one renderer for the service. Only a shared template may mount
// during warmup. Ordinary checkouts wait for an explicit inspection.
pub fn prime(load: impl FnOnce() -> Option<Page>) {
    let Ok(mut slot) = SLOT.lock() else { return };
    if slot.owner.is_some() || !enabled() || crate::limits::pressure() {
        return;
    }
    let Some(page) = load() else { return };
    let Some(tx) = worker() else { return };
    let id = page.id.clone();
    if tx
        .try_send(Some(Job {
            page,
            query: Value::Null,
            reply: None,
        }))
        .is_ok()
    {
        slot.owner = Some(id);
        slot.ready = false;
    }
}

pub fn closed(id: &str) -> bool {
    if let Ok(mut slot) = SLOT.lock()
        && slot.owner.as_deref() == Some(id)
    {
        slot.owner = None;
        // A queued or running load will check the closed flag itself.
        // Leave the other queue entry free for the next reservation.
        if slot.ready {
            slot.ready = false;
            release();
        }
        return true;
    }
    false
}

// A wakeup is a hint. A different page may already own the browser by the
// time the worker reads it. Always recheck the current page and pressure.
pub fn release() {
    if let Some(Some(tx)) = WORKER.get() {
        drop(tx.try_send(None));
    }
}

fn retire(browser: &mut Option<Tab>) {
    if let Ok(mut slot) = SLOT.lock() {
        slot.ready = false;
    }
    if !enabled()
        || crate::limits::pressure()
        || browser.as_mut().is_some_and(|tab| tab.park().is_err())
    {
        *browser = None;
    }
}

fn worker() -> Option<&'static mpsc::SyncSender<Option<Job>>> {
    WORKER
        .get_or_init(|| {
            let exe = executable()?;
            // Allow a warmup and one waiting request. A slow page cannot grow the queue.
            let (tx, rx) = mpsc::sync_channel::<Option<Job>>(2);
            thread::spawn(move || {
                let warm = enabled();
                let dom_only = cfg!(target_os = "macos") && exe.ends_with("chrome-headless-shell");
                let mut browser = if warm && !crate::limits::pressure() {
                    Tab::open(&exe).ok()
                } else {
                    None
                };
                loop {
                    let current = browser.as_ref().and_then(|b| b.page.as_ref());
                    if current.is_some_and(|page| *page.closed.borrow()) {
                        retire(&mut browser);
                        continue;
                    }
                    let timeout = if browser.as_ref().is_some_and(|b| b.interactive) {
                        // Agents need a short interval to read a receipt and plan the next step.
                        Duration::from_secs(30)
                    } else if browser.as_ref().is_some_and(|b| b.inspected) {
                        Duration::from_millis(if warm { 3500 } else { 1500 })
                    } else {
                        Duration::from_secs(15)
                    };
                    let job = match rx.recv_timeout(timeout) {
                        Ok(Some(job)) => job,
                        Ok(None) => {
                            if crate::limits::pressure() {
                                retire(&mut browser);
                            }
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // Keep the unused template mounted until assignment. An
                            // inspected page can release its context independently
                            // of the shared process. Pressure always wins.
                            let keep = warm && !crate::limits::pressure();
                            if keep
                                && browser.as_ref().is_some_and(|b| {
                                    !b.inspected
                                        && b.page.as_ref().is_none_or(|page| {
                                            page.template && !*page.closed.borrow()
                                        })
                                })
                            {
                                continue;
                            }
                            retire(&mut browser);
                            continue;
                        }
                    };
                    let Job { page, query, reply } = job;
                    if reply.as_ref().is_some_and(|tx| tx.is_closed()) {
                        continue;
                    }
                    if dom_only && query["screenshot"] == true {
                        if let Some(reply) = reply {
                            let message =
                                "macOS screenshots need full Chrome. Use LIVEPAGE_BROWSER=chrome";
                            drop(reply.send(Err(anyhow::anyhow!(message))));
                        }
                        continue;
                    }
                    if let Ok(mut slot) = SLOT.lock() {
                        // A checkout can fail while Chrome is starting. Never
                        // navigate to an origin after its listener was released.
                        if *page.closed.borrow() {
                            if let Some(reply) = reply {
                                drop(reply.send(Err(anyhow::anyhow!("workspace closed"))));
                            }
                            continue;
                        }
                        if slot.owner.as_deref() != Some(&page.id) {
                            // A real inspection supersedes a queued warmup.
                            if reply.is_none() {
                                continue;
                            }
                            slot.owner = Some(page.id.clone());
                        }
                        slot.ready = false;
                    }
                    let result = (|| {
                        ensure!(
                            !crate::limits::pressure(),
                            "browser paused under memory pressure"
                        );
                        if browser.is_none() {
                            browser = Some(Tab::open(&exe)?)
                        }
                        let tab = browser.as_mut().context("browser unavailable")?;
                        tab.inspect(page, &query)
                    })();
                    // A crop can fail after actions have already updated the page.
                    // Keep the tab available when the clip itself is invalid.
                    if result.as_ref().is_err_and(|err| !err.is::<InvalidCrop>()) {
                        browser = None
                    }
                    // Publish readiness before answering. Never resurrect a
                    // closed workspace or overwrite a newer reservation.
                    if let Some(page) = browser.as_ref().and_then(|tab| tab.page.as_ref())
                        && let Ok(mut slot) = SLOT.lock()
                        && slot.owner.as_deref() == Some(&page.id)
                    {
                        slot.ready = !*page.closed.borrow();
                    }
                    if let Some(reply) = reply {
                        // A disconnected caller must not stop the shared worker.
                        drop(reply.send(result));
                    } else if let Err(error) = result {
                        eprintln!("browser warmup: {error}");
                    }
                }
            });
            Some(tx)
        })
        .as_ref()
}

pub async fn inspect(page: Page, query: Value) -> Result<Value> {
    let tx =
        worker().context("install Chrome or Chromium Headless Shell for sandbox inspection")?;
    let (send, recv) = tokio::sync::oneshot::channel();
    tx.try_send(Some(Job {
        page,
        query,
        reply: Some(send),
    }))
    .map_err(|_| anyhow::anyhow!("browser busy"))?;
    tokio::time::timeout(Duration::from_secs(35), recv)
        .await
        .context("browser timeout")?
        .context("browser stopped")?
}

#[derive(Debug)]
struct InvalidCrop;

impl std::fmt::Display for InvalidCrop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("screenshot exceeds 8 megapixels or has empty bounds")
    }
}

impl std::error::Error for InvalidCrop {}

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
    page: Option<Page>,
    inspected: bool,
    interactive: bool,
    viewport: [u32; 2],
}

impl Drop for Tab {
    fn drop(&mut self) {
        // Close the lifetime pipe before waiting for the supervisor.
        drop(self.child.stdin.take());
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
        let mut timing = crate::profile::Startup::start();
        let shell = exe.ends_with("chrome-headless-shell");
        let reserve = if shell { 96 } else { 224 };
        ensure!(
            crate::limits::available_mib() >= crate::limits::browser_budget(reserve),
            "insufficient memory for Chrome"
        );
        // Keep disposable Chrome profile churn out of the macOS search index.
        let dir = tempfile::Builder::new().suffix(".noindex").tempdir()?;
        let (parent, child) = UnixStream::pair()?;
        parent.set_read_timeout(Some(Duration::from_secs(12)))?;
        parent.set_write_timeout(Some(Duration::from_secs(3)))?;
        // Chrome can survive DevTools EOF during startup. The shell watches a
        // separate stdin for service exit (including SIGKILL). The full-duplex
        // socket on stdout supplies Chrome's control descriptors 3 and 4.
        let mut supervisor = Command::new("/bin/sh");
        // Chromium also leaves socket and fetch directories in TMPDIR on
        // service exit. Keep them inside the disposable profile when the
        // resulting socket name fits Linux's 108-byte sun_path.
        #[cfg(target_os = "linux")]
        if dir.path().as_os_str().len() + "/org.chromium.Chromium.XXXXXX/SingletonSocket".len()
            < 108
        {
            supervisor.env("TMPDIR", dir.path());
        }
        let process = supervisor
            .args([
                "-c",
                r#"
                profile=$1
                shift
                "$@" 3<&1 4>&1 </dev/null >/dev/null &
                browser=$!
                exec >/dev/null
                read -r _
                kill "$browser" 2>/dev/null
                wait "$browser"
                # The network service can flush files just after Chrome exits.
                # Allow it to finish before unlinking the private directory.
                /bin/sleep 0.1
                /bin/rm -rf -- "$profile"
                "#,
                "livepage",
            ])
            .arg(dir.path())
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
                "--incognito",
                "--disable-sync",
                "--no-startup-window",
                "--renderer-process-limit=1",
                "--disk-cache-size=1",
                "--media-cache-size=1",
            ])
            .args(include_str!("../scripts/chrome.args").split_ascii_whitespace())
            .arg(format!("--user-data-dir={}", dir.path().display()))
            .env_remove("LIVEPAGE_TOKEN")
            .env_remove("LIVEPAGE_URL")
            .stdin(Stdio::piped())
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
            page: None,
            inspected: false,
            interactive: false,
            viewport: [0; 2],
        };
        let version = tab.call("Browser.getVersion", json!({}))?;
        tab.browser = json!(
            version["product"]
                .as_str()
                .unwrap_or_default()
                .split('/')
                .next_back()
        );
        timing.mark("chrome-launch");
        Ok(tab)
    }

    fn park(&mut self) -> Result<()> {
        self.errors.clear();
        self.page = None;
        self.inspected = false;
        self.interactive = false;
        self.session = Value::Null;
        if !self.context.is_null() {
            self.call(
                "Target.disposeBrowserContext",
                json!({"browserContextId":self.context}),
            )?;
        }
        self.context = Value::Null;
        Ok(())
    }

    fn resize(&mut self, size: [u32; 2]) -> Result<()> {
        if self.viewport != size {
            self.call(
                "Emulation.setDeviceMetricsOverride",
                json!({"width":size[0],"height":size[1],"deviceScaleFactor":1,"mobile":false}),
            )?;
            self.viewport = size;
        }
        Ok(())
    }

    fn reset(&mut self, size: [u32; 2]) -> Result<()> {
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
        self.viewport = [0; 2];
        self.resize(size)?;
        self.call(
            "Network.enable",
            json!({"maxTotalBufferSize":0,"maxResourceBufferSize":0}),
        )?;
        self.call("Page.enable", json!({}))?;
        self.errors.clear();
        Ok(())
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

    fn inspect(&mut self, page: Page, query: &Value) -> Result<Value> {
        let mut timing = crate::profile::Startup::start();
        let same = self.page.as_ref().is_some_and(|old| old.id == page.id);
        let mut patch = String::new();
        let load = if !same || query["reload"] == true {
            true
        } else if let Some(old) = &self.page
            && !Arc::ptr_eq(&old.frame, &page.frame)
        {
            if old.frame.entry == page.frame.entry
                && (old.frame.site.is_none() && page.frame.site.is_none()
                    || old.frame.vite
                        && old.frame.dev_port.is_none()
                        && page
                            .frame
                            .site
                            .as_deref()
                            .is_some_and(crate::prepared::binding::active))
                && Arc::ptr_eq(&old.frame.vendor, &page.frame.vendor)
            {
                patch.push(',');
                patch.push_str(&crate::server::update(
                    &page.frame.entry,
                    &page.frame,
                    Some(&old.frame),
                    None,
                ));
                self.errors.clear();
                false
            } else {
                true
            }
        } else {
            false
        };
        let size = query
            .get("viewport")
            .map(|v| serde_json::from_value::<[u32; 2]>(v.clone()))
            .transpose()?
            .unwrap_or([1280, 720]);
        if !same {
            if !self.context.is_null() {
                self.park()?
            }
            self.reset(size)?;
            timing.mark("chrome-context");
        } else {
            self.resize(size)?;
        }
        if load {
            self.errors.clear();
            let url = format!("http://{}/?sandbox=1", page.host);
            let nav = self.call("Page.navigate", json!({"url":url}))?;
            ensure!(nav["errorText"].is_null(), "navigation failed");
            self.read(WaitFor::Document)?;
            timing.mark("chrome-document");
        }
        let warm_template = page.template && page.frame.revision == 0;
        self.page = Some(page);
        if query.is_null() && !warm_template {
            return Ok(Value::Null);
        }
        let expr = format!("globalThis.livepageCheck({query}{patch})");
        let mut msg = self.call(
            "Runtime.evaluate",
            json!({"expression":expr,"awaitPromise":true,"returnByValue":true}),
        )?;
        timing.mark("chrome-inspect");
        let mut result = msg["result"]["value"].take();
        ensure!(
            result.is_object() && result["revision"].is_u64(),
            "page did not mount"
        );
        // Keep the longer first-use timeout until a real request arrives.
        if query.is_null() {
            return Ok(Value::Null);
        }
        self.inspected = true;
        self.interactive |= result["started"] == true;
        if query["screenshot"] == true && result.get("error").is_none() {
            self.capture(&mut result)?;
        }
        result["browser"] = self.browser.clone();
        if !self.errors.is_empty() {
            result["ok"] = json!(false);
            if let Some(items) = result["issues"].as_array_mut() {
                items.extend(self.errors.iter().cloned().map(Value::String));
            }
        }
        Ok(result)
    }

    fn capture(&mut self, result: &mut Value) -> Result<()> {
        let mut clip = result
            .as_object_mut()
            .and_then(|obj| obj.remove("clip"))
            .context("missing screenshot bounds")?;
        let width = clip["width"].as_f64().unwrap_or_default().ceil();
        let height = clip["height"].as_f64().unwrap_or_default().ceil();
        ensure!(
            width > 0.
                && height > 0.
                && width <= 16384.
                && height <= 16384.
                && width * height <= 8_000_000.,
            InvalidCrop
        );
        clip["scale"] = json!(1);
        // Beyond-viewport capture forces additional layout work in Chrome.
        // Keep the normal viewport for small in-frame crops.
        let within = |key: &str, size: f64, edge: u32| {
            clip[key]
                .as_f64()
                .is_some_and(|p| p >= 0. && p + size <= f64::from(edge))
        };
        let beyond =
            !within("x", width, self.viewport[0]) || !within("y", height, self.viewport[1]);
        let mut image = self.call(
            "Page.captureScreenshot",
            json!({"format":"png","clip":clip,"captureBeyondViewport":beyond,
                   "optimizeForSpeed":width * height <= 1_000_000.}),
        )?;
        ensure!(image["data"].is_string(), "missing screenshot");
        result["png"] = image["data"].take();
        Ok(())
    }
}
