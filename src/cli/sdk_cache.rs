// Only callers that pin the toolchain, dependencies and external build inputs
// can opt in. Local input changes still invalidate the result.
use super::*;
use crate::project::Site;
use std::sync::Arc;

pub(super) struct Cache {
    dir: PathBuf,
    name: String,
    id: blake3::Hash,
}

impl Cache {
    pub(super) fn open(root: &Path, target: &str, out: &str) -> Option<Self> {
        let pin = env::var("LIVEPAGE_SDK_REVISION").ok()?;
        if pin.is_empty() || !matches!(target, "expo-web" | "taro-h5" | "web" | "game") {
            return None;
        }
        let dir = crate::cache::directory(root).ok()?;
        let mut hash = blake3::Hasher::new();
        let mut public = crate::project::environment();
        if target == "taro-h5" {
            for (name, value) in env::vars_os() {
                if name.as_encoded_bytes().starts_with(b"TARO_APP_") {
                    public.insert(name.into_string().ok()?, value.into_string().ok()?);
                }
            }
            hash.update(b"taro-h5-tab-icons-v1");
        }
        hash.update(&serde_json::to_vec(&(pin, target, out, public)).ok()?);
        let dest = root.join(out);
        let mut stack = vec![root.to_owned()];
        let mut remaining = 64_u64 << 20;
        while let Some(folder) = stack.pop() {
            let mut list = fs::read_dir(folder)
                .ok()?
                .collect::<io::Result<Vec<_>>>()
                .ok()?;
            list.sort_by_key(|item| item.file_name());
            for item in list {
                let path = item.path();
                if path == dest
                    || matches!(
                        item.file_name().to_str()?,
                        "node_modules"
                            | ".git"
                            | ".livepage"
                            | ".expo"
                            | ".metro-cache"
                            | ".native-wind-cache"
                            | ".swc"
                    )
                {
                    continue;
                }
                let meta = item.metadata().ok()?;
                if meta.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !meta.is_file() {
                    return None;
                }
                let key = path.strip_prefix(root).ok()?.as_os_str().as_encoded_bytes();
                hash.update(&key.len().to_le_bytes()).update(key);
                // Some SDKs rewrite identical generated inputs on every build.
                remaining = remaining.checked_sub(meta.len())?;
                hash.update(blake3::hash(&fs::read(path).ok()?).as_bytes());
            }
        }
        Some(Self {
            dir,
            name: format!("sdk-{target}"),
            id: hash.finalize(),
        })
    }

    pub(super) fn restore(&self, dest: &Path) -> Result<bool> {
        let Some(files) = crate::prepared::read_bytes(&self.dir, &self.name, self.id) else {
            return Ok(false);
        };
        if files.is_empty()
            || files.keys().any(|s| {
                s.is_empty()
                    || s.contains('\\')
                    || !Path::new(s)
                        .components()
                        .all(|p| matches!(p, std::path::Component::Normal(_)))
            })
        {
            return Ok(false);
        }
        let parent = dest.parent().context("missing output parent")?;
        fs::create_dir_all(parent)?;
        let stage = tempfile::tempdir_in(parent)?;
        for (name, data) in files {
            let file = stage.path().join(name);
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(file, STANDARD.decode(data.as_bytes())?)?;
        }
        fs::rename(stage.path(), dest)?;
        Ok(true)
    }

    pub(super) fn save(&self, dest: &Path, paths: Vec<PathBuf>) -> Result<()> {
        let mut files = Site::new();
        for path in paths {
            let name = path
                .strip_prefix(dest)?
                .to_str()
                .context("invalid artifact name")?;
            files.insert(
                name.replace('\\', "/"),
                Arc::new(STANDARD.encode(fs::read(path)?)),
            );
        }
        crate::prepared::write(&self.dir, &self.name, self.id, &files)
    }
}
