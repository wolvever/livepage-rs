#[cfg(unix)]
mod dependencies;
mod framework;
mod output;
mod platform;
mod sdk_cache;
mod template;

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
}

use crate::{agent::Client, bundle, diagnostics, interface::Access, project::Project, server};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const HELP: &str = "livepage dev [DIR...] [-d]    Watch and warm projects. -d runs in background
    --template DIR NEW_DIR    Start a private copy with shared dependencies
    --build                   Prepare a Vite build after a saved preview settles
    --cache FILE              Seed local Vite from a file, s3:// or bos://
    --vite                    Use local Vite development and hot updates
    --project [-- BIN ARGS]   Run the dev script or a local frontend tool
  cache [DIR]                 Build or reuse .livepage/cache
    --build                   Include production output in the Vite cache
    --deps DIR                Install or reuse locked npm or pnpm packages
    --outDir DIR              Store the cache elsewhere
    --from FILE               Import a Vite cache from a file, s3://, bos:// or stdin (-)
  serve [DIR] --workspace     Open a workspace from the default cache
    --pool                    Start without assigning a workspace
    --build                   Prepare a Vite build after a saved preview settles
    --cache PATH              Open a workspace from a cache directory, file, s3:// or bos://
  preview [CSS]               URL and revision, or inspect matching elements
    --expect TEXT [--wait MS] Wait up to 5000 ms for rendered text
    --after FILE              Wait for the current local file contents
    --mobile | --viewport WxH Set sandbox viewport
    --role ROLE[=LABEL]       Find visible app content by role or label
    --sandbox                 Check the page inside the service
    --reload                  Reload the active sandbox before checking
    --steps JSON              Run sandbox click and fill steps
    --viewer ID               Inspect a connected user tab
    --route PATH              Check the displayed route
    --screenshot FILE.png     Capture sandbox PNG
    --connect                 Invite a user to connect Chrome
    --disconnect ID           Revoke a paired tab
    --dist DIR                Serve a static build
    --project [DIR]           Serve a built project with its own server
  lint [FILE] [--changed]     Project rules. --ignore RULE --tool NAME
  build [DIR]                 Write dist. --outDir DIR or --zip FILE
    --cache FILE              Build an immutable workspace from disk, S3 or BOS
    --base URL                Asset prefix. --web or --vite for Vite builds
    --project                 Run the project's release script in place
    --dist DIR --zip FILE     Package existing output without rebuilding
    --target NAME             Browser editor or platform build
  stop [DIR]                  Stop this preview

-C DIR selects a project. --json prints structured results.
Integrations: mcp [--source]  |  serve [DIR] [--pool] [--entry FILE]";

fn flag(args: &mut Vec<String>, name: &str) -> bool {
    if let Some(i) = args.iter().position(|x| x == name) {
        args.remove(i);
        true
    } else {
        false
    }
}
fn option(args: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    let Some(i) = args.iter().position(|x| x == name) else {
        return Ok(None);
    };
    args.remove(i);
    ensure!(i < args.len(), "{name} needs a value");
    Ok(Some(args.remove(i)))
}
fn folder(arg: &str) -> Result<PathBuf> {
    let path = Path::new(arg);
    ensure!(crate::volume::is_dir(path), "folder not found: {arg}");
    Ok(crate::volume::canonicalize(path)?)
}
fn root(args: &[String]) -> Result<PathBuf> {
    ensure!(args.len() <= 1, "expected one project folder");
    folder(args.first().map_or(".", String::as_str))
}

pub fn started(list: &Value, json_output: Format) -> Result<()> {
    if json_output == Format::Json {
        println!("{list}")
    } else {
        for row in list.as_array().context("daemon failed to start")? {
            output::started(row);
            if let Some(msg) = row["error"].as_str() {
                eprintln!("error: {msg}")
            }
        }
    }
    io::stdout().flush()?;
    Ok(())
}

