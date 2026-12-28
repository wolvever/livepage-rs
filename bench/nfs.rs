// Application-level NFS cost model for the template benchmark. This is
// compiled only into a benchmark binary. No mount or network is required.
use serde::Serialize;
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

const META: Duration = Duration::from_millis(20);
const BYTES_PER_SEC: u64 = 5_000_000;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    metadata: u64,
    by_op: BTreeMap<&'static str, u64>,
    reads: u64,
    read_bytes: u64,
    writes: u64,
    write_bytes: u64,
}

fn data_time(bytes: u64) -> Duration {
    Duration::from_nanos(bytes * (1_000_000_000 / BYTES_PER_SEC))
}

struct Mount {
    roots: [PathBuf; 2],
    delay: bool,
    counts: Mutex<Counts>,
    // Transfers queue on one link. Independent metadata calls may overlap.
    free: Mutex<Instant>,
}

static MOUNT: OnceLock<Mount> = OnceLock::new();

pub fn init() -> anyhow::Result<()> {
    let Some(dir) = env::var_os("LIVEPAGE_NFS_ROOT") else {
        return Ok(());
    };
    // The CLI resolves the checkout, but a snapshot may still use the mount alias.
    let alias = std::path::absolute(dir)?;
    let root = alias.canonicalize()?;
    anyhow::ensure!(root.is_dir(), "expected a benchmark directory");
    let delay = match env::var("LIVEPAGE_NFS_MODE").as_deref() {
        Ok("delay") => true,
        Ok("count") => false,
        _ => anyhow::bail!("set LIVEPAGE_NFS_MODE to count or delay"),
    };
    MOUNT.get_or_init(|| Mount {
        roots: [root, alias],
        delay,
        counts: Mutex::default(),
        free: Mutex::new(Instant::now()),
    });
    Ok(())
}

fn mount(path: &Path) -> Option<&'static Mount> {
    let m = MOUNT.get()?;
    let absolute;
    let path = if path.is_absolute() {
        path
    } else {
        absolute = std::path::absolute(path).ok()?;
        &absolute
    };
    m.roots.iter().any(|dir| path.starts_with(dir)).then_some(m)
}

// On hosts that coalesce timers a single 20 ms sleep can take 30 ms.
// Approach the deadline with shorter sleeps. Never spin on a busy pod.
fn wait_until(end: Instant) {
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        thread::sleep(if left > Duration::from_micros(300) {
            left / 2
        } else {
            left
        });
    }
}

pub fn meta(path: &Path, op: &'static str) {
    if let Some(m) = mount(path) {
        {
            let mut c = m.counts.lock().unwrap_or_else(|e| e.into_inner());
            c.metadata += 1;
            *c.by_op.entry(op).or_default() += 1;
        }
        if m.delay {
            wait_until(Instant::now() + META);
        }
    }
}

pub enum Direction {
    Read,
    Write,
}

pub fn transfer(path: &Path, direction: Direction, n: usize) {
    if n == 0 {
        return;
    }
    let Some(m) = mount(path) else { return };
    let n = n as u64;
    {
        let mut c = m.counts.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(direction, Direction::Write) {
            c.writes += 1;
            c.write_bytes += n;
        } else {
            c.reads += 1;
            c.read_bytes += n;
        }
    }
    if m.delay {
        let end = {
            let mut free = m.free.lock().unwrap_or_else(|e| e.into_inner());
            *free = (*free).max(Instant::now()) + data_time(n);
            *free
        };
        wait_until(end);
    }
}

pub fn report(stage: &str) {
    if let Some(m) = MOUNT.get() {
        let c = std::mem::take(&mut *m.counts.lock().unwrap_or_else(|e| e.into_inner()));
        let mut out = serde_json::json!(c);
        out["stage"] = stage.into();
        out["delay"] = m.delay.into();
        out["serialNs"] = serde_json::json!(
            u128::from(c.metadata) * META.as_nanos()
                + data_time(c.read_bytes + c.write_bytes).as_nanos()
        );
        eprintln!("livepage-io {out}");
    }
}

macro_rules! operation {
    ($name:ident,$kind:literal,$ty:ty) => {
        pub fn $name(path: impl AsRef<Path>) -> io::Result<$ty> {
            let path = path.as_ref();
            meta(path, $kind);
            fs::$name(path)
        }
    };
}
operation!(metadata, "stat", fs::Metadata);
operation!(symlink_metadata, "lstat", fs::Metadata);
operation!(read_dir, "list", fs::ReadDir);
operation!(create_dir_all, "mkdir", ());
operation!(canonicalize, "resolve", PathBuf);
operation!(remove_file, "remove", ());

pub fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> io::Result<()> {
    let path = path.as_ref();
    let data = data.as_ref();
    meta(path, "create");
    fs::write(path, data)?;
    transfer(path, Direction::Write, data.len());
    Ok(())
}

pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    meta(to.as_ref(), "publish");
    fs::rename(from, to)
}

pub fn try_exists(path: &Path) -> io::Result<bool> {
    meta(path, "lookup");
    path.try_exists()
}
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    meta(path, "open");
    let bytes = fs::read(path)?;
    transfer(path, Direction::Read, bytes.len());
    Ok(bytes)
}
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    String::from_utf8(read(path)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.utf8_error()))
}
pub struct Reader<'a>(pub fs::File, pub &'a Path);
impl Read for Reader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = self.0.read(buf)?;
        transfer(self.1, Direction::Read, len);
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::volume;

    #[test]
    fn transfer_cost_uses_decimal_megabytes() {
        assert_eq!(data_time(0), Duration::ZERO);
        assert_eq!(data_time(1), Duration::from_nanos(200));
        assert_eq!(data_time(5_000_000), Duration::from_secs(1));
    }

    #[test]
    fn metadata_is_fixed_and_concurrent_reads_and_writes_share_one_link() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let parent = tmp.path().canonicalize()?;
        let root = parent.join("mount");
        fs::create_dir(&root)?;
        let empty = root.join("empty");
        let input = root.join("input");
        let output = root.join("output");
        let data = vec![123u8; 500_000];
        fs::write(&empty, [])?;
        fs::write(&input, &data)?;
        let mount = MOUNT.get_or_init(|| Mount {
            roots: [root.clone(), parent.join("alias")],
            delay: true,
            counts: Mutex::default(),
            free: Mutex::new(Instant::now()),
        });
        assert!(super::mount(&parent.join("alias/input")).is_some());
        // A sibling with the same string prefix remains local.
        assert!(!volume::present(&parent.join("mount-local")));
        for path in [&empty, &input, &output] {
            let start = Instant::now();
            assert_eq!(volume::is_file(path), path != &output);
            assert!(start.elapsed() >= Duration::from_millis(20));
        }
        let start = Instant::now();
        thread::scope(|scope| -> anyhow::Result<()> {
            let reader = scope.spawn(|| volume::read(&input));
            volume::publish(&output, &[&data], volume::Publish::New)?;
            assert_eq!(reader.join().unwrap()?, data);
            Ok(())
        })?;
        assert!(start.elapsed() >= Duration::from_millis(200));
        assert_eq!(fs::read(&output)?, data);
        {
            let c = mount.counts.lock().unwrap();
            assert_eq!(c.metadata, 7);
            assert_eq!(c.by_op["stat"], 3);
            assert_eq!((c.reads, c.writes), (1, 1));
            assert_eq!((c.read_bytes, c.write_bytes), (500_000, 500_000));
        }
        let err = volume::publish(&output, &[b"replacement"], volume::Publish::New).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(output)?, data);
        Ok(())
    }
}
