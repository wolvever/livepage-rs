// One budget per service, including all listeners in a template pool.
use std::{
    env, fs,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

fn configured(key: &str) -> Option<usize> {
    env::var(key).ok()?.parse().ok().filter(|n| *n > 0)
}

fn quota(text: &str) -> Option<usize> {
    let mut fields = text.split_ascii_whitespace();
    let budget = fields.next()?.parse::<usize>().ok()?;
    let period = fields.next()?.parse::<usize>().ok()?;
    (period != 0).then(|| budget.div_ceil(period).max(1))
}

pub fn workers() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let cores = thread::available_parallelism().map_or(1, usize::from);
        let cpu = fs::read_to_string("/sys/fs/cgroup/cpu.max")
            .ok()
            .and_then(|s| quota(&s))
            .unwrap_or(cores);
        configured("LIVEPAGE_WORKERS")
            .unwrap_or(8)
            .min(cores)
            .min(cpu)
            .clamp(1, 32)
    })
}

pub fn workspaces() -> usize {
    configured("LIVEPAGE_MAX_WORKSPACES")
        .unwrap_or(4096)
        .min(tokio::sync::Semaphore::MAX_PERMITS)
}

// Linux can wait for a grace period when accept4 grows a shared file
// table, even on a nonblocking listener. Size it for one batch and the
// browser before starting any threads. Never change the process limit.
#[cfg(target_os = "linux")]
pub fn reserve_listeners() {
    use rustix::process::{Resource, getrlimit};
    let limit = getrlimit(Resource::Nofile).current.unwrap_or(u64::MAX);
    let desired = workspaces().min(1024) + 32;
    if let Ok(fd) = i32::try_from(limit.saturating_sub(1).min(desired as u64))
        && fd >= 64
    {
        // A temporary duplicate grows the table without occupying a port.
        // If unavailable, normal listener admission still checks capacity.
        drop(rustix::io::fcntl_dupfd_cloexec(std::io::stdout(), fd));
    }
}

static PRESSURE: AtomicBool = AtomicBool::new(false);

static CAPACITY: AtomicU64 = AtomicU64::new(u64::MAX);
static FREE: AtomicU64 = AtomicU64::new(u64::MAX);

pub fn available_mib() -> u64 {
    FREE.load(Ordering::Relaxed) >> 20
}

// Retain the current state between the two thresholds to avoid repeated
// shutdown and relaunch when memory use fluctuates around one limit.
fn threshold(current: u64, limit: u64) -> Option<bool> {
    let high = limit.saturating_sub(limit / 8);
    // Leave the same reserve on small pods. On larger ones, releasing
    // one default framework budget is enough to leave the high state.
    let gap = (limit / 8).min(512 << 20);
    if current >= high {
        Some(true)
    } else if current < high.saturating_sub(gap) {
        Some(false)
    } else {
        None
    }
}

// Dependency installs can fill the cgroup with clean page cache. Count
// only inactive file pages, excluding mapped and dirty data. If accounting
// is incomplete, use the full memory.current value for admission.
fn reclaimable(stat: &str) -> Option<u64> {
    let mut fields = [
        ("inactive_file", None),
        ("file", None),
        ("shmem", None),
        ("file_mapped", None),
        ("file_dirty", None),
        ("file_writeback", None),
    ];
    for line in stat.lines() {
        let (key, value) = line.split_once(' ')?;
        if let Some((_, bytes)) = fields.iter_mut().find(|(name, _)| *name == key) {
            *bytes = Some(value.trim().parse::<u64>().ok()?);
        }
    }
    let [inactive, file, shared, mapped, dirty, writing] = fields.map(|(_, n)| n);
    Some(
        inactive?
            .min(file?.saturating_sub(shared?))
            .saturating_sub(mapped?)
            .saturating_sub(dirty?)
            .saturating_sub(writing?),
    )
}

// Sample off the request path. A single atomic load is sufficient for admission.
pub fn monitor() {
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        let read = |name: &str| {
            fs::read_to_string(format!("/sys/fs/cgroup/{name}"))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()
        };
        let Some(limit) = ["memory.max", "memory.high"]
            .into_iter()
            .filter_map(read)
            .min()
        else {
            return;
        };
        CAPACITY.store(limit >> 20, Ordering::Release);
        let sample = move || {
            if let Some(current) = read("memory.current") {
                let current = if current >= limit.saturating_sub(limit / 4)
                    && let Ok(stat) = fs::read_to_string("/sys/fs/cgroup/memory.stat")
                    && let Some(cached) = reclaimable(&stat)
                {
                    current.saturating_sub(cached)
                } else {
                    current
                };
                FREE.store(limit.saturating_sub(current), Ordering::Relaxed);
                if let Some(high) = threshold(current, limit) {
                    let prior = PRESSURE.swap(high, Ordering::Relaxed);
                    if high && !prior {
                        #[cfg(unix)]
                        crate::inspector::release();
                    }
                }
            }
        };
        sample();
        thread::spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(250));
                sample();
            }
        });
    });
}