fn daemon(args: &[String], json_output: Format) -> Result<()> {
    let mut cmd = Command::new(env::current_exe()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .env("LIVEPAGE_DAEMON", "1")
        .arg("dev")
        .args(args)
        .arg("--json")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut line = String::new();
    io::BufReader::new(child.stdout.take().context("daemon has no output")?)
        .read_line(&mut line)?;
    if line.is_empty() {
        bail!("daemon exited with {}", child.wait()?)
    }
    let data: Value = serde_json::from_str(&line)?;
    if let Some(msg) = data["error"].as_str() {
        child.wait()?;
        bail!("{msg}")
    }
    started(&data, json_output)
}

// The HTTP response can arrive before a FULL commit releases the directory.
// Let the kernel wake us on release. Bound the wait if the server is stuck.
#[cfg(unix)]
fn wait_for_release(root: &Path) -> Result<()> {
    let lease = fs::File::open(root)?;
    match lease.try_lock_shared() {
        Ok(()) => return Ok(()),
        Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        Err(fs::TryLockError::WouldBlock) => {}
    }
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = lease.lock_shared();
        drop(lease);
        // The only receiver leaves after a stop timeout. A late lock
        // failure can still explain why the directory was unavailable.
        if let Err(std::sync::mpsc::SendError(Err(error))) = done.send(result) {
            eprintln!("waiting for preview shutdown: {error}");
        }
    });
    wait.recv_timeout(std::time::Duration::from_secs(30))
        .with_context(|| format!("preview is still stopping in {}", root.display()))??;
    Ok(())
}

fn running(path: &Path) -> Option<Client> {
    Client::local(path).ok()
}

fn build(mut args: Vec<String>, url: Option<&str>, machine: Format) -> Result<bool> {
    if let Some(dir) = option(&mut args, "--dist")? {
        let zip = option(&mut args, "--zip")?.context("provide --zip FILE")?;
        ensure!(
            args.is_empty() && url.is_none(),
            "usage: livepage build --dist DIR --zip FILE"
        );
        let cwd = env::current_dir()?;
        return output::build(
            &cwd,
            bundle::pack(Path::new(&dir), &cwd.join(zip))?,
            machine,
        );
    }
    if flag(&mut args, "--project") {
        ensure!(url.is_none(), "project builds require a local checkout");
        let zip = option(&mut args, "--zip")?;
        let project = root(&args)?;
        let result = framework::build(&project)?;
        if let Some(zip) = zip {
            let dir = project.join(result["output"].as_str().context("missing build output")?);
            ensure!(
                dir.join("index.html").is_file(),
                "no static entry, use --dist with a complete deployment directory"
            );
            return output::build(&project, bundle::pack(&dir, &project.join(zip))?, machine);
        }
        return output::build(&project, result, machine);
    }
    let out = option(&mut args, "--outDir")?;
    let zip = option(&mut args, "--zip")?;
    ensure!(out.is_none() || zip.is_none(), "choose --outDir or --zip");
    let archive = if zip.is_some() {
        bundle::Target::Zip
    } else {
        bundle::Target::Directory
    };
    let output = out.or(zip).unwrap_or_else(|| "dist".into());
    let base = option(&mut args, "--base")?;
    let vite = flag(&mut args, "--vite");
    let web = flag(&mut args, "--web");
    ensure!(!vite || !web, "choose --web or --vite");
    let entry = option(&mut args, "--entry")?;
    let target = option(&mut args, "--target")?;
    let mode = option(&mut args, "--mode")?;
    let cache = option(&mut args, "--cache")?;
    ensure!(
        cache.is_none()
            || (url.is_none() && entry.is_none() && mode.is_none() && target.is_none() && !web),
        "use build DIR --cache FILE with local dependencies and --outDir or --zip"
    );
    let path = root(&args)?;
    if target.as_deref() == Some("browser") || mode.is_some() {
        ensure!(
            url.is_none()
                && archive == bundle::Target::Directory
                && !web
                && !vite
                && base.is_none()
                && !(target.is_some() && mode.is_some()),
            "choose one local build mode with --outDir"
        );
        let mut project = if matches!(mode.as_deref(), Some("web" | "vite")) {
            Project::discover(path.clone(), entry)?
        } else {
            Project::for_build(path.clone(), entry)?
        };
        let dest = path.join(&output);
        if let Some(mode) = mode {
            project.render()?;
            project.output(0, &mode)?.write(&dest)?;
        } else {
            project.export(&dest, crate::project::Output::Browser)?;
        }
        return output::build(&path, json!({"output":output}), machine);
    }
    if let Some(target) = target {
        ensure!(
            url.is_none()
                && archive == bundle::Target::Directory
                && entry.is_none()
                && !web
                && !vite
                && base.is_none(),
            "platform builds need a local checkout and --outDir"
        );
        return output::build(&path, platform::build(&path, &target, &output)?, machine);
    }
    let options = json!({"baseUrl":base,"vite":vite || cache.is_some(),"web":web});
    let session = if entry.is_some() || cache.is_some() {
        None
    } else if let Some(url) = url.filter(|_| args.is_empty()) {
        Some(Client::environment(url)?)
    } else {
        running(&path)
    };
    let (bytes, source) = if let Some(file) = cache {
        // An explicit immutable input must never export a running editor's changes.
        let mut project = Project::unpack_build(path.clone(), &file)?;
        (bundle::archive(&mut project, &options)?, "cache")
    } else if let Some(client) = session {
        (client.bundle(&options)?.into(), "memory")
    } else {
        let mut project = if vite || web {
            Project::discover(path.clone(), entry)?
        } else {
            Project::for_build(path.clone(), entry)?
        };
        if !web && !vite {
            project.render()?;
        }
        (bundle::archive(&mut project, &options)?, "disk")
    };
    let dest = path.join(&output);
    let mut value = bundle::save(bytes, &path, &dest, archive)?;
    value["output"] = json!(output);
    value["source"] = json!(source);
    output::build(&path, value, machine)
}

