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
mod prepared;
mod profile;
mod project;
mod release;
mod server;
mod store;
mod styles;
mod tools;
mod vendor;
mod vite_pool;
mod vue;
use std::env;

fn main() -> std::process::ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let json = args
        .iter()
        .take_while(|s| *s != "--")
        .any(|s| s == "--json");
    match cli::run(args) {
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
