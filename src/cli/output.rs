use anyhow::Result;
use serde_json::Value;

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
pub fn show(name: &str, v: &Value, machine: super::Format) -> Result<bool> {
    let ok = v["ok"] != false && v["error"].is_null();
    if machine == super::Format::Json {
        println!("{v}");
        return Ok(ok);
    }
    let rev = &v["revision"];
    if let Some(error) = v["error"].as_str() {
        eprintln!("error: {}", short(error));
        return Ok(false);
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
        "preview" if v["output"].is_string() => println!("{}  r{rev}", text(&v["output"])),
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
        "prepare" => println!(
            "{} compiled, {} reused, CSS {}, npm {}",
            v["compiled"],
            v["reused"],
            text(&v["tailwind"]),
            text(&v["vendor"])
        ),
        "preview" => {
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
        "build" if v["bytes"].is_number() => println!(
            "{}  {} B  {} changed  {}",
            text(&v["output"]),
            v["bytes"],
            v["changed"],
            text(&v["source"])
        ),
        "build" => println!("{}", text(&v["output"])),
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
