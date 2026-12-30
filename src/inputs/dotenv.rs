// Never feed raw dotenv bytes to the reusable checkout index. Only public
// assignments travel with the source cache, including when shipped to a pod.
use crate::{
    project::{ClientMode, Site},
    volume as fs,
};
use anyhow::{Result, ensure};
use std::{collections::BTreeMap, path::Path};

pub const FILES: [&str; 6] = [
    ".env",
    ".env.local",
    ".env.development",
    ".env.development.local",
    ".env.production",
    ".env.production.local",
];

#[derive(Clone, Copy)]
pub enum Client {
    Vite,
    Taro,
}

pub fn capture(files: &mut Site, path: &Path, name: &str) -> Result<()> {
    if let Some(public) = read(path, name, Client::Vite)? {
        files.insert(name.to_owned(), public.into());
    }
    Ok(())
}

pub fn read(path: &Path, name: &str, client: Client) -> Result<Option<String>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    ensure!(meta.len() <= 1 << 20, "{name} exceeds 1 MiB");
    let text = fs::read_to_string(path)?;
    let mut public = String::new();
    assignments(&text, client, |key, raw| {
        public.push_str(key);
        public.push('=');
        public.push_str(raw);
        public.push('\n');
    });
    Ok((!public.is_empty()).then_some(public))
}

// Consume entire quoted assignments, including multiline private values.
// Preserve the quotes for Vite's own loader. Strip comments before caching.
fn assignments(mut input: &str, client: Client, mut emit: impl FnMut(&str, &str)) {
    input = input.trim_start_matches('\u{feff}');
    while !input.is_empty() {
        let current = input;
        let (line, next) = input.split_once('\n').unwrap_or((input, ""));
        input = next;
        let line = line.trim_start();
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim_end();
        if !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        {
            continue;
        }
        let raw = raw.trim_start();
        let value = if let Some(quote @ ('"' | '\'' | '\x60')) = raw.chars().next() {
            let rest = &current[current.find('\n').unwrap_or(current.len()) - raw.len()..];
            let mut escaped = false;
            let Some((end, _)) = rest.char_indices().skip(1).find(|&(_, c)| {
                let close = c == quote && !escaped;
                escaped = c == '\\' && !escaped;
                close
            }) else {
                break;
            };
            input = rest[end + 1..]
                .split_once('\n')
                .map_or("", |(_, tail)| tail);
            &rest[..=end]
        } else {
            raw.split_once('#')
                .map_or(raw, |(value, _)| value)
                .trim_end()
        };
        if key.starts_with("VITE_")
            || (matches!(client, Client::Taro) && key.starts_with("TARO_APP_"))
        {
            emit(key, value);
        }
    }
}

pub fn values(files: &Site, mode: &ClientMode<'_>) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    let mode = if matches!(mode, ClientMode::Preview) {
        &FILES[2..4]
    } else {
        &FILES[4..]
    };
    for &file in FILES[..2].iter().chain(mode) {
        if let Some(text) = files.get(file) {
            assignments(text, Client::Vite, |key, raw| {
                let value = match raw.as_bytes().first() {
                    Some(b'"') => raw[1..raw.len() - 1]
                        .replace("\\n", "\n")
                        .replace("\\r", "\r"),
                    Some(b'\'' | b'\x60') => raw[1..raw.len() - 1].to_owned(),
                    _ => raw.to_owned(),
                };
                values.insert(key.to_owned(), value);
            });
        }
    }
    values.extend(crate::project::environment());
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_assignments_cross_the_cache_boundary() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join(".env");
        fs::write(
            &path,
            "\u{feff}export VITE_ABC = 'a#b' # private\r\nPRIVATE=\"private\nVITE_FAKE=private\n\"\nVITE_EMPTY=\nVITE_MORE=x#private\n",
        )?;
        let mut files = Site::new();
        capture(&mut files, &path, ".env")?;
        assert_eq!(
            files[".env"].as_str(),
            "VITE_ABC='a#b'\nVITE_EMPTY=\nVITE_MORE=x\n"
        );
        Ok(())
    }
}