fn inspect(client: &Client, mut args: Vec<String>) -> Result<Value> {
    if args == ["--connect"] {
        return client.call("connect", &json!({}));
    }
    if let Some(id) = option(&mut args, "--disconnect")? {
        ensure!(args.is_empty(), "use --disconnect ID alone");
        return client.call("disconnect", &json!({"viewer":id}));
    }
    let file = option(&mut args, "--screenshot")?;
    let mut query = json!({});
    if let Some(path) = option(&mut args, "--after")? {
        ensure!(
            livepage_rs::valid_name(&path),
            "expected a project source path"
        );
        let file = fs::canonicalize(&path)?;
        ensure!(
            file.starts_with(env::current_dir()?),
            "expected a project file"
        );
        let sha = crate::project::sha256(&fs::read_to_string(file)?);
        query["after"] = json!({"path":path,"sha256":sha});
    }
    let mobile = flag(&mut args, "--mobile");
    if let Some(size) = option(&mut args, "--viewport")? {
        ensure!(!mobile, "choose --mobile or --viewport");
        let (w, h) = size
            .split_once('x')
            .context("use --viewport WIDTHxHEIGHT")?;
        query["viewport"] = json!([w.parse::<u32>()?, h.parse::<u32>()?]);
    } else if mobile {
        query["viewport"] = json!([390, 844]);
    }
    if query.get("viewport").is_some() {
        query["sandbox"] = json!(true)
    }
    if let Some(role) = option(&mut args, "--role")? {
        query["selector"] = json!(format!("role:{role}"));
    }
    if let Some(steps) = option(&mut args, "--steps")? {
        query["steps"] = serde_json::from_str(&steps).context("expected a JSON array of steps")?;
        query["sandbox"] = json!(true);
    }
    if flag(&mut args, "--reload") {
        query["reload"] = json!(true);
        query["sandbox"] = json!(true);
    }
    if flag(&mut args, "--sandbox") {
        query["sandbox"] = json!(true)
    }
    for (flag, key) in [
        ("--expect", "expect"),
        ("--viewer", "viewer"),
        ("--route", "route"),
    ] {
        if let Some(value) = option(&mut args, flag)? {
            query[key] = json!(value);
        }
    }
    if let Some(ms) = option(&mut args, "--wait")? {
        query["waitMs"] = json!(ms.parse::<u64>()?);
    }
    if let Some(path) = &file {
        ensure!(path.ends_with(".png"), "choose a .png file");
        query["screenshot"] = json!(true);
    }
    ensure!(
        (args.is_empty() || query.get("selector").is_none())
            && args.len() <= 1
            && args.first().is_none_or(|s| !s.starts_with('-')),
        "usage: livepage preview [CSS] [--expect TEXT] [--screenshot FILE.png]"
    );
    if let Some(selector) = args.first() {
        query["selector"] = json!(selector);
    }
    let start = std::time::Instant::now();
    let mut result = client.call("preview", &query)?;
    // A second watcher batch can supersede the server's inferred revision.
    // Retry one read with the original file hash and the remaining wait budget.
    if result["code"] == "stale_revision"
        && result["started"] == false
        && result["completed"] == 0
        && query.get("after").is_some()
        && ["base", "steps", "reload", "route", "viewport"]
            .iter()
            .all(|key| query.get(*key).is_none())
    {
        let wait = std::time::Duration::from_millis(query["waitMs"].as_u64().unwrap_or(2000));
        let remaining = wait.saturating_sub(start.elapsed()).as_millis();
        if remaining > 0 {
            query["waitMs"] = json!(remaining);
            result = client.call("preview", &query)?;
        }
    }
    if let Some(file) = file
        && let Some(data) = result["png"].take().as_str()
    {
        let bytes = STANDARD.decode(data)?;
        ensure!(
            !Path::new(&file).is_symlink(),
            "refusing to write a symlink"
        );
        fs::write(&file, &bytes)?;
        result["output"] = json!(file);
        result["bytes"] = json!(bytes.len());
        if let Some(fields) = result.as_object_mut() {
            fields.remove("png");
        }
    }
    Ok(result)
}

