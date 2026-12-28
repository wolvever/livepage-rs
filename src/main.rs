mod agent;
mod assets;
mod bundle;
mod cache;
mod cli;
mod diagnostics;
mod inputs;
#[cfg(unix)]
mod inspector;
mod interface;
mod limits;
mod manifest;
#[cfg(feature = "bench-nfs")]
#[path = "../bench/nfs.rs"]
mod nfs;
mod prepared;
mod profile;
mod project;
mod release;
mod server;
mod store;
mod styles;
mod stylesheet;
mod tools;
mod vendor;
mod vite_pool;
mod volume;
mod vue;
use std::env;

fn main() -> std::process::ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let json = args
        .iter()
        .take_while(|s| *s != "--")
        .any(|s| s == "--json");
    #[cfg(feature = "bench-nfs")]
    if let Err(e) = nfs::init() {
        eprintln!("benchmark: {e}");
        return std::process::ExitCode::FAILURE;
    }
    let result = cli::run(args);
    #[cfg(feature = "bench-nfs")]
    nfs::report("exit");
    match result {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(e) => {
            if json {
                println!("{}", serde_json::json!({"error":format!("{e:#}")}));
            } else {
                eprintln!("error: {e:#}");
            }
            std::process::ExitCode::FAILURE
        }
    }
}
