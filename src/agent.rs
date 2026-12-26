// CLI and stdio MCP use the same loopback credentials and workspace API.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, Write},
    net::SocketAddrV4,
    time::Duration,
};

pub struct Client {
    base: String,
    auth: String,
    http: ureq::Agent,
}

fn tools() -> Value {
    let revision = json!({"type":"integer","minimum":0});
    json!([
        {"name":"check","description":"Lint the saved revision with project rules. Filter results by exact rule id. Inspect failures, summary and ok.","inputSchema":{"type":"object","properties":{"base":revision,"tools":{"type":"array","items":{"enum":["typescript","biome","eslint","ast-grep"]}},"config":{"type":"object","additionalProperties":{"type":"string"}},"path":{"type":"string"},"ignore":{"type":"array","items":{"type":"string"}},"severity":{"enum":["all","error","warning"]},"limit":revision}}},
        {"name":"screenshot","description":"Capture a PNG of the current revision in fresh Chrome. Returns an image for visual review.","inputSchema":{"type":"object","properties":{"base":revision,"selector":{"type":"string"},"waitMs":revision}}},
        {"name":"page","description":"Inspect the selected preview or launch a temporary browser. Returns text, controls, styles and runtime errors.","inputSchema":{"type":"object","properties":{"base":revision,"viewer":{"type":"string"},"route":{"type":"string"},"selector":{"type":"string"},"expect":{"type":"string"},"waitMs":revision}}},
        {"name":"files","description":"Expose selected paths for direct filesystem edits. Returns a private writable directory.","inputSchema":{"type":"object","properties":{"paths":{"type":"array","items":{"type":"string"}}},"required":["paths"]}},
        {"name":"source","description":"Return saved project source files for export.","inputSchema":{"type":"object","properties":{"base":revision},"required":["base"]}},
        {"name":"comments","description":"Read or add review comments on a pinned revision.","inputSchema":{"type":"object","properties":{"base":revision,"comment":{"type":"object","properties":{"text":{"type":"string"}}}},"required":["base"]}},
        {"name":"locate","description":"Get a revision-bound target by source path, tag and zero-based index.","inputSchema":{"type":"object","properties":{"base":revision,"path":{"type":"string"},"tag":{"type":"string"},"index":revision},"required":["base","path"]}},
        {"name":"verify","description":"Check an open preview by selector. Optionally click, assert text or locate its source. Choose viewer from preview.","inputSchema":{"type":"object","properties":{"base":revision,"viewer":{"type":"string"},"route":{"type":"string"},"selector":{"type":"string"},"action":{"enum":["read","click","locate","selection"]},"expect":{"type":"string"},"after":{"type":"string"}},"required":["base"]}},
        {"name":"save","description":"Save the complete current draft.","inputSchema":{"type":"object","properties":{"base":revision},"required":["base"]}},
        {"name":"diff","description":"Read pending source changes against the saved revision.","inputSchema":{"type":"object","properties":{"base":revision},"required":["base"]}},
        {"name":"restore","description":"Restore a checkpoint as a new revision or discard drafts if revision is omitted.","inputSchema":{"type":"object","properties":{"base":revision,"revision":revision},"required":["base"]}},
        {"name":"pair","description":"Open a one-use link for a user to attach a Chrome preview. It expires after 60 seconds.","inputSchema":{"type":"object","properties":{}}},
        {"name":"unpair","description":"Disconnect and revoke a paired viewer.","inputSchema":{"type":"object","properties":{"viewer":{"type":"string"}},"required":["viewer"]}},
        {"name":"state","description":"Read the draft revision, compiler error and viewer status.",
         "inputSchema":{"type":"object","properties":{}}},
        {"name":"preview","description":"Get the user preview URL and last rendered h1. After edits use waitMs 2000 to await the current browser receipt. Ready is false without a connected viewer.",
         "inputSchema":{"type":"object","properties":{"waitMs":{"type":"integer","minimum":0,"maximum":5000}}}},
        {"name":"inspect","description":"List workspace files and npm imports. Give a path to read its source, SHA-256 and resolved imports. Use offset to continue a long file.",
         "inputSchema":{"type":"object","properties":{"path":{"type":"string"},"offset":{"type":"integer","minimum":0}}}},
        {"name":"build","description":"Build the exact current revision and return the user preview URL, downloadable static ZIP URL and file manifest. Review and ZIP links are pinned for this session. Pass known filename-to-hash pairs to see changed files.",
         "inputSchema":{"type":"object","properties":{"base":revision,"mode":{"enum":["client","chunks","static","hydrate","web","vite"]},"known":{"type":"object","additionalProperties":{"type":"string"}}},"required":["base"]}},
        edit_tool(&revision)
    ])
}

