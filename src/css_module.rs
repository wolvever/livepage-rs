// Scope selectors without rewriting strings, URLs, values or comments. Delegate
// CSS Modules features outside this subset to the project's CSS pipeline.
use crate::Unit;
use cssparser::{Parser, ParserInput, Token};
use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
};

pub fn scoped_classes(path: &str, source: &str) -> Option<(String, String)> {
    if source.contains("composes:")
        || source.contains(":global")
        || source.contains(":local")
        || source.contains(":export")
        || source.contains("&")
    {
        return None;
    }
    let mut input = ParserInput::new(source);
    let mut parser = Parser::new(&mut input);
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let suffix = format!("_{:x}", hasher.finish());
    let mut names = BTreeMap::new();
    let mut css = String::with_capacity(source.len());
    let mut start = parser.position();
    while let Ok(token) = parser.next_including_whitespace_and_comments() {
        match token {
            Token::AtKeyword(_) | Token::Function(_) => return None,
            Token::Delim('.') => {
                let Token::Ident(class) = parser.next_including_whitespace_and_comments().ok()?
                else {
                    return None;
                };
                names.insert(class.to_string(), format!("{class}{suffix}"));
                css.push_str(parser.slice_from(start));
                css.push_str(&suffix);
                start = parser.position();
            }
            Token::CurlyBracketBlock => {
                parser
                    .parse_nested_block(|body| {
                        while let Ok(t) = body.next_including_whitespace_and_comments() {
                            if matches!(t, Token::CurlyBracketBlock)
                                || matches!(t, Token::Ident(k) if *k == "composes")
                            {
                                return Err(body.new_custom_error::<(), ()>(()));
                            }
                        }
                        Ok(())
                    })
                    .ok()?;
            }
            _ => {}
        }
    }
    css.push_str(parser.slice_from(start));
    let names = serde_json::to_string(&names).ok()?;
    Some((css, names))
}

pub(crate) fn compile(path: &str, source: &str) -> Option<Unit> {
    let (css, names) = scoped_classes(path, source)?;
    Some(Unit {
        css,
        code: format!("exports.__esModule=true;exports.default={names};"),
        ..Unit::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scopes_selectors_only() -> anyhow::Result<()> {
        let a = compile("a.module.css", r#".x.y:hover{content:".x"; opacity:.1}"#)
            .ok_or_else(|| anyhow::anyhow!("CSS"))?;
        assert!(
            a.css.starts_with(".x_")
                && a.css.contains(".y_")
                && a.css.contains(r#"content:".x"; opacity:.1"#)
        );
        assert!(compile("b.module.css", ".x {composes: c}").is_none());
        assert!(compile("b.module.css", "@media screen {.x {color:red}}").is_none());
        Ok(())
    }
}
