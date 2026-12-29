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
    if kind == "scss"
        && let Some(css) = flat_scss(text)
    {
        return Ok(css);
    }
    let result = tools
        .run(json!({"sheet":kind,"path":path,"source":text}))
        .map_err(|err| anyhow::anyhow!("cannot resolve {path}: {err}"))?;
    ensure!(
        !result.contains("url(") && !result.contains("@import"),
        "cannot resolve style URLs in {path}"
    );
    Ok(result)
}

// Only substitute whole declaration values. Reject nested rules, comments,
// interpolation, custom properties and expressions as a single unit.
fn flat_scss(text: &str) -> Option<String> {
    fn ident(s: &str) -> bool {
        s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    }
    let mut rest = text.trim_ascii();
    if !rest.starts_with('$') || text.contains('\x0b') {
        return None;
    }
    let mut vars = std::collections::BTreeMap::new();
    while let Some(source) = rest.strip_prefix('$') {
        let (assignment, tail) = source.split_once(';')?;
        let (name, value) = assignment.split_once(':')?;
        let name = name.trim_ascii_end();
        if !ident(name) || vars.insert(name, scalar(value.trim_ascii())?).is_some() {
            return None;
        }
        rest = tail.trim_ascii_start();
    }

    let mut output = String::with_capacity(text.len());
    while !rest.is_empty() {
        let (selector, block) = rest.split_once('{')?;
        let selector = selector.trim_ascii_end();
        if !ident(selector.strip_prefix(['.', '#']).unwrap_or(selector)) {
            return None;
        }
        let (body, tail) = block.split_once('}')?;
        output.push_str(selector);
        output.push('{');
        let body = body.trim_ascii_end();
        let body = body.strip_suffix(';').unwrap_or(body);
        for (i, declaration) in body.split(';').enumerate() {
            let (property, value) = declaration.split_once(':')?;
            let property = property.trim_ascii();
            if !ident(property) {
                return None;
            }
            if i != 0 {
                output.push(';');
            }
            output.push_str(property);
            output.push(':');
            let value = value.trim_ascii();
            if let Some(name) = value.strip_prefix('$') {
                output.push_str(vars.get(name)?);
            } else {
                output.push_str(&scalar(value)?);
            }
        }
        output.push('}');
        rest = tail.trim_ascii_start();
    }
    Some(output)
}

fn scalar(value: &str) -> Option<String> {
    if let Some(hex) = value.strip_prefix('#') {
        if !matches!(hex.len(), 3 | 6) {
            return None;
        }
        let (r, g, b, _) = cssparser::color::parse_hash_color(hex.as_bytes()).ok()?;
        // Dart Sass prefers the shortest opaque color, breaking ties by name.
        let hex = if [r, g, b].iter().all(|c| c % 17 == 0) {
            format!("#{:x}{:x}{:x}", r / 17, g / 17, b / 17)
        } else {
            format!("#{r:02x}{g:02x}{b:02x}")
        };
        let named = cssparser::color::all_named_colors()
            .filter(|(name, rgb)| *rgb == (r, g, b) && name.len() <= hex.len())
            .map(|(name, _)| name)
            .min_by_key(|name| (name.len(), *name));
        return Some(named.map_or(hex, str::to_owned));
    }
    let unit = value.trim_start_matches(|c: char| c.is_ascii_digit());
    let number = value.strip_suffix(unit)?;
    (matches!(unit, "" | "px" | "rem" | "em" | "%" | "vh" | "vw")
        && number.parse::<u32>().is_ok()
        && (number == "0" || !number.starts_with('0')))
    .then(|| value.to_owned())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_scss_matches_compressed_dart_sass() {
        for (source, expected) in [
            (
                "$ink: #112233; .tone { border-color: $ink; color: #ffffff }",
                ".tone{border-color:#123;color:#fff}",
            ),
            (
                "$accent: #f00; $gap: 12px; .badge { color:$accent; margin: $gap; width: 100%; } #bar{padding:0;}",
                ".badge{color:red;margin:12px;width:100%}#bar{padding:0}",
            ),
            (
                "$ink:#808080; $size:1rem; div {background-color:$ink;line-height:$size}",
                "div{background-color:gray;line-height:1rem}",
            ),
        ] {
            assert_eq!(flat_scss(source).as_deref(), Some(expected));
        }
    }

    #[test]
    fn ambiguous_scss_needs_the_project_compiler() {
        for source in [
            "$c:#abc;.x{color:$missing}",
            "$c:#abc;.x{--ink:$c}",
            "$c:#abc;.x{color:$c",
            "$c:#abc;.x{.y{color:$c}}",
            "$c:#abc;.x{color:darken($c, 5%)}",
            "$c:#abc;.x{content:'$c'}",
            "$c:#abc;.x{color:#{$c}}",
            "$c:#abc;.x{/* note */ color:$c}",
            "$a:1px;div{width:$a + 1px}",
            "$a:1px;div{width:$a}not a rule",
            "$c:#abc !default;.x{color:$c}",
            "$c:#abc;.x{color:$c;} @include extra;",
        ] {
            assert!(flat_scss(source).is_none(), "{source}");
        }
    }
}
