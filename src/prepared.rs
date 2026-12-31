// Reuse the compiled preview until an edit needs the development server.
// Do not put /site/ URLs into a release archive.
pub mod binding;
pub mod component;
pub(crate) mod document;
mod factories;
pub(crate) mod namespace;
mod refresh;
pub(crate) mod rewrite;
use crate::project::{Project, Site};
use crate::volume as fs;
use anyhow::{Result, ensure};
use std::path::Path;

const LIMIT: u64 = 64 << 20;
const SITE: &[u8] = b"LPS1";

pub(crate) fn key_with_vite(
    root: &Path,
    entry: &str,
    files: &Site,
    vite: &[u8],
) -> Option<blake3::Hash> {
    let mut hash = blake3::Hasher::new();
    hash.update(&entry.len().to_le_bytes())
        .update(entry.as_bytes());
    hash.update(vite);
    hash.update(b"production-graph-v2");
    hash.update(include_bytes!("../scripts/site.mjs"));
    hash.update(include_bytes!("../scripts/incremental.mjs"));
    hash.update(include_bytes!("../scripts/bindings.mjs"));
    hash.update(include_bytes!("../scripts/precompile.mjs"));
    hash.update(include_bytes!("../scripts/vite-api.mjs"));
    hash.update(std::env::var("NODE_ENV").unwrap_or_default().as_bytes());
    hash.update(include_bytes!("../scripts/snapshot.mjs"));
    let deps = fs::canonicalize(root.join("node_modules")).ok()?;
    if !files.keys().any(|k| {
        matches!(
            k.as_str(),
            "pnpm-lock.yaml" | "package-lock.json" | "yarn.lock" | "bun.lock"
        )
    }) {
        return None;
    }
    hash.update(deps.as_os_str().as_encoded_bytes());
    hash.update(&serde_json::to_vec(&crate::project::environment()).ok()?);
    for (name, data) in files {
        for part in [name.as_bytes(), data.as_bytes()] {
            hash.update(&part.len().to_le_bytes()).update(part);
        }
    }
    Some(hash.finalize())
}

pub(crate) fn write(dir: &Path, name: &str, id: blake3::Hash, files: &Site) -> Result<()> {
    // Length-prefixed strings avoid scanning and escaping every JS chunk.
    // Reserve enough space for two lengths per file without growing a second
    // bundle-sized allocation. The digest and size limit also cover the tag.
    let size = files.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>();
    ensure!(
        u64::try_from(size)? <= LIMIT,
        "prepared site exceeds 64 MiB"
    );
    let mut bytes = Vec::with_capacity(size + 16 * files.len() + 16);
    bytes.extend_from_slice(SITE);
    let bytes = postcard::to_extend(files, bytes)?;
    ensure!(
        u64::try_from(bytes.len())? <= LIMIT,
        "prepared site exceeds 64 MiB"
    );
    fs::create_dir_all(dir)?;
    fs::publish(
        &dir.join(name),
        &[id.as_bytes(), blake3::hash(&bytes).as_bytes(), &bytes],
        fs::Publish::Cache,
    )?;
    Ok(())
}

