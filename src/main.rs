mod agent;
mod assets;
mod bundle;
mod cache;
mod cli;
mod diagnostics;
mod project;
mod release;
mod server;
mod store;
mod styles;
mod tools;
mod vue;
use anyhow::{Result, bail};
use std::{env, path::Path};

fn main() -> std::process::ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let json = args.iter().any(|s| s == "--json");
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

fn explicit(args: &[String]) -> Result<()> {
    match args {
        [command, root, entry, flags @ ..] if command == "warm" => {
            let usage = match flags {
                [] => cache::Usage::Reuse,
                [arg] if arg == "--refresh" => cache::Usage::Refresh,
                _ => bail!("livepage warm ROOT ENTRY [--refresh]"),
            };
            let mut project = project::Project::for_build(
                Path::new(root).canonicalize()?,
                Some(entry.to_owned()),
            )?;
            println!("{}", serde_json::to_string(&project.warm(usage)?)?);
            Ok(())
        }
        [command, root, entry] if command == "pool" => server::pool(
            project::Project::open(Path::new(root).canonicalize()?, entry.to_owned())?
                .template()?,
        ),
        [command, root] if command == "serve" => server::serve(
            project::Project::discover(Path::new(root).canonicalize()?, None)?,
            store::Storage::Auto,
        ),
        [command, root, entry] if command == "serve" => server::serve(
            project::Project::open(Path::new(root).canonicalize()?, entry.to_owned())?,
            store::Storage::Local,
        ),
        [command, root, entry, out, mode] if command == "build" => {
            let root = Path::new(root).canonicalize()?;
            let mut project = if matches!(mode.as_str(), "vite" | "web") {
                project::Project::open(root, entry.to_owned())?
            } else {
                project::Project::for_build(root, Some(entry.to_owned()))?
            };
            project.render()?;
            let release = project.output(0, mode)?;
            release.write(Path::new(out))
        }
        [command, root, entry, out] if matches!(command.as_str(), "build" | "browser") => {
            let mut project = project::Project::for_build(
                Path::new(root).canonicalize()?,
                Some(entry.to_owned()),
            )?;
            project.export(
                Path::new(out),
                if command == "browser" {
                    project::Output::Browser
                } else {
                    project::Output::Static
                },
            )
        }
        _ => bail!("invalid arguments. Run livepage --help"),
    }
}
