use super::Format;
use anyhow::Result;
use serde_json::Value;
use std::path::Path;

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
fn short(s: &str) -> String {
    let line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 240 {
        line
    } else {
        line.chars().take(239).chain(['…']).collect()
    }
}

// Only command arguments need shell quoting. Keep file paths and links
// on their own lines so tools can read them directly.
fn quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./-".contains(&b))
    {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn waiting() {
    println!("Add index.html, App.tsx or App.vue");
}

pub(super) fn started(row: &Value) {
    let root = text(&row["root"]);
    let project = row["engine"] == "project";
    let label = if row["waiting"] == true {
        "waiting for entry"
    } else {
        text(&row["entry"])
    };
    println!("{}  {label}", text(&row["url"]));
    if project {
        println!("{root}  Stop with Ctrl+C");
        return;
    }
    if row["waiting"] == true {
        waiting();
    }
    let dir = quote(root);
    println!("Inspect  livepage -C {dir} preview");
    println!("Stop     livepage stop {dir}");
}

pub(super) fn cache(
    root: &Path,
    value: &Value,
    machine: Format,
    entry: Option<&str>,
) -> Result<bool> {
    if machine == Format::Json {
        println!("{value}");
    } else {
        let path = text(&value["path"]);
        if let Some(deps) = value.get("dependencies") {
            let action = if deps["hit"] == true {
                "Reused"
            } else {
                "Installed"
            };
            println!("{action}  {} dependencies", text(&deps["manager"]));
            if deps["reconciled"] == true {
                println!(
                    "Lockfile out of sync. Resolved in the cache. Project lockfile unchanged."
                );
            }
        }
        println!("{path}");
        if let Some(bytes) = value["bytes"].as_u64() {
            let status = if value["hit"] == true {
                "Reused"
            } else {
                "Cached"
            };
            println!("{status}  {bytes} B");
        } else {
            show("cache", value, machine)?;
        }
        let arg = entry
            .filter(|_| value.get("digest").is_none())
            .map(|name| format!(" --entry {}", quote(name)))
            .unwrap_or_default();
        println!(
            "Reuse   livepage serve {} --cache {}{arg}",
            quote(&root.to_string_lossy()),
            quote(path)
        );
        if value["build"] == true {
            println!(
                "Export  livepage build {} --cache {} --zip ../site.zip",
                quote(&root.to_string_lossy()),
                quote(path)
            );
        }
    }
    Ok(true)
}

pub(super) fn build(root: &Path, value: Value, machine: Format) -> Result<bool> {
    if machine == Format::Json {
        println!("{value}");
        return Ok(true);
    }
    let name = text(&value["output"]);
    if value["source"] == "project" && name == "project-defined" {
        println!(
            "Built in {}. Check the build script for its output path.",
            root.display()
        );
        return Ok(true);
    }
    let path = root.join(name);
    let entry = path.join("index.html");
    let site = entry.is_file();
    println!("{}", if site { &entry } else { &path }.display());
    if value["bytes"].is_number() {
        println!(
            "{} B  {} changed  {}",
            value["bytes"],
            value["changed"],
            text(&value["source"])
        );
    }
    if site {
        let dir = quote(&path.to_string_lossy());
        println!("Preview  livepage preview --dist {dir}");
        let zip = path.with_added_extension("zip");
        if !zip.exists() {
            println!(
                "ZIP      livepage build --dist {dir} --zip {}",
                quote(&zip.to_string_lossy())
            );
        }
    }
    Ok(true)
}

pub(super) fn preview(v: &Value, machine: Format, cwd: Option<&str>) -> Result<bool> {
    if machine == Format::Json {
        return show("preview", v, machine);
    }
    let cmd = cwd.map_or_else(
        || "livepage".to_owned(),
        |s| format!("livepage -C {}", quote(s)),
    );
    let ok = show("preview", v, machine)?;
    if v["revoked"].is_boolean() || v["output"].is_string() {
        return Ok(ok);
    }
    if v["expiresIn"].is_number() {
        let id = quote(text(&v["viewer"]));
        println!("Inspect  {cmd} preview --viewer {id}");
        println!("Revoke   {cmd} preview --disconnect {id}");
    } else if v["waiting"] == true {
        waiting();
    } else if v["error"].is_string() {
        if v["error"] == "No matching element" || v["error"] == "Expected text missing" {
            if let Some(id) = v["viewer"].as_str() {
                println!("Inspect  {cmd} preview --viewer {}", quote(id));
            } else {
                println!("Inspect  {cmd} preview --sandbox");
            }
        }
    } else if !v["text"].is_string() {
        println!("Inspect  {cmd} preview --sandbox");
        if !Path::new("preview.png").exists() {
            println!("Capture  {cmd} preview --screenshot preview.png");
        }
        if let Some(id) = v["viewers"][0].as_str() {
            println!("Tab      {cmd} preview --viewer {}", quote(id));
        } else {
            println!("Connect  {cmd} preview --connect");
        }
    } else if v["browserSession"] == "sandbox"
        && v["completed"].is_null()
        && let Some(controls) = v["controls"].as_array()
        && let Some(id) = controls
            .iter()
            .take(8)
            .find(|c| c["disabled"] != true && c["tag"] == "button")
            .and_then(|c| c["ref"].as_str())
    {
        // Describe the syntax without running any page action.
        let steps = serde_json::json!([{"click":id}]);
        println!(
            "Example  {cmd} preview --steps {}",
            quote(&steps.to_string())
        );
    }
    Ok(ok)
}

pub fn show(name: &str, v: &Value, machine: Format) -> Result<bool> {
    let ok = v["ok"] != false && v["error"].is_null();
    if machine == Format::Json {
        println!("{v}");
        return Ok(ok);
    }
    let rev = &v["revision"];
    if let Some(error) = v["error"].as_str() {
        eprintln!("error: {}", short(error));
        if let Some(actual) = v["text"].as_str().filter(|s| !s.is_empty()) {
            eprintln!("Page  {}", short(actual));
        }
        if v.get("started").is_some() {
            eprintln!(
                "Actions  started={} completed={}",
                v["started"], v["completed"]
            );
        }
        return Ok(false);
    }
    if let Some(count) = v["completed"].as_u64() {
        println!("{count} actions completed");
    }
    match name {
        "stop" => println!("stopped"),
        "preview" if v["expiresIn"].is_number() => println!(
            "{}  ({}s)\nviewer {}",
            text(&v["url"]),
            v["expiresIn"],
            text(&v["viewer"])
        ),
        "preview" if v["revoked"].is_boolean() => println!(
            "{}",
            if v["revoked"] == true {
                "disconnected"
            } else {
                "already disconnected"
            }
        ),
        "preview" if v["output"].is_string() => {
            let path = std::env::current_dir()?.join(text(&v["output"]));
            println!("{}  r{rev}", path.display());
        }
        "preview" if !v["text"].is_string() => {
            let state = if v["waiting"] == true {
                "waiting for entry"
            } else if v["savedRevision"] == *rev {
                "saved"
            } else {
                "draft"
            };
            println!("{}  r{rev} {state}", text(&v["url"]));
            if let Some(pages) = v["pages"].as_array() {
                println!(
                    "{} pages  {}",
                    pages.len(),
                    short(&pages.iter().take(6).map(text).collect::<Vec<_>>().join(" "))
                );
            }
            if let Some(tabs) = v["diagnostics"].as_object() {
                for (id, tab) in tabs {
                    let env = &tab["environment"];
                    println!(
                        "{id}  {} {}  {}x{}",
                        short(text(&env["browser"])),
                        short(text(&env["version"])),
                        env["width"],
                        env["height"]
                    );
                    for issue in tab["issues"].as_array().into_iter().flatten() {
                        eprintln!("error: {}", short(text(issue)));
                    }
                }
            }
        }
        "cache" => println!(
            "{} compiled, {} reused, CSS {}, npm {}",
            v["compiled"],
            v["reused"],
            text(&v["tailwind"]),
            text(&v["vendor"])
        ),
        "preview" => {
            if let Some(url) = v["url"].as_str() {
                println!("{url}");
            }
            println!("r{rev} {}  {}", text(&v["route"]), short(text(&v["text"])));
            if let Some(browser) = v["environment"]["browser"].as_str() {
                let env = &v["environment"];
                println!(
                    "{browser} {}  {}x{}",
                    text(&env["version"]),
                    env["width"],
                    env["height"]
                );
            }
            if let Some(controls) = v["controls"].as_array().filter(|c| !c.is_empty()) {
                println!(
                    "{} controls  {}",
                    controls.len(),
                    short(
                        &controls
                            .iter()
                            .take(8)
                            .map(|c| format!("{} {}", text(&c["ref"]), text(&c["label"]))
                                .trim()
                                .to_owned())
                            .collect::<Vec<_>>()
                            .join(" | ")
                    )
                );
            }
        }
        "lint" => {
            for failure in v["failures"].as_array().into_iter().flatten() {
                eprintln!(
                    "error: {}: {}",
                    failure["tool"].as_str().unwrap_or("lint"),
                    short(text(&failure["message"]))
                );
            }
            if !ok
                && v["issues"].as_array().is_some_and(Vec::is_empty)
                && v["failures"].as_array().is_some_and(|f| !f.is_empty())
            {
                return Ok(false);
            }
            for item in v["issues"].as_array().into_iter().flatten() {
                println!(
                    "{}:{}:{} {} {}:{} {}",
                    text(&item["path"]),
                    item["line"],
                    item["column"],
                    text(&item["severity"]),
                    text(&item["tool"]),
                    text(&item["rule"]),
                    short(text(&item["message"]))
                );
            }
            let s = &v["summary"];
            let n = &s["errors"];
            let plural = if n == 1 { "" } else { "s" };
            print!("{n} error{plural}");
            for (key, label) in [("filtered", "filtered"), ("truncated", "more")] {
                if s[key] != 0 {
                    print!(", {} {label}", s[key]);
                }
            }
            println!();
        }
        _ => println!("{v}"),
    }
    if name == "preview" {
        for e in v["issues"].as_array().into_iter().flatten() {
            eprintln!("error: {}", short(text(e)))
        }
    }
    Ok(ok)
}
