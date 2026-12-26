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

static PRESSURE: AtomicBool = AtomicBool::new(false);

static FREE: AtomicU64 = AtomicU64::new(u64::MAX);

pub fn available_mib() -> u64 {
    FREE.load(Ordering::Relaxed) >> 20
}

// Retain the current state between the two thresholds to avoid repeated
// shutdown and relaunch when memory use fluctuates around one limit.
fn threshold(current: u64, limit: u64) -> Option<bool> {
    if current >= limit.saturating_sub(limit / 8) {
        Some(true)
    } else if current < limit.saturating_sub(limit / 4) {
        Some(false)
    } else {
        None
    }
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
        let sample = move || {
            if let Some(current) = read("memory.current") {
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
pub struct Framework;
impl Framework {
    pub fn acquire() -> anyhow::Result<Self> {
        let budget = configured("LIVEPAGE_FRAMEWORK_MIB").unwrap_or(512);
        let limit = configured("LIVEPAGE_MAX_FRAMEWORKS").unwrap_or_else(|| workers().min(4));
        anyhow::ensure!(
            !pressure() && available_mib() >= budget as u64,
            "insufficient memory for framework worker"
        );
        FRAMEWORKS
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < limit).then_some(active + 1)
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
    fn reads_fractional_pod_cpu_and_hysteresis() {
        assert_eq!(quota("max 100000"), None);
        assert_eq!(quota("25000 100000"), Some(1));
        assert_eq!(quota("150000 100000"), Some(2));
        assert_eq!(quota("123 0"), None);
        assert_eq!(threshold(875, 1000), Some(true));
        assert_eq!(threshold(800, 1000), None);
        assert_eq!(threshold(749, 1000), Some(false));
    }
}
