// Declare wire names, Rust types and advertised MCP fields together.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

macro_rules! request {
    ($name:ident, $tool:literal, $description:literal, $( $field:ident : $ty:ty => $key:literal : $schema:expr ),* $(,)?) => {
        #[derive(Deserialize,serde::Serialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $(#[serde(rename=$key,skip_serializing_if="Option::is_none")] pub $field: Option<$ty>,)*
        }
        impl $name {
            fn tool() -> Value {
                json!({"name":$tool,"description":$description,
                    "inputSchema":{"type":"object","additionalProperties":false,
                    "properties":{$($key:$schema),*}}})
            }
        }
    }
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct After {
    pub path: String,
    pub sha256: String,
}

fn text() -> Value {
    json!({"type":"string"})
}
fn number() -> Value {
    json!({"type":"integer","minimum":0})
}

request!(Preview,"preview","URL, revisions and errors. Select CSS to inspect the page. Request a fresh Chrome image with screenshot. Wait for a disk write with after.",
    selector:String=>"selector":text(), viewer:String=>"viewer":text(),
    expect:String=>"expect":text(), route:String=>"route":text(),
    screenshot:bool=>"screenshot":json!({"type":"boolean"}),
    wait_ms:u64=>"waitMs":json!({"type":"integer","minimum":0,"maximum":5000}),
    after:After=>"after":json!({"type":"object","properties":{"path":text(),"sha256":text()},"required":["path","sha256"],"additionalProperties":false}),
    base:u64=>"base":number(),
);
request!(Lint,"lint","Run project rules on saved source. Filter by path or ignore exact rule IDs.",
    path:String=>"path":text(),base:u64=>"base":number(),
    ignore:Vec<String> =>"ignore":json!({"type":"array","items":text()}),
    severity:String=>"severity":json!({"enum":["error","warning","all"]}),
    limit:u64=>"limit":number(),
    tools:Vec<String> =>"tools":json!({"type":"array","items":{"enum":["typescript","biome","eslint","ast-grep"]}}),
    config:BTreeMap<String,String> =>"config":json!({"type":"object","additionalProperties":text()}),
);
request!(Build,"build","Build saved source. Return pinned review and ZIP links. Pass the last build ID as since for changes.",
    manifest:bool=>"manifest":json!({"type":"boolean"}),base:u64=>"base":number(),since:String=>"since":text(),
    mode:String=>"mode":json!({"enum":["client","static","hydrate","chunks","web","vite"]}),
);
request!(Read,"read","List sources or read a file with its full SHA-256.",
    path:String=>"path":text(),offset:usize=>"offset":number(),
);

#[derive(PartialEq, Clone, Copy)]
pub enum Access {
    Standard,
    Source,
}

pub fn tools(access: Access) -> Value {
    let mut tools = vec![Preview::tool(), Lint::tool(), Build::tool()];
    if access == Access::Source {
        let hunk = json!({"type":"object","properties":{"old":{"type":"string","minLength":1},"new":text(),"replace_all":{"type":"boolean"}},"required":["old","new"],"additionalProperties":false});
        tools.push(Read::tool());
        tools.push(json!({"name":"edit","description":"Replace exact text in one file. Use if_sha256 from read. Each hunk matches the original.",
            "inputSchema":{"type":"object","properties":{"path":text(),"old":hunk["properties"]["old"],"new":text(),
            "if_sha256":text(),"replace_all":{"type":"boolean"},"edits":{"type":"array","minItems":1,"maxItems":100,"items":hunk}},
            "additionalProperties":false,"required":["path"],"oneOf":[{"required":["old","new"]},{"required":["edits"]}]}}));
    }
    Value::Array(tools)
}
