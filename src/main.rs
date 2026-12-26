mod agent;
mod assets;
mod cache;
mod project;
mod release;
mod server;
mod store;
mod tools;
use anyhow::{Result, bail};
use std::{env, path::Path};

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "mcp" => agent::Client::new()?.stdio(),
        [cmd, name, rest @ ..] if cmd == "agent" && rest.len() <= 1 => {
            agent::Client::new()?.cli(name, rest.first())
        }
        [command, root, entry] if command == "warm" => {
            let mut project =
                project::Project::open(Path::new(root).canonicalize()?, entry.to_owned())?;
            println!("{}", serde_json::to_string(&project.warm()?)?);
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
            "livepage (serve|pool|warm) ROOT ENTRY | livepage (build|browser) ROOT ENTRY OUTPUT | livepage agent TOOL [JSON|-] | livepage mcp"
        ),
    }
}
