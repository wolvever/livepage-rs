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
        "pair" | "preview" => println!("{}", text(&v["url"])),
        "unpair" => println!("revoked {}", v["revoked"]),
        "stop" => println!("stopped"),
        "state" if v["waiting"] == true => println!("waiting for entry"),
        "edit" | "state" | "save" | "restore"
            if !rev.is_null() && v["savedRevision"].is_number() =>
        {
            let state = if v["savedRevision"] == *rev {
                "saved"
            } else {
                "draft"
            };
            println!("r{rev} {state}");
        }
        "warm" => println!(
            "{} compiled, {} reused, CSS {}, npm {}",
            v["compiled"],
            v["reused"],
            text(&v["tailwind"]),
            text(&v["vendor"])
        ),
        "inspect" if v["source"].is_string() => println!("{}", text(&v["source"])),
        "inspect" => println!(
            "r{rev} {}  {} files",
            text(&v["entry"]),
            v["files"].as_array().map_or(0, Vec::len)
        ),
        "files" => println!("{}", text(&v["directory"])),
        "page" => {
            println!("r{rev} {}  {}", text(&v["route"]), short(text(&v["text"])));
            if let Some(controls) = v["controls"].as_array().filter(|c| !c.is_empty()) {
                println!(
                    "{} controls  {}",
                    controls.len(),
                    short(
                        &controls
                            .iter()
                            .take(8)
                            .map(|c| text(&c["label"]))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    )
                );
            }
        }
        "screenshot" => println!("{}  r{rev}", text(&v["output"])),
        "build" if v["output"].is_string() => println!(
            "{}  {} B  {} changed  {}",
            text(&v["output"]),
            v["bytes"],
            v["changed"],
            text(&v["source"])
        ),
        "build" => println!("r{rev}  {}", text(&v["downloadUrl"])),
        "lint" | "check" => {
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
    if matches!(name, "page" | "screenshot") {
        for e in v["issues"].as_array().into_iter().flatten() {
            eprintln!("error: {}", short(text(e)))
        }
    }
    Ok(ok)
}