fn edit_tool(revision: &Value) -> Value {
    let hunk = json!({"type":"object","properties":{
        "old":{"type":"string","minLength":1},"new":{"type":"string"},"replace_all":{"type":"boolean"}
    },"required":["old","new"],"additionalProperties":false});
    let changes = json!({"type":"object","additionalProperties":{"anyOf":[{"type":"string"},{"type":"null"},{"type":"object","properties":{"find":{"type":"string"},"replace":{"type":"string"}},"required":["find","replace"]},{"type":"object","properties":{"append":{"type":"string"},"tail":{"type":"string"}},"required":["append"]}]}});
    json!({"name":"edit","description":"Use path with exact old/new or edits against one original file. Guard with if_sha256 from inspect. For streaming, file batches or visual targets supply base.",
         "inputSchema":{"type":"object","properties":{
            "path":{"type":"string","minLength":1},"old":hunk["properties"]["old"],"new":{"type":"string"},
            "replace_all":{"type":"boolean"},"edits":{"type":"array","minItems":1,"maxItems":100,"items":hunk},
            "if_sha256":{"type":"string"},"match_mode":{"enum":["exact"]},
            "base":revision,
            "target":{"type":"object"},"scope":{"enum":["all"]},
            "field":{"enum":["text","class","href","src","style","image","link","icon","video","map","copy","delete"]},
            "value":{"type":["string","object"]},"draft":{"type":"boolean"},"dryRun":{"type":"boolean"},
            "changes":changes
         },"additionalProperties":false,"oneOf":[
            {"required":["path","old","new"]},{"required":["path","edits"]},
            {"required":["base","changes"]},{"required":["base","target","field"]}]}})
}

impl Client {
    pub fn local(root: &std::path::Path) -> Result<Self> {
        let file = root.join(".livepage/session.json");
        // An empty foreground project can announce its browser URL before
        // it finishes writing the local credentials. Only wait on a live lock.
        #[cfg(unix)]
        if !file.exists()
            && let Ok(dir) = std::fs::File::open(root)
            && matches!(
                dir.try_lock_shared(),
                Err(std::fs::TryLockError::WouldBlock)
            )
        {
            for _ in 0..100 {
                if file.is_file() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        ensure!(
            file.is_file(),
            "no preview in {}. Run livepage dev",
            root.display()
        );
        let data: Value = serde_json::from_slice(&std::fs::read(file)?)?;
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
        let addr: SocketAddrV4 = url
            .trim_end_matches('/')
            .strip_prefix("http://")
            .context("expected a local HTTP URL")?
            .parse()?;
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
            auth: format!("Bearer {token}"),
            http: config.into(),
        })
    }

    pub fn bundle(&self, input: &Value) -> Result<Vec<u8>> {
        let mut response = self
            .http
            .post(format!("{}bundle", self.base))
            .header("Authorization", &self.auth)
            .header("Content-Type", "application/json")
            .send(serde_json::to_vec(input)?)?;
        ensure!(
            response.status().is_success(),
            "{}",
            response.body_mut().read_to_string()?
        );
        Ok(response
            .body_mut()
            .with_config()
            .limit(128 << 20)
            .read_to_vec()?)
    }

    pub fn call(&self, name: &str, input: &Value) -> Result<Value> {
        ensure!(input.is_object(), "expected a JSON object");
        if name == "screenshot" {
            let mut q = input.clone();
            q["screenshot"] = json!(true);
            return self.call("page", &q);
        }
        let url = if name == "stop" {
            format!("{}stop", self.base)
        } else {
            format!("{}v1/{name}", self.base)
        };
        let mut response = match name {
            "state" => self
                .http
                .get(url)
                .header("Authorization", &self.auth)
                .call()?,
            "pair" | "unpair" | "stop" | "check" | "page" | "files" | "inspect" | "edit"
            | "preview" | "build" | "locate" | "verify" | "comments" | "source" | "diff"
            | "restore" | "save" => self
                .http
                .post(url)
                .header("Authorization", &self.auth)
                .header("Content-Type", "application/json")
                .send(serde_json::to_vec(input)?)?,
            _ => bail!("unknown workspace tool: {name}"),
        };
        let status = response.status();
        let body = response.body_mut().read_to_string()?;
        if !status.is_success() {
            let error = serde_json::from_str::<Value>(&body).unwrap_or_default();
            if name == "edit" && error["error"].is_string() {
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

    fn rpc(&self, request: Value) -> Option<Value> {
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
                   "serverInfo":{"name":"livepage","version":env!("CARGO_PKG_VERSION")}})
            }
            Some("ping") => json!({}),
            Some("tools/list") => json!({"tools":tools()}),
            Some("tools/call") => {
                let Some(name) = params["name"].as_str() else {
                    return Some(error(-32602, "missing tool name"));
                };
                let empty = json!({});
                let (failed, text) = match self
                    .call(name, params.get("arguments").unwrap_or(&empty))
                {
                    Ok(value) if name == "screenshot" && value["png"].is_string() => {
                        return Some(json!({"jsonrpc":"2.0","id":id,"result":{
                            "content":[{"type":"image","mimeType":"image/png","data":value["png"]},
                            {"type":"text","text":json!({"revision":value["revision"],"issues":value["issues"]}).to_string()}],
                            "isError":value["ok"]==false}}));
                    }
                    Ok(value) => (
                        value.get("error").is_some_and(|e| !e.is_null()) || value["ok"] == false,
                        value.to_string(),
                    ),
                    Err(err) => (true, err.to_string()),
                };
                json!({"content":[{"type":"text","text":text}],"isError":failed})
            }
            _ => return Some(error(-32601, "method not found")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }

    pub fn stdio(&self) -> Result<()> {
        let mut out = io::stdout().lock();
        for line in io::stdin().lock().lines() {
            let response = match serde_json::from_str(&line?) {
                Ok(request) => self.rpc(request),
                Err(_) => Some(
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}}),
                ),
            };
            if let Some(value) = response {
                writeln!(out, "{value}")?;
                out.flush()?;
            }
        }
        Ok(())
    }
}