pub fn run(mut args: Vec<String>) -> Result<bool> {
    // Keep local tool options (including -C and --json) out of our parser.
    let tool = args
        .iter()
        .position(|a| a == "--")
        .map(|i| args.split_off(i).into_iter().skip(1).collect::<Vec<_>>());
    let machine = if flag(&mut args, "--json") {
        Format::Json
    } else {
        Format::Text
    };
    let cwd = option(&mut args, "-C")?;
    if args
        .get(1)
        .is_some_and(|a| matches!(a.as_str(), "-h" | "--help"))
        && matches!(
            args[0].as_str(),
            "dev" | "preview" | "build" | "serve" | "cache" | "stop" | "lint" | "mcp"
        )
    {
        let name = &args[0];
        if name == "mcp" {
            println!("livepage mcp [--source]   Start an MCP server on standard input and output");
        } else {
            let mut lines = HELP
                .lines()
                .map(|line| line.strip_prefix("livepage ").unwrap_or(line));
            if let Some(first) = lines.find(|line| line.split_whitespace().next() == Some(name)) {
                println!("livepage {}", first.trim_start());
                for line in lines.take_while(|line| line.starts_with("    ")) {
                    println!("{line}");
                }
            }
        }
        println!("-C DIR selects a project. --json prints structured results.");
        return Ok(true);
    }
    let url = if let Some(dir) = &cwd {
        env::set_current_dir(folder(dir)?)?;
        None
    } else {
        env::var("LIVEPAGE_URL").ok()
    };
    if args.is_empty() {
        args.push("dev".into());
    }
    let client = || match url.as_deref() {
        Some(url) => Client::environment(url),
        None => Client::local(&env::current_dir()?),
    };
    let cmd = args.remove(0);
    let name = cmd.as_str();
    ensure!(
        tool.is_none() || (name == "dev" && args.iter().any(|a| a == "--project")),
        "use dev --project -- BIN ARGS"
    );
    let value = match name {
        "-h" | "--help" | "help" => {
            println!("{HELP}");
            return Ok(true);
        }
        "dev" | "preview" if flag(&mut args, "--project") => {
            let port = option(&mut args, "--port")?
                .map(|s| s.parse::<u16>())
                .transpose()?
                .unwrap_or_default();
            ensure!(
                !args.iter().any(|a| a.starts_with('-')),
                "--project runs one foreground checkout"
            );
            framework::serve(
                &root(&args)?,
                port,
                machine,
                if let Some(tool) = tool {
                    framework::Run::Tool(tool)
                } else if name == "dev" {
                    framework::Run::Dev
                } else {
                    framework::Run::Preview
                },
            )?;
            return Ok(true);
        }
        "dev" => {
            if flag(&mut args, "-d") {
                daemon(&args, machine)?;
                return Ok(true);
            }
            if let Some(from) = option(&mut args, "--template")? {
                let dest = args.first().context("--template DIR NEW_DIR")?;
                ensure!(
                    !dest.starts_with('-'),
                    "use dev --template DIR NEW_DIR [-d]"
                );
                // The daemon owns Chrome. Start its private profile while the
                // checkout and package links are being created.
                #[cfg(unix)]
                crate::inspector::warm();
                template::create(&from, dest)?;
            }
            if flag(&mut args, "--build") {
                server::builds::enable();
            }
            let seed = option(&mut args, "--cache")?;
            let engine = if flag(&mut args, "--vite") || seed.is_some() {
                server::dev::Engine::Vite
            } else {
                server::dev::Engine::Auto
            };
            let port = option(&mut args, "--port")?
                .map(|s| s.parse::<u16>())
                .transpose()?
                .unwrap_or_default();
            let entry = option(&mut args, "--entry")?;
            if args.is_empty() {
                args.push(".".into());
            }
            let roots = args
                .iter()
                .map(|arg| folder(arg))
                .collect::<Result<Vec<_>>>()?;
            if let Some(file) = seed {
                ensure!(
                    roots.len() == 1 && entry.is_none(),
                    "use dev --cache with one Vite folder"
                );
                let dir = crate::cache::configured(&roots[0])?;
                Project::import_cache(roots[0].clone(), &dir, &file)?;
            }
            server::dev::run(roots, entry, port, engine, machine)?;
            return Ok(true);
        }
        "mcp" => {
            let access = if flag(&mut args, "--source") {
                Access::Source
            } else {
                Access::Standard
            };
            ensure!(args.is_empty(), "usage: livepage mcp [--source]");
            client()?.stdio(access)?;
            return Ok(true);
        }
        "cache" => {
            let deps = option(&mut args, "--deps")?;
            let import = option(&mut args, "--from")?;
            let out = option(&mut args, "--outDir")?;
            let layer = option(&mut args, "--layer")?;
            let entry = option(&mut args, "--entry")?;
            let refresh = flag(&mut args, "--refresh");
            let build = flag(&mut args, "--build");
            ensure!(
                !build || import.is_none(),
                "use --build with a Vite project, without --from"
            );
            let vite = flag(&mut args, "--vite");
            let app = root(&args)?;
            let installed = if let Some(store) = deps {
                ensure!(import.is_none(), "use --deps without --from");
                #[cfg(not(unix))]
                bail!("shared packages require Unix");
                #[cfg(unix)]
                Some(dependencies::prepare(&app, Path::new(&store))?)
            } else {
                None
            };
            let external = out
                .map(Into::into)
                .or_else(|| env::var_os("LIVEPAGE_CACHE_DIR"))
                .filter(|dir| !dir.is_empty());
            let dir = match &external {
                Some(path) => std::path::absolute(path)?,
                None => crate::cache::directory(&app)?,
            };
            ensure!(
                !crate::volume::is_symlink(&dir),
                "symlinked cache directory"
            );
            let usage = if refresh {
                crate::cache::Usage::Refresh
            } else {
                crate::cache::Usage::Reuse
            };
            let mut value = if let Some(file) = import {
                ensure!(
                    !refresh && layer.is_none() && entry.is_none() && !vite,
                    "use --from with a cache file"
                );
                Project::import_cache(app.clone(), &dir, &file)?
            } else if build
                || vite
                || layer.is_some()
                || entry.is_none() && Project::auto_vite(&app)
            {
                let project = if external.is_some() {
                    Project::discover(app.clone(), entry.clone())?
                } else {
                    Project::prepare_checkout(app.clone(), entry.clone(), &dir, &usage)?
                };
                use crate::project::CacheContents;
                let contents = if build {
                    CacheContents::WithBuild
                } else {
                    CacheContents::Preview
                };
                project.cache_checkout(&dir, usage, layer.as_deref().map(Path::new), contents)?
            } else {
                Project::cache_native(app.clone(), entry.clone(), &dir, usage)?
            };
            if let Some(deps) = installed {
                value["dependencies"] = deps;
            }
            return output::cache(&app, &value, machine, entry.as_deref());
        }
        "serve" => {
            if flag(&mut args, "--build") {
                server::builds::enable();
            }
            let workspace = flag(&mut args, "--workspace");
            let pool = flag(&mut args, "--pool");
            let cache = option(&mut args, "--cache")?;
            let shared = workspace || pool || cache.is_some();
            let start = if pool {
                server::Start::Pool
            } else {
                server::Start::Workspace
            };
            ensure!(!(workspace && pool), "choose --pool or --workspace");
            let entry = option(&mut args, "--entry")?;
            let vite = flag(&mut args, "--vite");
            ensure!(
                !vite || shared,
                "use --vite with --workspace, --pool or dev"
            );
            let path = root(&args)?;
            #[cfg(target_os = "linux")]
            if pool {
                crate::limits::reserve_listeners();
            }
            crate::limits::monitor();
            #[cfg(unix)]
            crate::inspector::warm();
            if let Some(file) = cache.as_deref().filter(|p| {
                *p == "-"
                    || p.ends_with(".lp")
                    || p.contains("://")
                    || p.starts_with("bos:/")
                    || Path::new(p).is_file()
            }) {
                ensure!(entry.is_none(), "cache file already includes the entry");
                server::pool(Project::unpack(path, file)?, start)?;
                return Ok(true);
            }
            let vite = vite || shared && entry.is_none() && Project::auto_vite(&path);
            let storage = if entry.is_some() {
                crate::store::Storage::Local
            } else {
                crate::store::Storage::Auto
            };
            if shared {
                let dir = match cache {
                    Some(dir) => PathBuf::from(dir),
                    None => crate::cache::configured(&path)?,
                };
                ensure!(
                    !crate::volume::is_symlink(&dir),
                    "symlinked cache directory"
                );
                let project = Project::discover_in(path, entry, Some(&dir))?;
                server::pool(
                    if vite {
                        project.vite_from_cache(&dir)?
                    } else {
                        project.template(&dir)?
                    },
                    start,
                )?;
            } else {
                server::serve(Project::discover(path, entry)?, storage)?;
            }
            return Ok(true);
        }
        "build" => return build(args, url.as_deref(), machine),
        "lint" => {
            let positional = args.first().is_some_and(|s| !s.starts_with('-'));
            let cwd = if positional && Path::new(&args[0]).is_dir() {
                folder(&args.remove(0))?
            } else {
                if positional {
                    args.insert(0, "--path".into())
                }
                env::current_dir()?
            };
            let changed = flag(&mut args, "--changed");
            let mut q = diagnostics::query(&args)?;
            if changed {
                q["changed"] = json!(true);
            }
            let session = if cwd == env::current_dir()? && url.is_some() {
                Some(client()?)
            } else {
                running(&cwd)
            };
            if let Some(session) = session {
                let result = session.call("lint", &q)?;
                // A direct save can finish while a read-only check is running.
                if changed && q.get("base").is_none() && result["code"] == "stale_revision" {
                    session.call("lint", &q)?
                } else {
                    result
                }
            } else {
                diagnostics::check(&cwd, None, &q)?
            }
        }
        "preview" => {
            if let Some(dir) = option(&mut args, "--dist")? {
                let port = option(&mut args, "--port")?
                    .map(|p| p.parse::<u16>())
                    .transpose()?;
                ensure!(
                    args.is_empty(),
                    "usage: livepage preview --dist DIR [--port N]"
                );
                server::site::run(&folder(&dir)?, port.unwrap_or_default(), machine)?;
                return Ok(true);
            }
            let value = inspect(&client()?, args)?;
            return output::preview(&value, machine, cwd.as_deref());
        }
        "stop" => {
            if args.is_empty() && url.is_some() {
                client()?.call("stop", &json!({}))?
            } else {
                let dir = root(&args)?;
                let status = Client::local(&dir)?.call("stop", &json!({}))?;
                // The HTTP reply starts graceful shutdown. The session still
                // owns its directory until the last connection has drained.
                #[cfg(unix)]
                if status["stopped"] == true {
                    wait_for_release(&dir)?;
                }
                status
            }
        }
        _ => bail!("unknown command {name}. Run livepage --help"),
    };
    output::show(name, &value, machine)
}

#[cfg(all(test, unix))]
#[test]
fn stop_waits_for_the_last_journal_owner_and_releases_its_own_lock() -> Result<()> {
    let root = tempfile::tempdir()?;
    let owner = fs::File::open(root.path())?;
    owner.try_lock()?;
    let path = root.path().to_owned();
    let waiting = std::thread::spawn(move || wait_for_release(&path));
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!(!waiting.is_finished());
    drop(owner);
    waiting
        .join()
        .map_err(|_| anyhow::anyhow!("shutdown waiter panicked"))??;
    fs::File::open(root.path())?.try_lock()?;
    Ok(())
}
