// Static package imports need just one bundle. Run the installed native
// executable directly instead of starting Node and a second child process.
use anyhow::{Context, Result, ensure};
use livepage_rs::Imports;
use std::{
    env::consts::{ARCH, OS},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn executable() -> Option<PathBuf> {
    let os = match OS {
        "macos" => "darwin",
        "linux" => "linux",
        "windows" => "win32",
        _ => return None,
    };
    let arch = match ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    let name = if cfg!(windows) {
        "esbuild.exe"
    } else {
        "bin/esbuild"
    };
    let path = Path::new(crate::tools::ROOT)
        .join("node_modules/@esbuild")
        .join(format!("{os}-{arch}"))
        .join(name);
    path.is_file().then_some(path)
}

// Match the module shape consumed by SWC's CommonJS transform. Named imports
// stay selective so an application using one utility need not ship its siblings.
fn entry(imports: &Imports) -> Option<String> {
    let mut source = String::new();
    let mut bindings = Vec::new();
    for (i, (id, names)) in imports.iter().enumerate() {
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        if id.starts_with(['.', '/'])
            || id.split('/').any(|part| {
                part.is_empty()
                    || part == ".."
                    || !part.bytes().all(|b| word(b) || b"-.@".contains(&b))
            })
        {
            return None;
        }
        if names.is_empty() {
            source.push_str(&format!("import '{id}';"));
        } else if names.contains("*") {
            source.push_str(&format!("import * as p{i} from '{id}';"));
            bindings.push(format!("'{id}':{{...p{i},__esModule:true}}"));
        } else {
            let mut fields = Vec::new();
            for (j, name) in names.iter().enumerate() {
                if name.is_empty() || !name.bytes().all(|b| word(b) || b == b'$') {
                    return None;
                }
                source.push_str(&format!("import {{{name} as p{i}_{j}}} from '{id}';"));
                fields.push(format!("'{name}':p{i}_{j}"));
            }
            bindings.push(format!("'{id}':{{__esModule:true,{}}}", fields.join(",")));
        }
    }
    source.push_str(&format!(
        "globalThis.__packages={{{}}};",
        bindings.join(",")
    ));
    Some(source)
}

pub fn bundle(root: &Path, imports: &Imports) -> Result<Option<String>> {
    // Bare projects may depend on the helper's fallback module search path.
    if !root.join("package.json").is_file() {
        return Ok(None);
    }
    let Some(program) = executable() else {
        return Ok(None);
    };
    let Some(source) = entry(imports) else {
        return Ok(None);
    };
    let mut child = Command::new(program)
        .args([
            "--bundle",
            "--minify",
            "--platform=browser",
            "--format=iife",
            "--log-level=error",
            "--define:process.env.NODE_ENV=\"production\"",
            "--define:__VUE_OPTIONS_API__=true",
            "--define:__VUE_PROD_DEVTOOLS__=false",
            "--define:__VUE_PROD_HYDRATION_MISMATCH_DETAILS__=false",
        ])
        .current_dir(root)
        .env("GOMAXPROCS", crate::limits::workers().to_string())
        .env_remove("LIVEPAGE_TOKEN")
        .env_remove("LIVEPAGE_URL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let input = child
        .stdin
        .take()
        .context("missing bundler input")?
        .write_all(source.as_bytes());
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    input?;
    Ok(Some(String::from_utf8(output.stdout)?))
}
