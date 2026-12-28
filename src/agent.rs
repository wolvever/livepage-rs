// CLI and stdio MCP use the same loopback credentials and workspace API.
use crate::interface::{self, Access};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, Write},
    net::SocketAddrV4,
    time::Duration,
};

pub struct Client {
    base: String,
    host: String,
    auth: String,
    http: ureq::Agent,
}

impl Client {
    pub fn local(root: &std::path::Path) -> Result<Self> {
        let file = root.join(".livepage/session.json");
        // A killed process leaves a session file behind. The directory
        // lease, held until registration is removed, is the live signal.
        #[cfg(unix)]
        {
            let dir = std::fs::File::open(root)?;
            match dir.try_lock_shared() {
                Ok(()) => bail!("no preview in {}. Run livepage dev", root.display()),
                Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
                Err(std::fs::TryLockError::WouldBlock) => {}
            }
        }
        // A blank or cached project may announce its URL before registration. Probe
        // once on the normal path and retry only while the file is absent.
        let attempts = if cfg!(unix) { 400 } else { 0 };
        let mut left = attempts;
        let data = loop {
            match std::fs::read(&file) {
                Ok(bytes) => break bytes,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    ensure!(
                        left > 0,
                        "no preview in {}. Run livepage dev",
                        root.display()
                    );
                    left -= 1;
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(e.into()),
            }
        };
        let data: Value = serde_json::from_slice(&data)?;
        Self::connect(
            data["url"].as_str().context("missing URL")?,
            data["token"].as_str().context("missing token")?,
        )
    }

    pub fn environment(url: &str) -> Result<Self> {
        Self::connect(
            url,
            &env::var("LIVEPAGE_TOKEN").context("set LIVEPAGE_TOKEN")?,
        )
    }

