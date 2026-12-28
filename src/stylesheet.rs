// Compile only the style block. Keep the script, imports, hot updates and
// release in the native graph. Preserve the original source for the editor.
use crate::tools::Tools;
use anyhow::{Result, ensure};
use livepage_rs::{Sfc, Unit};
use serde_json::json;

fn process(tools: &Tools, path: &str, kind: &str, text: &str) -> Result<String> {
    ensure!(
        ![
            "@use",
            "@forward",
            "@import",
            "@plugin",
            "url(",
            "javascriptEnabled"
        ]
        .iter()
        .any(|s| text.contains(s)),
        "cannot resolve external style inputs in {path}"
    );
    let result = tools
        .run(json!({"sheet":kind,"path":path,"source":text}))
        .map_err(|err| anyhow::anyhow!("cannot resolve {path}: {err}"))?;
    ensure!(
        !result.contains("url(") && !result.contains("@import"),
        "cannot resolve style URLs in {path}"
    );
    Ok(result)
}

// Only an independent final style block can be detached. The SFC compiler
// handles ordinary styles and rejects unsupported combinations as before.
pub fn split(text: &str) -> Option<(&str, &str)> {
    let i = text.find("<style")?;
    let style = text.get(i..)?;
    (text[..i].contains("</template>")
        && style.trim_end().ends_with("</style>")
        && style.matches("</style>").count() == 1
        && !style.contains("v-bind("))
    .then_some((&text[..i], style))
}

pub fn compile(tools: &Tools, previous: Option<&Unit>, path: &str, text: &str) -> Result<Sfc> {
    if !path.ends_with(".vue") {
        let kind = path.rsplit('.').next().unwrap_or_default();
        return Ok(Sfc {
            code: String::new(),
            css: process(tools, path, kind, text)?,
        });
    }
    let vue = |source: &str| -> Result<Sfc> {
        Ok(serde_json::from_str(
            &tools.run(json!({"vue":path,"source":source}))?,
        )?)
    };
    if let Some((body, style)) = split(text)
        && let Some((tag, css)) = style
            .trim_end()
            .strip_suffix("</style>")
            .and_then(|s| s.split_once('>'))
    {
        match tag.trim_end() {
            "<style module" => {
                let (css, names) = livepage_rs::scoped_classes(path, css)
                    .ok_or_else(|| anyhow::anyhow!("cannot resolve CSS module in {path}"))?;
                let mut sfc = vue(body)?;
                sfc.css = css;
                sfc.code
                    .push_str(&format!("\n__component.__cssModules={{$style:{names}}};"));
                return Ok(sfc);
            }
            "<style lang=\"scss\""
            | "<style lang='scss'"
            | "<style lang=\"less\""
            | "<style lang='less'" => {
                let mut sfc = vue(body)?;
                sfc.css = if let Some(unit) = previous
                    && unit.style_source.as_deref() == Some(style)
                {
                    unit.css.clone()
                } else {
                    process(
                        tools,
                        path,
                        if tag.contains("scss") { "scss" } else { "less" },
                        css,
                    )?
                };
                return Ok(sfc);
            }
            _ => {}
        }
    }
    vue(text)
}
