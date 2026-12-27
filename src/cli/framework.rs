// A trusted checkout can be an already mounted copy-on-write workspace. Run its
// own commands there. Never materialize a second tree or execute a remote command.
use super::*;
use std::{
    io::Read,
    net::{SocketAddr, TcpListener, TcpStream},
    time::{Duration, Instant},
};

fn script(root: &Path, choices: &[&str]) -> Result<(Command, String)> {
    let manifest: Value = serde_json::from_slice(
        &fs::read(root.join("package.json")).context("missing package.json")?,
    )?;
    let (name, script) = choices
        .iter()
        .find_map(|name| {
            manifest["scripts"][name]
                .as_str()
                .map(|script| (*name, script))
        })
        .context("missing project script")?;
    // A direct npm alias hides the real CLI and consumes its port arguments.
    let (name, script) = script
        .strip_prefix("npm run ")
        .filter(|alias| !alias.starts_with('-') && !alias.contains(char::is_whitespace))
        .and_then(|alias| {
            manifest["scripts"][alias]
                .as_str()
                .map(|inner| (alias, inner))
        })
        .unwrap_or((name, script));
    // A workspace can require files above the app root. If its start
    // script only installs dependencies and starts Vite, use the installed
    // binary in place. Never invoke the install or accept extra shell input.
    let installed = if cfg!(windows) {
        "node_modules/.bin/vite.cmd"
    } else {
        "node_modules/.bin/vite"
    };
    let local = choices.contains(&"dev")
        && matches!(
            script.trim(),
            "pnpm install && vite" | "npm install && vite" | "yarn install && vite"
        )
        && root.join(installed).is_file();
    let script = if local { "vite" } else { script };
    // Some starters publish successful no-op scripts in place of a build.
    ensure!(
        script.split_whitespace().next() != Some("echo")
            || script.contains(['&', ';', '|', '>', '\n']),
        "placeholder script {name} only prints instructions"
    );
    ensure!(
        !script
            .split_whitespace()
            .any(|w| matches!(w, "install" | "ci" | "add")),
        "install dependencies first and use a separate dev script"
    );
    let mut cmd = if local {
        Command::new(root.join(installed))
    } else {
        let mut npm = Command::new("npm");
        npm.args(["--offline", "--ignore-scripts", "run", name]);
        npm
    };
    configure(&mut cmd, root);
    Ok((cmd, script.to_owned()))
}

fn configure(cmd: &mut Command, root: &Path) {
    cmd.current_dir(root)
        .env_remove("LIVEPAGE_TOKEN")
        .env_remove("LIVEPAGE_URL")
        .env("BROWSER", "none")
        .env("NG_CLI_ANALYTICS", "false")
        .env("RAYON_NUM_THREADS", crate::limits::workers().to_string())
        .env("GOMAXPROCS", crate::limits::workers().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::from(io::stderr()));
}

pub fn build(root: &Path) -> Result<Value> {
    let (mut cmd, _) = script(root, &["build", "build:prod"])?;
    let status = cmd.status()?;
    ensure!(status.success(), "project build failed ({status})");
    let output = [
        "dist",
        "build",
        "out",
        ".output",
        ".next",
        ".vitepress/dist",
        "public/build",
    ]
    .iter()
    .find(|name| root.join(name).is_dir())
    .copied();
    Ok(json!({"source":"project","output":output.unwrap_or("project-defined"),"status":"built"}))
}

// npm can exit while its watcher and build helpers keep running. Own only
// this script's group, and forward terminal signals even when it runs detached.
#[cfg(unix)]
struct Group(rustix::process::Pid);

#[cfg(unix)]
impl Drop for Group {
    fn drop(&mut self) {
        use rustix::process::{Signal, kill_process_group};
        let _ = kill_process_group(self.0, Signal::KILL);
    }
}

#[cfg(unix)]
fn start(cmd: &mut Command) -> Result<(std::process::Child, Group)> {
    use rustix::process::{Pid, Signal, kill_process_group};
    use signal_hook::{
        consts::{SIGHUP, SIGINT, SIGTERM},
        iterator::Signals,
    };
    use std::os::unix::process::CommandExt;

    let mut signals = Signals::new([SIGHUP, SIGINT, SIGTERM])?;
    let child = cmd.process_group(0).spawn()?;
    let group = Pid::from_child(&child);
    std::thread::spawn(move || {
        if signals.forever().next().is_some() {
            let _ = kill_process_group(group, Signal::TERM);
        }
    });
    Ok((child, Group(group)))
}

