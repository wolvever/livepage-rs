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
        // The Linux sandbox image installs Chrome Headless Shell without
        // the Playwright directory layout. Explicit "chrome" still wins.
        #[cfg(target_os = "linux")]
        for path in [
            "/opt/chrome-headless-shell/chrome-headless-shell-linux64/chrome-headless-shell",
            "/usr/bin/chrome-headless-shell",
        ] {
            if std::path::Path::new(path).is_file() {
                return Some(path.into());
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
    work: Work,
}

enum Work {
    Prime(Vec<Page>),
    Refresh,
    Check(Value, tokio::sync::oneshot::Sender<Result<Value>>),
}

// Keep ownership through startup, inspections and idle context eviction.
// Only the owner's close should schedule another template in a busy pool.
struct Slot {
    owner: Option<String>,
    ready: Option<u64>,
}
static SLOT: Mutex<Slot> = Mutex::new(Slot {
    owner: None,
    ready: None,
});
static WORKER: OnceLock<Option<mpsc::SyncSender<Option<Job>>>> = OnceLock::new();

pub fn ready(id: &str, revision: u64) -> bool {
    SLOT.lock()
        .is_ok_and(|s| s.ready == Some(revision) && s.owner.as_deref() == Some(id))
}

pub fn enabled() -> bool {
    !env::var("LIVEPAGE_BROWSER_WARM").is_ok_and(|s| s == "0")
}

pub fn warm() {
    if enabled() {
        worker();
    }
}

// Ordinary checkouts wait for an explicit inspection before mounting.
pub fn prime(load: impl FnOnce() -> Option<Page>) {
    prime_pool(load, Vec::new());
}

pub fn prime_pool(load: impl FnOnce() -> Option<Page>, standby: Vec<Page>) {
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
            work: Work::Prime(standby),
        }))
        .is_ok()
    {
        slot.owner = Some(id);
        slot.ready = None;
    }
}

// A save can overlap the agent's next round trip. Never start Chrome,
// take ownership, or block a writer to do this. A missed update follows
// the normal inspection path.
pub fn refresh(page: Page) {
    let Some(Some(tx)) = WORKER.get() else { return };
    if let Ok(mut slot) = SLOT.try_lock()
        && slot.ready.is_some()
        && slot.owner.as_deref() == Some(&page.id)
        && tx
            .try_send(Some(Job {
                page,
                work: Work::Refresh,
            }))
            .is_ok()
    {
        slot.ready = None;
    }
}

