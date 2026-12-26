mod output;
mod platform;

#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Format {
    Text,
    Json,
}

use crate::{agent::Client, bundle, diagnostics, project::Project, server};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const HELP: &str = "livepage [dev] [dirs...]    Watch and preview projects
  daemon [dirs...]          Start in the background
  preview [--outDir DIR]    Show the live URL or serve a built directory
  pair | unpair VIEWER      Attach or disconnect a Chrome tab
  state | stop              Show status or stop this project
  edit FILE [OLD NEW]       Replace once, or read full source from stdin
  inspect [FILE]            Show project or source
  page [SELECTOR]           Read text, controls and errors
  screenshot [FILE.png]     Capture Chrome. --selector CSS crops the image
  lint [FILE]               Check project rules. --tool NAME --ignore RULE
  build [DIR]               Write dist. --outDir DIR | --zip FILE.zip
                            --base /path/ or URL, --web fixed preset | --vite project config
  build --target NAME       Expo, Taro, Cocos or native project build
  warm [DIR]                Prepare the cache. --refresh forces a rebuild
  mcp                       Serve tools on stdio

Use -C DIR to select a project. Add --json for machine output.
Dev accepts --entry FILE and --port N. Start in an empty folder, then write
index.html, App.tsx or App.vue. No package script changes are required.
Other tools accept a JSON object or - for stdin:
  files verify locate save restore diff source comments
Service: serve ROOT [ENTRY], pool ROOT ENTRY, browser ROOT ENTRY OUT";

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
    ensure!(path.is_dir(), "folder not found: {arg}");
    Ok(path.canonicalize()?)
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
            let label = if row["waiting"] == true {
                "waiting for entry"
            } else {
                row["entry"].as_str().unwrap_or_default()
            };
            println!(
                "{}  {}  {}",
                row["root"].as_str().unwrap_or_default(),
                row["url"].as_str().unwrap_or_default(),
                label
            );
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

fn running(path: &Path) -> Option<Client> {
    let client = Client::local(path).ok()?;
    client.call("state", &json!({})).ok()?;
    Some(client)
}

fn build(mut args: Vec<String>, url: Option<&str>) -> Result<Value> {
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
    let path = root(&args)?;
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
        return platform::build(&path, &target, &output);
    }
    let options = json!({"baseUrl":base,"vite":vite,"web":web});
    let session = if entry.is_some() {
        None
    } else if let Some(url) = url.filter(|_| args.is_empty()) {
        Some(Client::environment(url)?)
    } else {
        running(&path)
    };
    let (bytes, source) = if let Some(client) = session {
        (client.bundle(&options)?, "memory")
    } else {
        let mut project = if vite || web {
            Project::discover(path.clone(), entry)?
        } else {
            Project::for_build(path.clone(), entry)?
        };
        if !web {
            project.render()?;
        }
        (bundle::archive(&mut project, &options)?, "disk")
    };
    let dest = path.join(&output);
    let mut value = bundle::save(bytes, &path, &dest, archive)?;
    value["output"] = json!(output);
    value["source"] = json!(source);
    Ok(value)
}

fn input(args: &[String]) -> Result<Option<Value>> {
    match args {
        [s] if s == "-" => Ok(Some(serde_json::from_reader(io::stdin().lock())?)),
        [s] if s.starts_with('{') => Ok(Some(
            serde_json::from_str(s).context("invalid JSON arguments")?,
        )),
        _ => Ok(None),
    }
}

fn query(client: &Client, cmd: &str, args: &[String]) -> Result<Value> {
    if let Some(q) = input(args)? {
        return client.call(cmd, &q);
    }
    let q = match (cmd, args) {
        ("edit", [name, ..]) => {
            let base = client.call("state", &json!({}))?["revision"]
                .as_u64()
                .context("missing revision")?;
            let change = match &args[1..] {
                [] => {
                    ensure!(
                        !io::IsTerminal::is_terminal(&io::stdin()),
                        "pipe source into livepage edit FILE or specify OLD NEW"
                    );
                    let mut text = String::new();
                    io::stdin()
                        .take((livepage_rs::MAX_BYTES + 1) as u64)
                        .read_to_string(&mut text)?;
                    ensure!(text.len() <= livepage_rs::MAX_BYTES, "source exceeds 4 MiB");
                    json!(text)
                }
                [find, replacement] => json!({"find":find,"replace":replacement}),
                _ => bail!("usage: livepage edit FILE [OLD NEW]"),
            };
            json!({"base":base,"changes":{(name):change}})
        }
        ("edit", []) => bail!("usage: livepage edit FILE [OLD NEW]"),
        ("pair", []) => json!({}),
        ("unpair", [id]) => json!({"viewer":id}),
        ("inspect", [name]) => json!({"path":name}),
        ("files", paths) => json!({"paths":paths}),
        ("page", [selector]) => json!({"selector":selector}),
        ("preview" | "page" | "state" | "inspect" | "stop" | "comments", []) => json!({}),
        ("save" | "restore" | "source" | "diff", []) => {
            json!({"base":client.call("state",&json!({}))?["revision"]})
        }
        _ => bail!("invalid {cmd} arguments. Run livepage --help"),
    };
    client.call(cmd, &q)
}