// A framework can briefly listen on the selected port to check availability.
// Wait for an HTTP response before sending a browser to that address.
fn ready(addr: SocketAddr) -> io::Result<bool> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(100))?;
    // A lazy SSR compiler may spend seconds on the first request. Dropping
    // that request every second can restart work and starve the compiler.
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    write!(
        stream,
        "HEAD / HTTP/1.1\r\nHost: {addr}\r\nAccept: text/html\r\nConnection: close\r\n\r\n"
    )?;
    let mut prefix = [0; 12];
    stream.read_exact(&mut prefix)?;
    Ok(prefix.starts_with(b"HTTP/") && !prefix.ends_with(b" 503"))
}

pub enum Run {
    Dev,
    Tool(Vec<String>),
    Preview,
}

pub fn serve(root: &Path, port: u16, format: Format, run: Run) -> Result<()> {
    crate::limits::monitor();
    let _budget = crate::limits::Framework::acquire()?;
    let (mut cmd, script) = match run {
        Run::Dev => script(root, &["dev", "start", "serve"])?,
        Run::Tool(ref args) => {
            let bin = args.first().context("provide a local tool after --")?;
            ensure!(
                bin.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && bin
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
                "choose a tool name in node_modules/.bin"
            );
            let dir = root.join("node_modules/.bin");
            let mut cmd = Command::new(dir.join(bin));
            let mut paths = vec![dir];
            if let Some(path) = env::var_os("PATH") {
                paths.extend(env::split_paths(&path));
            }
            configure(&mut cmd, root);
            cmd.args(&args[1..])
                .env("PATH", env::join_paths(paths)?)
                .env("NODE_ENV", "development");
            (cmd, args.join(" "))
        }
        Run::Preview if root.join(".output/server/index.mjs").is_file() => {
            // Nitro uses its own listener rather than the framework dev CLI.
            let mut node = Command::new("node");
            node.arg(".output/server/index.mjs")
                .current_dir(root)
                .env_remove("LIVEPAGE_TOKEN")
                .env_remove("LIVEPAGE_URL")
                .stdin(Stdio::null())
                .stdout(Stdio::from(io::stderr()));
            (node, "node".into())
        }
        Run::Preview if root.join(".next/BUILD_ID").is_file() => {
            script(root, &["start", "preview"])?
        }
        Run::Preview => script(root, &["preview", "start", "serve"])?,
    };
    let cli = script.split_whitespace().next().unwrap_or("");
    if cli == "astro" {
        // Astro detects coding agents and forks another server. LivePage
        // already supervises this child and owns its shutdown and port.
        cmd.env("ASTRO_DEV_BACKGROUND", "1");
    }
    let fixed = script
        .split_whitespace()
        .skip_while(|w| *w != "--port")
        .nth(1)
        .or_else(|| {
            script
                .split_whitespace()
                .find_map(|s| s.strip_prefix("PORT="))
        })
        .and_then(|s| s.parse::<u16>().ok());
    let addr = TcpListener::bind(("127.0.0.1", fixed.unwrap_or(port)))?.local_addr()?;
    ensure!(
        port == 0 || port == addr.port(),
        "project specifies port {}",
        addr.port()
    );
    if matches!(run, Run::Preview) {
        cmd.env("NODE_ENV", "production");
    }
    cmd.env("HOST", "127.0.0.1")
        .env("PORT", addr.port().to_string());
    if matches!(
        cli,
        "vite" | "nuxt" | "next" | "astro" | "vitepress" | "vue-cli-service" | "ng" | "webpack"
    ) {
        if cmd.get_program() == "npm" {
            cmd.arg("--");
        }
        if fixed.is_none() {
            cmd.arg("--port").arg(addr.port().to_string());
        }
        if cli == "webpack" && script.contains("--open") {
            cmd.arg("--no-open");
        }
        cmd.arg(if cli == "next" {
            "--hostname"
        } else {
            "--host"
        })
        .arg("127.0.0.1");
    }
    #[cfg(unix)]
    let (mut child, _group) = start(&mut cmd)?;
    #[cfg(not(unix))]
    let mut child = cmd.spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            bail!("project server exited ({status})")
        }
        if ready(addr).unwrap_or(false) {
            break;
        }
        if start.elapsed() > Duration::from_secs(90) {
            child.kill()?;
            child.wait()?;
            bail!("project did not listen on {addr}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    started(
        &json!([{"root":root,"entry":"project","engine":"project","url":format!("http://{addr}/")}]),
        format,
    )?;
    let status = child.wait()?;
    ensure!(status.success(), "project stopped ({status})");
    Ok(())
}