pub fn pressure() -> bool {
    PRESSURE.load(Ordering::Relaxed)
}

// A worker stays warm for its live session. Reserve a slot before spawning it.
// Never close an active browser's HMR channel to admit another workspace.
static FRAMEWORKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn browser_budget(default: usize) -> u64 {
    configured("LIVEPAGE_BROWSER_MIB").unwrap_or(default) as u64
}

pub fn small_page(site: &crate::project::Site) -> bool {
    site.len() <= 64 && site.values().map(|s| s.len()).sum::<usize>() <= 4 << 20
}

pub fn can_warm(site: &crate::project::Site) -> bool {
    // Large code-split apps can allocate more than a GiB on the first
    // dependency crawl. Only start them when a real edit requires Vite.
    if !env::var("LIVEPAGE_VITE_WARM").is_ok_and(|v| v == "1") || !small_page(site) {
        return false;
    }
    let browser = browser_budget(224);
    let framework = configured("LIVEPAGE_FRAMEWORK_MIB").unwrap_or(512);
    !pressure() && available_mib() >= browser.saturating_add(framework as u64)
}

// Concurrent starts may all see the same memory.current sample. Bound
// the number of leases by the pod limit as well as current headroom.
fn capacity(total: u64, reserve: u64, per_worker: u64) -> u64 {
    total.saturating_sub(reserve) / per_worker
}

pub struct Framework;
impl Framework {
    pub fn budget_mib() -> usize {
        configured("LIVEPAGE_FRAMEWORK_MIB").unwrap_or(512)
    }

    pub fn acquire() -> anyhow::Result<Self> {
        Self::reserve(0)
    }

    // A speculative compiler must leave room for the actual editor.
    pub fn preload() -> anyhow::Result<Self> {
        Self::reserve(1)
    }

    fn reserve(spare: usize) -> anyhow::Result<Self> {
        let budget = Self::budget_mib();
        let limit = configured("LIVEPAGE_MAX_FRAMEWORKS").unwrap_or_else(|| workers().min(4));
        anyhow::ensure!(
            !pressure() && available_mib() / budget as u64 > spare as u64,
            "insufficient memory for framework worker"
        );
        let reserve = if env::var("LIVEPAGE_BROWSER_WARM").is_ok_and(|v| v == "0") {
            0
        } else {
            browser_budget(224)
        };
        let slots = capacity(CAPACITY.load(Ordering::Acquire), reserve, budget as u64);
        FRAMEWORKS
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active + spare < limit && ((active + spare) as u64) < slots).then_some(active + 1)
            })
            .map_err(|_| {
                anyhow::anyhow!("framework worker limit reached, stop an unused preview")
            })?;
        Ok(Self)
    }
}
impl Drop for Framework {
    fn drop(&mut self) {
        FRAMEWORKS.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keep_dirty_mapped_and_active_pages_in_the_budget() {
        let stats = "file 620\nshmem 40\nfile_mapped 30\nfile_writeback 10\nfile_dirty 20\ninactive_file 450\n";
        assert_eq!(reclaimable(stats), Some(390));
        assert_eq!(reclaimable(&stats.replace("450", "700")), Some(520));
        assert_eq!(reclaimable(&stats.replace("450", "10")), Some(0));
        assert_eq!(reclaimable(&stats.replace("file_dirty", "missing")), None);
        assert_eq!(reclaimable("inactive_file 500"), None);
    }

    #[test]
    fn reads_fractional_pod_cpu_and_hysteresis() {
        assert_eq!(capacity(1024, 224, 512), 1);
        assert_eq!(capacity(1024, 0, 512), 2);
        assert_eq!(capacity(128, 224, 512), 0);
        assert_eq!(quota("max 100000"), None);
        assert_eq!(quota("25000 100000"), Some(1));
        assert_eq!(quota("150000 100000"), Some(2));
        assert_eq!(quota("123 0"), None);
        assert_eq!(threshold(875, 1000), Some(true));
        assert_eq!(threshold(800, 1000), None);
        assert_eq!(threshold(749, 1000), Some(false));
        let mib = 1 << 20;
        assert_eq!(threshold(7168 * mib, 8192 * mib), Some(true));
        assert_eq!(threshold(6656 * mib, 8192 * mib), None);
        assert_eq!(threshold(6400 * mib, 8192 * mib), Some(false));
        assert_eq!(threshold(1550 * mib, 2048 * mib), None);
    }
}