    fn connect(url: &str, token: &str) -> Result<Self> {
        let host = url
            .trim_end_matches('/')
            .strip_prefix("http://")
            .context("expected a local HTTP URL")?;
        // A pool may rotate the advertised site for Chrome. Keep the
        // control connection numeric, without DNS or proxy resolution.
        let addr: SocketAddrV4 = if let Some(port) = host.strip_prefix("localhost:") {
            let port = port.parse::<u16>()?;
            ensure!(
                host == format!("localhost:{port}"),
                "invalid workspace host"
            );
            SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, port)
        } else {
            host.parse()?
        };
        ensure!(addr.ip().is_loopback(), "expected a loopback workspace");
        ensure!(!token.is_empty(), "empty token");
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build();
        Ok(Self {
            base: format!("http://{addr}/"),
            host: host.to_owned(),
            auth: format!("Bearer {token}"),
            http: config.into(),
        })
    }

    pub fn bundle(&self, input: &Value) -> Result<Vec<u8>> {
        let mut response = self
            .http
            .post(format!("{}v2/build", self.base))
            // A fresh project build can outlast a normal control request.
            .config()
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .header("Host", &self.host)
            .header("Authorization", &self.auth)
            .header("Accept", "application/zip")
            .header("Content-Type", "application/json")
            .send(serde_json::to_vec(input)?)?;
        if !response.status().is_success() {
            let code = response.status();
            let body = response.body_mut().read_to_string()?;
            let error = serde_json::from_str::<Value>(&body).unwrap_or_default();
            bail!("{}", error["error"].as_str().unwrap_or(code.as_str()));
        }
        Ok(response
            .body_mut()
            .with_config()
            .limit(128 << 20)
            .read_to_vec()?)
    }

    pub fn call(&self, name: &str, input: &Value) -> Result<Value> {
        ensure!(input.is_object(), "expected a JSON object");
        let url = format!("{}v2/", self.base);
        let auth = &self.auth;
        let mut response = match name {
            "preview" | "lint" | "build" => self
                .http
                .post(format!("{url}{name}"))
                .header("Host", &self.host)
                .header("Authorization", auth)
                .header("Content-Type", "application/json")
                .send(serde_json::to_vec(input)?)?,
            "read" => {
                let read = interface::Read::deserialize(input)?;
                let mut req = self
                    .http
                    .get(format!("{url}source"))
                    .header("Host", &self.host)
                    .header("Authorization", auth);
                if let Some(path) = read.path {
                    req = req.query("path", path);
                }
                if let Some(offset) = read.offset {
                    req = req.query("offset", offset.to_string());
                }
                req.call()?
            }
            "edit" => self
                .http
                .patch(format!("{url}source"))
                .header("Host", &self.host)
                .header("Authorization", auth)
                .header("Content-Type", "application/json")
                .send(serde_json::to_vec(input)?)?,
            "connect" => self
                .http
                .post(format!("{url}viewers"))
                .header("Host", &self.host)
                .header("Authorization", auth)
                .header("Content-Type", "application/json")
                .send("{}")?,
            "disconnect" => {
                let id = input["viewer"].as_str().context("expected a viewer ID")?;
                ensure!(
                    id.starts_with('p')
                        && id.len() == 49
                        && id[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                    "invalid viewer ID"
                );
                self.http
                    .delete(format!("{url}viewers/{id}"))
                    .header("Host", &self.host)
                    .header("Authorization", auth)
                    .call()?
            }
            "stop" => self
                .http
                .delete(format!("{url}session"))
                .header("Host", &self.host)
                .header("Authorization", auth)
                .call()?,
            _ => bail!("unknown workspace tool: {name}"),
        };
        let status = response.status();
        let body = response.body_mut().read_to_string()?;
        if !status.is_success() {
            let error = serde_json::from_str::<Value>(&body).unwrap_or_default();
            if error["error"].is_string() {
                return Ok(error);
            }
            bail!(
                "{}",
                error["error"].as_str().unwrap_or(if body.is_empty() {
                    status.as_str()
                } else {
                    &body
                })
            );
        }
        Ok(serde_json::from_str(&body)?)
    }

    fn rpc(&self, request: Value, tools: &Value) -> Option<Value> {
        let id = request.get("id")?;
        let error = |code: i32, message: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
        let params = &request["params"];
        let result = match request["method"].as_str() {
            Some("initialize") => {
                let supported = ["2024-11-05", "2025-03-26", "2025-06-18"];
                let version = params["protocolVersion"]
                    .as_str()
                    .filter(|v| supported.contains(v))
                    .unwrap_or("2025-11-25");
                json!({"protocolVersion":version,"capabilities":{"tools":{}},
                   "instructions":"Edit project files directly. Use preview with expect or after to confirm updates. Pass viewer for a connected tab. Use sandbox:true for screenshots or click and fill steps. Inspect controls for refs. Build returns a ZIP link.",
                   "serverInfo":{"name":"livepage","version":env!("CARGO_PKG_VERSION")}})
            }
            Some("ping") => json!({}),
            Some("tools/list") => json!({"tools":tools}),
            Some("tools/call") => {
                let Some(name) = params["name"].as_str() else {
                    return Some(error(-32602, "missing tool name"));
                };
                if !tools.as_array()?.iter().any(|tool| tool["name"] == name) {
                    return Some(json!({"jsonrpc":"2.0","id":id,"result":{"isError":true,
                        "content":[{"type":"text","text":format!("unknown tool: {name}")}]}}));
                }
                let empty = json!({});
                let (failed, text) = match self
                    .call(name, params.get("arguments").unwrap_or(&empty))
                {
                    Ok(value) if name == "preview" && value["png"].is_string() => {
                        return Some(json!({"jsonrpc":"2.0","id":id,"result":{
                            "content":[{"type":"image","mimeType":"image/png","data":value["png"]},
                            {"type":"text","text":json!({"revision":value["revision"],"issues":value["issues"]}).to_string()}],
                            "isError":value["ok"]==false}}));
                    }
                    Ok(mut value) => {
                        let failed = value.get("error").is_some_and(|e| !e.is_null())
                            || value["ok"] == false;
                        if name == "preview"
                            && !failed
                            && let Some(fields) = value.as_object_mut()
                        {
                            if fields.contains_key("text") {
                                // A DOM response identifies the selected tab. Discovery metadata
                                // belongs to a status request and can list many unrelated viewers.
                                for key in ["viewers", "clients", "heading", "url", "ready"] {
                                    fields.remove(key);
                                }
                            }
                            fields.remove("pid");
                            fields.retain(|_, v| {
                                !v.is_null() && !v.as_array().is_some_and(Vec::is_empty)
                            });
                        }
                        (failed, value.to_string())
                    }
                    Err(err) => (true, err.to_string()),
                };
                json!({"content":[{"type":"text","text":text}],"isError":failed})
            }
            _ => return Some(error(-32601, "method not found")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }

    pub fn stdio(&self, access: Access) -> Result<()> {
        let tools = interface::tools(access);
        let send = |response: Option<Value>| -> Result<()> {
            if let Some(value) = response {
                let mut out = io::stdout().lock();
                writeln!(out, "{value}")?;
                out.flush()?;
            }
            Ok(())
        };
        // Keep source operations ordered. A slow checker must not hold up preview
        // or ping. Limit each connection to a single outstanding lint worker.
        std::thread::scope(|scope| {
            let mut pending = None;
            let lint = |request| send(self.rpc(request, &tools));
            for line in io::stdin().lock().lines() {
                let Ok(request) = serde_json::from_str::<Value>(&line?) else {
                    send(Some(
                        json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}}),
                    ))?;
                    continue;
                };
                if request["method"] == "tools/call" && request["params"]["name"] == "lint" {
                    finish(pending.take())?;
                    pending = Some(
                        std::thread::Builder::new().spawn_scoped(scope, move || lint(request))?,
                    );
                } else {
                    send(self.rpc(request, &tools))?;
                }
            }
            finish(pending)
        })
    }
}

fn finish(task: Option<std::thread::ScopedJoinHandle<'_, Result<()>>>) -> Result<()> {
    if let Some(task) = task {
        task.join()
            .map_err(|_| anyhow::anyhow!("lint worker stopped"))??;
    }
    Ok(())
}
