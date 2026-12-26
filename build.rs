// Compile the same Vue SFC adapter used by browser exports. Only embed
// bytecode produced by the matching build-time QuickJS, never project bytes.
use rquickjs::{Context, Module, Runtime, WriteOptions};
use std::{env, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    // An empty project can start without reading npm files from the SSD.
    // The linker shares read-only pages across service processes.
    let out = PathBuf::from(env::var("OUT_DIR")?);
    for name in ["react.js", "vue.js"] {
        let file = PathBuf::from("node_modules/.cache/livepage").join(name);
        println!("cargo:rerun-if-changed={}", file.display());
        if file.is_file() && env::var("CARGO_CFG_TARGET_ARCH")? != "wasm32" {
            fs::copy(file, out.join(name))?;
        } else {
            fs::write(out.join(name), [])?;
        }
    }
    let src = "node_modules/.cache/livepage/sfc.js";
    println!("cargo:rerun-if-changed={src}");
    let dest = PathBuf::from(env::var("OUT_DIR")?).join("sfc.bin");
    if env::var("CARGO_CFG_TARGET_ARCH")? == "wasm32" || !std::path::Path::new(src).is_file() {
        fs::write(dest, [])?;
        return Ok(());
    }
    let source = fs::read_to_string(src)?;
    let rt = Runtime::new()?;
    let context = Context::full(&rt)?;
    let code = context.with(|ctx| {
        Module::declare(ctx, "sfc", source)?.write(WriteOptions {
            strip_debug: true,
            strip_source: true,
            ..WriteOptions::default()
        })
    })?;
    fs::write(dest, code)?;
    Ok(())
}
