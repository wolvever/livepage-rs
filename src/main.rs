mod agent;
mod assets;
mod cache;
mod diagnostics;
mod project;
mod release;
mod server;
mod store;
mod styles;
mod tools;
use anyhow::{Result, bail};
use std::{env, path::Path};

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, root, rest @ ..] if cmd == "check" => diagnostics::cli(root, rest),
        [cmd] if cmd == "mcp" => agent::Client::new()?.stdio(),
        [cmd, name, rest @ ..] if cmd == "agent" && rest.len() <= 1 => {
            agent::Client::new()?.cli(name, rest.first())
        }
        [command, root, entry, flags @ ..] if command == "warm" => {
            let usage = match flags {
                [] => cache::Usage::Reuse,
                [arg] if arg == "--refresh" => cache::Usage::Refresh,
                _ => bail!("livepage warm ROOT ENTRY [--refresh]"),
            };
            let mut project =
                project::Project::open(Path::new(root).canonicalize()?, entry.to_owned())?;
            println!("{}", serde_json::to_string(&project.warm(usage)?)?);
            Ok(())
        }
        [command, root, entry] if command == "pool" => server::pool(
            project::Project::open(Path::new(root).canonicalize()?, entry.to_owned())?
                .template()?,
        ),
        [command, root, entry] if command == "serve" => server::serve(project::Project::open(
            Path::new(root).canonicalize()?,
            entry.to_owned(),
        )?),
        [command, root, entry, out, mode] if command == "build" => {
            let mut project =
                project::Project::open(Path::new(root).canonicalize()?, entry.to_owned())?;
            project.render()?;
            let release = project.output(0, mode)?;
            release.write(Path::new(out))
        }
        [command, root, entry, out] if matches!(command.as_str(), "build" | "browser") => {
            let mut project =
                project::Project::open(Path::new(root).canonicalize()?, entry.to_owned())?;
            project.export(
                Path::new(out),
                if command == "browser" {
                    project::Output::Browser
                } else {
                    project::Output::Static
                },
            )
        }
        _ => bail!(
            "livepage (serve|pool|warm) ROOT ENTRY | livepage (build|browser) ROOT ENTRY OUTPUT | livepage check ROOT [--tool NAME] [--config NAME=FILE] [--ignore RULE] | livepage agent TOOL [JSON|-] | livepage mcp"
        ),
    }
}