pub fn run(mut args: Vec<String>) -> Result<bool> {
    let machine = if flag(&mut args, "--json") {
        Format::Json
    } else {
        Format::Text
    };
    let url = if let Some(dir) = option(&mut args, "-C")? {
        env::set_current_dir(folder(&dir)?)?;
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
    let value = match name {
        "-h" | "--help" | "help" => {
            println!("{HELP}");
            return Ok(true);
        }
        "agent" => bail!(
            "use livepage {} directly",
            args.first().map_or("preview", String::as_str)
        ),
        "dev" => {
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
            server::dev::run(roots, entry, port, machine)?;
            return Ok(true);
        }
        "daemon" => {
            daemon(&args, machine)?;
            return Ok(true);
        }
        "mcp" => {
            client()?.stdio()?;
            return Ok(true);
        }
        "serve" | "pool" | "browser" | "warm" | "build"
            if matches!(name, "serve" | "pool" | "browser")
                || (args.len() >= if name == "warm" { 2 } else { 3 }
                    && args.iter().all(|a| !a.starts_with('-') || a == "--refresh")
                    && args[1] != "--refresh") =>
        {
            args.insert(0, cmd);
            crate::explicit(&args)?;
            return Ok(true);
        }
        "warm" => {
            let usage = if flag(&mut args, "--refresh") {
                crate::cache::Usage::Refresh
            } else {
                crate::cache::Usage::Reuse
            };
            let entry = option(&mut args, "--entry")?;
            let mut p = Project::for_build(root(&args)?, entry)?;
            serde_json::to_value(p.warm(usage)?)?
        }
        "build" if args.len() != 1 || !args[0].starts_with('{') && args[0] != "-" => {
            build(args, url.as_deref())?
        }
        "check" | "lint" => {
            if let Some(q) = input(&args)? {
                client()?.call("check", &q)?
            } else {
                let positional = args.first().is_some_and(|s| !s.starts_with('-'));
                let cwd = if positional && Path::new(&args[0]).is_dir() {
                    folder(&args.remove(0))?
                } else {
                    if positional {
                        args.insert(0, "--path".into())
                    }
                    env::current_dir()?
                };
                let q = diagnostics::query(&args)?;
                if cwd == env::current_dir()? && url.is_some() {
                    client()?.call("check", &q)?
                } else if let Some(local) = running(&cwd) {
                    local.call("check", &q)?
                } else {
                    diagnostics::check(&cwd, None, &q)?
                }
            }
        }
        "screenshot" => {
            let selector = option(&mut args, "--selector")?;
            ensure!(
                args.len() <= 1,
                "usage: livepage screenshot [FILE.png] [--selector CSS]"
            );
            let file = args.first().map_or("preview.png", String::as_str);
            ensure!(file.ends_with(".png"), "choose a .png file");
            let mut result = client()?.call("screenshot", &json!({"selector":selector}))?;
            if let Some(data) = result["png"].take().as_str() {
                let bytes = STANDARD.decode(data)?;
                ensure!(!Path::new(file).is_symlink(), "refusing to write a symlink");
                fs::write(file, &bytes)?;
                result = json!({"output":file,"bytes":bytes.len(),"revision":result["revision"],"issues":result["issues"],"ok":result["ok"]});
            }
            result
        }
        "preview" if !(args.len() == 1 && (args[0] == "-" || args[0].starts_with('{'))) => {
            let out = option(&mut args, "--outDir")?;
            let port = option(&mut args, "--port")?
                .map(|s| s.parse::<u16>())
                .transpose()?;
            let path = root(&args)?;
            let live = out.is_none() && port.is_none();
            if live && args.is_empty() && url.is_some() {
                query(&client()?, name, &[])?
            } else if live && let Some(local) = running(&path) {
                query(&local, name, &[])?
            } else {
                server::site::run(
                    &path.join(out.as_deref().unwrap_or("dist")),
                    port.unwrap_or_default(),
                    machine,
                )?;
                return Ok(true);
            }
        }
        "state" | "stop" if args.len() == 1 && Path::new(&args[0]).is_dir() => {
            query(&Client::local(&folder(&args[0])?)?, name, &[])?
        }
        "pair" | "unpair" | "preview" | "state" | "stop" | "page" | "files" | "edit"
        | "inspect" | "build" | "verify" | "locate" | "save" | "restore" | "diff" | "source"
        | "comments" => query(&client()?, name, &args)?,
        _ => bail!("unknown command {name}. Run livepage --help"),
    };
    output::show(name, &value, machine)
}