pub(crate) fn write_layer(path: &Path, sources: &Site) -> Result<()> {
    // Prepare the lower tree once. The pod mounts one private writable
    // overlay per worker. Nothing in this tree points at a user's checkout.
    let parent = path
        .parent()
        .filter(|s| !s.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure!(
        !fs::present(path) && !fs::is_symlink(path),
        "choose a new layer path"
    );
    #[cfg(feature = "bench-nfs")]
    crate::nfs::meta(parent, "mkdir");
    let staging = tempfile::tempdir_in(parent)?;
    materialize(staging.path(), sources)?;
    let index: std::collections::BTreeMap<_, _> = sources
        .iter()
        .map(|(name, data)| (name, crate::project::sha256(data)))
        .collect();
    fs::write(
        staging.path().join(".livepage-layer"),
        serde_json::to_vec(&index)?,
    )?;
    fs::rename(staging.path(), path)?;
    Ok(())
}

// A private lower tree is never mounted externally. Skip the per-file
// checksums and create each parent at most once.
pub(crate) fn materialize(root: &Path, sources: &Site) -> Result<()> {
    let mut parents = std::collections::BTreeSet::new();
    for (name, data) in sources {
        let target = root.join(name);
        if let Some(dir) = target.parent()
            && dir != root
            && parents.insert(dir.to_path_buf())
        {
            fs::create_dir_all(dir)?;
        }
        fs::write(target, crate::assets::bytes(name, data)?)?;
    }
    Ok(())
}

pub fn read(root: &Path, entry: &str, files: &Site) -> Option<crate::project::CachedPage> {
    Project::cached_page(root, &crate::cache::configured(root).ok()?, entry, files).or_else(|| {
        let starter =
            std::path::PathBuf::from(fs::read_to_string(root.join(".livepage/starter")).ok()?);
        if fs::canonicalize(root.join("node_modules/vite")).ok()?
            != fs::canonicalize(starter.join("node_modules/vite")).ok()?
        {
            return None;
        }
        Project::cached_page(&starter, &starter.join(".livepage/cache"), entry, files)
    })
}

// Opt in by preparing the checkout. Never persist per-workspace edits or
// publish preview bytes as production files. One relative-base release per root.
pub fn production(
    project: &Project,
    checkout: Site,
    build: impl FnOnce(Site) -> Result<Site>,
) -> Result<Site> {
    let Ok(dir) = crate::cache::configured(&project.root) else {
        return build(checkout);
    };
    let Ok(vite) = fs::read(project.root.join("node_modules/vite/package.json")) else {
        return build(checkout);
    };
    let Some(id) = key_with_vite(&project.root, &project.graph.entry, &checkout, &vite) else {
        return build(checkout);
    };
    let mut hash = blake3::Hasher::new();
    hash.update(b"production:./");
    // An explicit pack and its unchanged checkout share a release. A mounted
    // pack needs no local reference. The checkout key binds every source,
    // config, lockfile, dependency root and build setting to that reference.
    let Some(digest) = project.cache_digest.or_else(|| {
        fs::cache_bytes(&dir.join(format!(".{id}.ref")), 32)?
            .try_into()
            .ok()
    }) else {
        return build(checkout);
    };
    hash.update(&digest).update(id.as_bytes());
    let id = hash.finalize();
    if let Some(site) = read_bytes(&dir, "vite-release", id) {
        return Ok(site);
    }
    if project.cache_digest.is_none()
        && let Some(site) = project.cached_production(&dir, digest, &checkout, &vite)
    {
        return Ok(site);
    }
    let files = build(checkout)?;
    if let Err(e) = write(&dir, "vite-release", id, &files) {
        eprintln!("release cache: {e}")
    }
    Ok(files)
}

pub(crate) fn read_bytes(dir: &Path, name: &str, id: blake3::Hash) -> Option<Site> {
    let path = dir.join(name);
    if fs::is_symlink(dir) {
        return None;
    }
    let data = fs::cache_bytes(&path, LIMIT + 64)?;
    let (header, bytes) = data.split_at_checked(64)?;
    if header[..32] != *id.as_bytes() || header[32..] != *blake3::hash(bytes).as_bytes() {
        return None;
    }
    if let Some(body) = bytes.strip_prefix(SITE) {
        let (site, tail) = postcard::take_from_bytes(body).ok()?;
        return tail.is_empty().then_some(site);
    }
    // Older releases and platform caches used a JSON map.
    serde_json::from_slice(bytes).ok()
}

// A prepared Vite page can keep executing its compiled modules for a narrow
// edit: one unescaped, unique JSX or Vue child literal. Do not touch code, props,
// styles, or the production build. Anything ambiguous goes to Vite.
pub fn literal(
    tools: &crate::tools::Tools,
    page: &Site,
    path: &str,
    old: &str,
    new: &str,
) -> Option<Site> {
    let vue = path.ends_with(".vue");
    if !(vue || path.ends_with(".tsx") || path.ends_with(".jsx") || path.ends_with(".js"))
        || page.get("index.html")?.contains("integrity=")
    {
        return None;
    }
    let common = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let start = old.get(..common)?.rfind('>')? + 1;
    let (before, end) = old[start..].split_once('<')?;
    let after = new.get(start..)?.strip_suffix(end)?.strip_suffix('<')?;
    let plain = |s: &str| {
        !s.is_empty()
            && s.len() <= 512
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" !?,.-:".contains(&b))
    };
    let (a, raw) = (before.trim(), after.trim());
    let b = if vue { raw } else { jsx_literal(raw) };
    if !plain(a)
        || !plain(b)
        || a == b
        || before.replacen(a, raw, 1) != after
        || old.matches(a).count() != 1
    {
        return None;
    }
    // Verify the source compiler actually emitted this child. In Vue the
    // compiler folds multiline indentation into one space on either side.
    let child = if vue {
        if !crate::vue::available()
            || !old[..start].contains("<template>")
            || !end.contains("</template>")
        {
            return None;
        }
        let left = old.find("<template>")?;
        let right = old.rfind("</template>")? + "</template>".len();
        let template = old.get(left..right)?;
        // The template compiler checks text nodes independent of project
        // script macros and style preprocessors. Reuse its short-lived worker.
        let compiled = tools
            .run(serde_json::json!({"vue":path,"source":template}))
            .ok()?;
        let value: serde_json::Value = serde_json::from_str(&compiled).ok()?;
        let padded = format!(" {a} ");
        let text = if before == a { a.to_owned() } else { padded };
        let code = value["code"].as_str()?;
        if !code.contains(&format!(", \"{text}\")"))
            && !code.contains(&format!("_createTextVNode(\"{text}\")"))
            && !code.contains(&format!("_createTextVNode(\"{text}\", -1"))
        {
            return None;
        }
        text
    } else {
        if !jsx_text(path, old, before) {
            return None;
        }
        a.to_owned()
    };
    let mut found = None;
    for (name, chunk) in page {
        if !name.ends_with(".js") && !name.ends_with(".mjs") {
            continue;
        }
        for (offset, _) in chunk.match_indices(a) {
            let pad = (child.len() - a.len()) / 2;
            let Some(start) = offset.checked_sub(pad + 1) else {
                continue;
            };
            let quote = chunk.as_bytes().get(start)?;
            let Some(prefix) = chunk.get(..start) else {
                continue;
            };
            let end = start + 1 + child.len();
            if !matches!(quote, b'"' | b'\'' | b'`')
                || chunk.as_bytes().get(end) != Some(quote)
                || chunk.get(start + 1..end) != Some(child.as_str())
            {
                continue;
            }
            if vue {
                let text_call = prefix.strip_suffix('(').is_some_and(|head| {
                    let head = head.trim_end_matches(|c: char| {
                        c.is_ascii_alphanumeric() || c == '_' || c == '$'
                    });
                    head.ends_with('[') || head.ends_with(',')
                });
                if !(prefix.ends_with("},") || prefix.ends_with(",null,") || text_call)
                    || chunk.as_bytes().get(end + 1) != Some(&b')')
                {
                    continue;
                }
            } else if !prefix.ends_with("children:") {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some((name, chunk, offset));
        }
    }
    let (name, chunk, offset) = found?;
    let mut output = page.clone();
    let mut code = chunk.as_ref().clone();
    code.replace_range(offset..offset + a.len(), b);
    output.insert(name.clone(), std::sync::Arc::new(code));
    Some(output)
}

// Accept only a whole unescaped string child. The caller rejects punctuation
// that can end a string or start an expression in either output syntax.
fn jsx_literal(value: &str) -> &str {
    let Some(body) = value
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .map(str::trim)
    else {
        return value;
    };
    for quote in ['\'', '"'] {
        if let Some(text) = body.strip_prefix(quote).and_then(|s| s.strip_suffix(quote)) {
            return text;
        }
    }
    value
}

fn jsx_text(name: &str, source: &str, value: &str) -> bool {
    use swc_core::{
        common::{FileName, SourceMap},
        ecma::{
            ast::JSXText,
            parser::{Syntax, TsSyntax, parse_file_as_module},
            visit::{Visit, VisitWith},
        },
    };
    struct Match<'a>(&'a str, bool);
    impl Visit for Match<'_> {
        fn visit_jsx_text(&mut self, node: &JSXText) {
            self.1 |= node.raw.as_ref() == self.0;
        }
    }
    let file = SourceMap::default()
        .new_source_file(FileName::Custom(name.into()).into(), source.to_owned());
    let syntax = Syntax::Typescript(TsSyntax {
        tsx: true,
        ..Default::default()
    });
    let mut errors = vec![];
    let Ok(module) = parse_file_as_module(&file, syntax, Default::default(), None, &mut errors)
    else {
        return false;
    };
    let mut matched = Match(value, false);
    module.visit_with(&mut matched);
    errors.is_empty() && matched.1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jsx_child_only() {
        let site = Site::from([
            ("index.html".into(), Default::default()),
            (
                "app.js".into(),
                std::sync::Arc::new("jsx('h1',{children:'Hi'})".to_owned()),
            ),
        ]);
        let tools = crate::tools::Tools::new(Path::new("."));
        let change = |s: &str, new: &str| literal(&tools, &site, "x.jsx", s, &s.replace("Hi", new));
        let updated = change("export default <h1>Hi</h1>", "Hi again");
        assert!(updated.is_some_and(|s| s["app.js"].contains("Hi again")));
        assert!(!site["app.js"].contains("again"));
        assert!(
            change("export default <h1>Hi</h1>", "{'Hello'}")
                .is_some_and(|p| p["app.js"].contains("children:'Hello'"))
        );
        assert!(change("export default <h1>Hi</h1>", "{'a'+dynamic+'b'}").is_none());
        assert!(change("const x='<h1>Hi</h1>'", "Hello").is_none());
        assert!(change("export default <h1>Hi</h1>", "{value}").is_none());
        assert!(change("export default <h1>Hi</h1>", "It's mine").is_none());
    }

    #[test]
    fn vue_cached_child_among_siblings() {
        if !crate::vue::available() {
            return;
        }
        let tools = crate::tools::Tools::new(Path::new("."));
        let site = Site::from([
            ("index.html".into(), Default::default()),
            (
                "main.js".into(),
                std::sync::Arc::new(
                    r#"const a="图Overview";render("p",null,[text(" Overview "),link()])"#
                        .to_owned(),
                ),
            ),
        ]);
        let source = "<template><p>\n  Overview\n <MyLink :href='url'/></p></template><style lang='scss'></style>";
        let page = literal(
            &tools,
            &site,
            "Card.vue",
            source,
            &source.replace("Overview", "Details"),
        );
        assert!(page.is_some_and(|p| p["main.js"].contains(" Details ")));
    }
}