pub fn closed(id: &str) -> bool {
    if let Ok(mut slot) = SLOT.lock()
        && slot.owner.as_deref() == Some(id)
    {
        slot.owner = None;
        slot.ready = None;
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
        slot.ready = None;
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
                let mut last_job = Instant::now();
                let mut queued = None;
                loop {
                    let current = browser.as_ref().and_then(|b| b.active.page.as_ref());
                    if current.is_some_and(|page| *page.closed.borrow()) {
                        retire(&mut browser);
                        continue;
                    }
                    let timeout = if browser.as_ref().is_some_and(|b| b.active.interactive) {
                        // Agents need a short interval to read a receipt and plan the next step.
                        Duration::from_secs(30)
                    } else if browser.as_ref().is_some_and(|b| b.active.inspected) {
                        Duration::from_millis(if warm { 3500 } else { 1500 })
                    } else {
                        Duration::from_secs(15)
                    };
                    let trimming = browser.as_ref().is_some_and(|tab| !tab.spares.is_empty());
                    let idle = if trimming {
                        Duration::from_secs(1)
                    } else {
                        timeout.saturating_sub(last_job.elapsed())
                    };
                    let mut job = match queued.take().map_or_else(|| rx.recv_timeout(idle), Ok) {
                        Ok(Some(job)) => job,
                        Ok(None) => {
                            if crate::limits::pressure() {
                                retire(&mut browser);
                            }
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if trimming
                                && !crate::limits::pressure()
                                && let Some(tab) = browser.as_mut()
                            {
                                if (0..tab.spares.len()).rev().any(|i| tab.discard(i).is_err()) {
                                    browser = None;
                                    if let Ok(mut slot) = SLOT.lock() {
                                        slot.ready = None;
                                    }
                                }
                                continue;
                            }
                            last_job = Instant::now();
                            // Keep the unused template mounted until assignment. An
                            // inspected page can release its context independently
                            // of the shared process. Pressure always wins.
                            let keep = warm && !crate::limits::pressure();
                            if keep
                                && browser.as_ref().is_some_and(|b| {
                                    !b.active.inspected
                                        && b.active.page.as_ref().is_none_or(|page| {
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
                    // A check often follows a FULL save immediately. Apply the
                    // patch with that check in one browser turn. Preserve FIFO
                    // order for other owners, revisions and wakeups.
                    if matches!(job.work, Work::Refresh)
                        && let Ok(next) = rx.recv_timeout(Duration::from_millis(2))
                    {
                        match next {
                            Some(check)
                                if job.page.id == check.page.id
                                    && Arc::ptr_eq(&job.page.frame, &check.page.frame)
                                    && matches!(&check.work, Work::Check(q, tx)
                                    if !tx.is_closed() && q.get("steps").is_none()
                                    && q["reload"] != true && q["screenshot"] != true) =>
                            {
                                job = check;
                            }
                            other => queued = Some(other),
                        }
                    }
                    let Job { page, work } = job;
                    let refresh = matches!(work, Work::Refresh);
                    let (query, reply, standby) = match work {
                        Work::Check(query, tx) => (query, Some(tx), Vec::new()),
                        Work::Prime(pages) => (Value::Null, None, pages),
                        Work::Refresh => (Value::Null, None, Vec::new()),
                    };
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
                        slot.ready = None;
                    }
                    let result = (|| {
                        ensure!(
                            !crate::limits::pressure(),
                            "browser paused under memory pressure"
                        );
                        if refresh {
                            if let Some(tab) = browser.as_mut() {
                                tab.refresh(page)?;
                            }
                            return Ok(Value::Null);
                        }
                        if browser.is_none() {
                            browser = Some(Tab::open(&exe)?)
                        }
                        let tab = browser.as_mut().context("browser unavailable")?;
                        tab.inspect(page, &query, standby)
                    })();
                    // A crop can fail after actions have already updated the page.
                    // Keep the tab available when the clip itself is invalid.
                    if result.as_ref().is_err_and(|err| !err.is::<InvalidCrop>()) {
                        browser = None
                    }
                    // Publish readiness before answering. Never resurrect a
                    // closed workspace or overwrite a newer reservation.
                    if let Some(page) = browser.as_ref().and_then(|tab| tab.active.page.as_ref())
                        && let Ok(mut slot) = SLOT.lock()
                        && slot.owner.as_deref() == Some(&page.id)
                    {
                        slot.ready = (!*page.closed.borrow()).then_some(page.frame.revision);
                    }
                    last_job = Instant::now();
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

pub fn can_stage(count: usize) -> bool {
    static SHELL: OnceLock<bool> = OnceLock::new();
    enabled()
        && !crate::limits::pressure()
        && crate::limits::workers() >= count
        && crate::limits::available_mib()
            >= crate::limits::browser_budget(224).saturating_mul(count as u64)
        && *SHELL.get_or_init(|| {
            cfg!(target_os = "linux")
                && executable().is_some_and(|path| path.ends_with("chrome-headless-shell"))
        })
}

pub async fn inspect(page: Page, query: Value) -> Result<Value> {
    let tx =
        worker().context("install Chrome or Chromium Headless Shell for sandbox inspection")?;
    let (send, recv) = tokio::sync::oneshot::channel();
    tx.try_send(Some(Job {
        page,
        work: Work::Check(query, send),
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
    Replies(u64),
    Document,
}

impl WaitFor {
    // The three target setup replies may arrive out of order. Consume
    // each id once, without losing network events between replies.
    fn replied(&mut self, last: u64, id: u64) -> bool {
        let Self::Replies(mask) = self else {
            return false;
        };
        let Some(offset) = last.checked_sub(id).filter(|&i| i < 64) else {
            return false;
        };
        let bit = 1 << offset;
        let pending = *mask & bit != 0;
        *mask &= !bit;
        pending
    }
}

#[test]
fn setup_waits_for_each_reply() {
    let mut wait = WaitFor::Replies(0b111);
    assert!(wait.replied(105, 105));
    assert!(!wait.replied(105, 105));
    assert!(!wait.replied(105, 102));
    assert!(wait.replied(105, 103));
    assert!(!matches!(wait, WaitFor::Replies(0)));
    assert!(wait.replied(105, 104));
    assert!(matches!(wait, WaitFor::Replies(0)));
}

struct Tab {
    child: Child,
    _dir: tempfile::TempDir,
    pipe: BufReader<UnixStream>,
    seq: u64,
    browser: Value,
    active: Target,
    spares: Vec<Target>,
}

#[derive(Default)]
struct Target {
    session: Value,
    context: Value,
    errors: Vec<String>,
    page: Option<Page>,
    staged: Option<Instant>,
    inspected: bool,
    interactive: bool,
    viewport: [u32; 2],
}

impl Target {
    fn owns(&self, page: &Page) -> bool {
        self.page.as_ref().is_some_and(|p| p.id == page.id)
    }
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
            browser: Value::Null,
            active: Target::default(),
            spares: Vec::new(),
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
        self.active.errors.clear();
        self.active.page = None;
        self.active.inspected = false;
        self.active.interactive = false;
        self.active.session = Value::Null;
        if !self.active.context.is_null() {
            self.call(
                "Target.disposeBrowserContext",
                json!({"browserContextId":self.active.context}),
            )?;
        }
        self.active.context = Value::Null;
        Ok(())
    }

    fn metrics(size: [u32; 2]) -> Value {
        json!({"width":size[0],"height":size[1],"deviceScaleFactor":1,"mobile":false})
    }

    fn resize(&mut self, size: [u32; 2]) -> Result<()> {
        if self.active.viewport != size {
            self.call("Emulation.setDeviceMetricsOverride", Self::metrics(size))?;
            self.active.viewport = size;
        }
        Ok(())
    }

    fn reset(&mut self, size: [u32; 2]) -> Result<()> {
        self.active.context = self.call(
            "Target.createBrowserContext",
            json!({"disposeOnDetach":true}),
        )?["browserContextId"]
            .take();
        let target = self.call(
            "Target.createTarget",
            json!({"browserContextId":self.active.context,"url":"about:blank"}),
        )?;
        self.active.session = self.call(
            "Target.attachToTarget",
            json!({"targetId":target["targetId"],"flatten":true}),
        )?["sessionId"]
            .take();
        // These independent commands must all succeed before navigation.
        self.commands([
            ("Emulation.setDeviceMetricsOverride", Self::metrics(size)),
            (
                "Network.enable",
                json!({"maxTotalBufferSize":0,"maxResourceBufferSize":0}),
            ),
            ("Page.enable", json!({})),
        ])?;
        self.active.viewport = size;
        self.active.errors.clear();
        Ok(())
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.commands([(method, params)])
    }

    fn commands<const N: usize>(&mut self, commands: [(&str, Value); N]) -> Result<Value> {
        const { assert!(N > 0 && N < 64) }
        let mut buf = Vec::with_capacity(160 * N);
        for (method, params) in commands {
            self.seq += 1;
            let mut cmd = json!({"id":self.seq,"method":method,"params":params});
            if !self.active.session.is_null() {
                cmd["sessionId"] = self.active.session.clone()
            }
            serde_json::to_writer(&mut buf, &cmd)?;
            buf.push(0);
        }
        self.pipe.get_mut().write_all(&buf)?;
        self.read(WaitFor::Replies((1 << N) - 1))
    }

    fn read(&mut self, mut until: WaitFor) -> Result<Value> {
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
            // DevTools emits several events per resource. Only response
            // status and DOM readiness are consumed. Unknown layouts still
            // take the JSON path so no command reply can be lost.
            if let Some(event) = data.strip_prefix(br#"{"method":""#)
                && (event.starts_with(b"Network.") || event.starts_with(b"Page."))
                && !event.starts_with(br#"Network.responseReceived""#)
                && !event.starts_with(br#"Page.domContentEventFired""#)
            {
                continue;
            }
            let mut msg: Value = serde_json::from_slice(&data)?;
            if msg["id"]
                .as_u64()
                .is_some_and(|id| until.replied(self.seq, id))
            {
                ensure!(
                    msg.get("error").is_none(),
                    "browser: {}",
                    msg["error"]["message"]
                );
                if matches!(until, WaitFor::Replies(0)) {
                    return Ok(msg["result"].take());
                }
                continue;
            }
            let target = if msg["sessionId"] == self.active.session {
                if matches!(until, WaitFor::Document)
                    && msg["method"] == "Page.domContentEventFired"
                {
                    return Ok(Value::Null);
                }
                &mut self.active
            } else if let Some(target) = self
                .spares
                .iter_mut()
                .find(|t| msg["sessionId"] == t.session)
            {
                target
            } else {
                continue;
            };
            if msg["method"] == "Network.responseReceived" && target.errors.len() < 12 {
                let r = &msg["params"]["response"];
                if let Some(status) = r["status"].as_u64().filter(|s| *s >= 400)
                    && let Some(url) = r["url"]
                        .as_str()
                        .and_then(|s| s.parse::<axum::http::Uri>().ok())
                {
                    target.errors.push(format!(
                        "{status} {}",
                        url.path().chars().take(250).collect::<String>()
                    ));
                }
            }
        }
    }

    fn navigate(&mut self, page: &Page) -> Result<()> {
        self.active.errors.clear();
        let url = format!("http://{}/?sandbox=1", page.host);
        let nav = self.call("Page.navigate", json!({"url":url}))?;
        ensure!(nav["errorText"].is_null(), "navigation failed");
        self.read(WaitFor::Document)?;
        Ok(())
    }

    // Only wait for the outer document. The iframe can evaluate the Vite
    // entry while Chrome handles inspections of the current workspace.
    fn stage(&mut self, page: Page) -> Result<()> {
        self.spares.push(std::mem::take(&mut self.active));
        let result = (|| {
            self.reset([1280, 720])?;
            ensure!(!*page.closed.borrow(), "workspace closed");
            self.navigate(&page)?;
            self.active.page = Some(page);
            self.active.staged = Some(Instant::now());
            Ok(())
        })();
        let old = self.spares.last_mut().context("missing active target")?;
        std::mem::swap(&mut self.active, old);
        if result.is_err() {
            self.discard(self.spares.len() - 1)?;
        }
        result
    }

    fn discard(&mut self, index: usize) -> Result<()> {
        std::mem::swap(&mut self.active, &mut self.spares[index]);
        let result = self.park();
        self.active = self.spares.swap_remove(index);
        result
    }

    // Push only a contiguous text change into an already inspected Vite
    // page. A skipped revision may need new imports or a full reload.
    fn refresh(&mut self, page: Page) -> Result<()> {
        let Some(old) = self.active.page.as_ref() else {
            return Ok(());
        };
        if !self.active.inspected
            || old.id != page.id
            || !old.frame.vite
            || old.frame.dev_port.is_some()
            || old.frame.revision.checked_add(1) != Some(page.frame.revision)
            || old.frame.entry != page.frame.entry
            || !Arc::ptr_eq(&old.frame.vendor, &page.frame.vendor)
        {
            return Ok(());
        }
        let patch = crate::server::update(&page.frame.entry, &page.frame, Some(&old.frame), None);
        let mut timing = crate::profile::Startup::start();
        let expr = format!("globalThis.livepageCheck(null,{patch})");
        self.active.errors.clear();
        let msg = self.call(
            "Runtime.evaluate",
            json!({"expression":expr,"awaitPromise":true,"returnByValue":true}),
        )?;
        timing.mark("chrome-refresh");
        if msg["result"]["value"]["revision"] == page.frame.revision {
            self.active.page = Some(page);
        }
        Ok(())
    }

    fn inspect(&mut self, page: Page, query: &Value, standby: Vec<Page>) -> Result<Value> {
        let mut timing = crate::profile::Startup::start();
        if let Some(i) = self.spares.iter().position(|t| t.owns(&page)) {
            self.park()?;
            self.active = self.spares.swap_remove(i);
            timing.mark("chrome-handoff");
        }
        // A failed checkout, a slow lease, or a change in available
        // resources can make a speculative load unnecessary.
        for index in (0..self.spares.len()).rev() {
            let target = &self.spares[index];
            if target.page.as_ref().is_none_or(|p| *p.closed.borrow())
                || target
                    .staged
                    .is_some_and(|t| t.elapsed() >= Duration::from_secs(1))
                || query.is_null() && !standby.iter().any(|p| target.owns(p))
            {
                self.discard(index)?;
            }
        }
        let same = self.active.owns(&page);
        let mut patch = String::new();
        let load = if !same || query["reload"] == true {
            true
        } else if let Some(old) = &self.active.page
            && !Arc::ptr_eq(&old.frame, &page.frame)
        {
            if old.frame.entry == page.frame.entry
                && (old.frame.site.is_none() && page.frame.site.is_none()
                    || old.frame.vite
                        // Apply the change and inspect it in one browser call.
                        // A gap may have changed imports or styles as well.
                        && old.frame.revision.checked_add(1) == Some(page.frame.revision)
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
                self.active.errors.clear();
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
            if !self.active.context.is_null() {
                self.park()?
            }
            self.reset(size)?;
            timing.mark("chrome-context");
        } else {
            self.resize(size)?;
        }
        if load {
            self.navigate(&page)?;
            timing.mark("chrome-document");
        }
        let warm_template = page.template && page.frame.revision == 0;
        self.active.page = Some(page);
        if query.is_null() && !warm_template {
            return Ok(Value::Null);
        }
        if query.is_null() {
            for spare in standby {
                if !*spare.closed.borrow()
                    && can_stage(self.spares.len() + 2)
                    && !self.spares.iter().any(|t| t.owns(&spare))
                    && let Err(e) = self.stage(spare)
                {
                    eprintln!("browser standby: {e}");
                }
            }
        }
        if query.is_null() {
            timing.mark("chrome-standby");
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
        self.active.inspected = true;
        self.active.interactive |= result["started"] == true;
        if query["screenshot"] == true && result.get("error").is_none() {
            self.capture(&mut result)?;
        }
        result["browser"] = self.browser.clone();
        if !self.active.errors.is_empty() {
            result["ok"] = json!(false);
            if let Some(items) = result["issues"].as_array_mut() {
                items.extend(self.active.errors.iter().cloned().map(Value::String));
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
        let beyond = !within("x", width, self.active.viewport[0])
            || !within("y", height, self.active.viewport[1]);
        // A full viewport needs no clip override. Leave fractional crops and
        // taller documents on the explicit bounds path.
        let full = clip["x"].as_f64() == Some(0.)
            && clip["y"].as_f64() == Some(0.)
            && clip["width"].as_f64() == Some(f64::from(self.active.viewport[0]))
            && clip["height"].as_f64() == Some(f64::from(self.active.viewport[1]));
        let mut params = json!({"format":"png","captureBeyondViewport":beyond,
                                "optimizeForSpeed":width * height <= 1_000_000.});
        if !full {
            params["clip"] = clip;
        }
        let mut image = self.call("Page.captureScreenshot", params)?;
        ensure!(image["data"].is_string(), "missing screenshot");
        result["png"] = image["data"].take();
        Ok(())
    }
}
