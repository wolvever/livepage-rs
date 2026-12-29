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
    let mut scope = Scope {
        suffix: format!("_{:x}", hasher.finish()),
        names: BTreeMap::new(),
        css: String::with_capacity(source.len()),
    };
    scope.rewrite(&mut parser, Context::Rules, 0)?;
    Some((scope.css, serde_json::to_string(&scope.names).ok()?))
}

struct Scope {
    suffix: String,
    names: BTreeMap<String, String>,
    css: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Context {
    Rules,
    Selectors,
}

impl Scope {
    fn rewrite(&mut self, parser: &mut Parser<'_, '_>, context: Context, depth: u8) -> Option<()> {
        if depth > 32 {
            return None;
        }
        let mut start = parser.position();
        let mut group = false;
        let mut pending = false;
        let mut colon = false;
        while let Ok(token) = parser.next_including_whitespace_and_comments() {
            let after_colon = std::mem::take(&mut colon);
            match token {
                Token::WhiteSpace(_) | Token::Comment(_) => continue,
                Token::AtKeyword(name)
                    if context == Context::Rules
                        && !pending
                        && matches!(&**name, "media" | "supports" | "container" | "layer") =>
                {
                    group = true;
                }
                Token::AtKeyword(_) | Token::Semicolon => return None,
                token if token.is_parse_error() => return None,
                Token::CurlyBracketBlock => {
                    if context != Context::Rules || !pending {
                        return None;
                    }
                    if group {
                        self.css.push_str(parser.slice_from(start));
                        self.nested(parser, Context::Rules, depth)?;
                        start = parser.position();
                    } else {
                        declarations(parser)?;
                    }
                    pending = false;
                    group = false;
                    continue;
                }
                // Keep conditions such as @supports selector(.name) intact.
                _ if group => {}
                Token::Comma if context == Context::Selectors => {
                    if !pending {
                        return None;
                    }
                    pending = false;
                    continue;
                }
                Token::Colon => colon = true,
                Token::Ident(name) if after_colon && *name == "global" => return None,
                Token::Function(name) if after_colon && *name == "global" => {
                    let prefix = parser.slice_from(start).strip_suffix(":global(")?;
                    self.css.push_str(prefix);
                    self.css.push_str(global_class(parser)?);
                    start = parser.position();
                }
                Token::Function(name)
                    if after_colon && matches!(&**name, "is" | "where" | "not" | "has") =>
                {
                    self.css.push_str(parser.slice_from(start));
                    self.nested(parser, Context::Selectors, depth)?;
                    start = parser.position();
                }
                Token::Function(_) | Token::ParenthesisBlock => return None,
                Token::Delim('.') => {
                    let Token::Ident(class) =
                        parser.next_including_whitespace_and_comments().ok()?
                    else {
                        return None;
                    };
                    self.names
                        .insert(class.to_string(), format!("{class}{}", self.suffix));
                    self.css.push_str(parser.slice_from(start));
                    self.css.push_str(&self.suffix);
                    start = parser.position();
                }
                _ => {}
            }
            pending = true;
        }
        if pending != (context == Context::Selectors) {
            return None;
        }
        self.css.push_str(parser.slice_from(start));
        Some(())
    }

    fn nested(&mut self, parser: &mut Parser<'_, '_>, context: Context, depth: u8) -> Option<()> {
        let end = parser
            .parse_nested_block(|body| {
                self.rewrite(body, context, depth + 1)
                    .ok_or_else(|| body.new_custom_error::<(), ()>(()))?;
                Ok(body.position())
            })
            .ok()?;
        // cssparser also accepts EOF as a block terminator.
        let closing = if context == Context::Rules { "}" } else { ")" };
        if parser.slice_from(end) != closing {
            return None;
        }
        self.css.push_str(closing);
        Some(())
    }
}

fn global_class<'i>(parser: &mut Parser<'i, '_>) -> Option<&'i str> {
    let (class, end) = parser
        .parse_nested_block(|body| {
            body.skip_whitespace();
            let start = body.position();
            body.expect_delim('.')?;
            if !matches!(
                body.next_including_whitespace_and_comments()?,
                Token::Ident(_)
            ) {
                return Err(body.new_custom_error::<(), ()>(()));
            }
            let class = body.slice_from(start);
            body.skip_whitespace();
            Ok((class, body.position()))
        })
        .ok()?;
    (parser.slice_from(end) == ")").then_some(class)
}

fn declarations(parser: &mut Parser<'_, '_>) -> Option<()> {
    let end = parser
        .parse_nested_block(|body| {
            while let Ok(t) = body.next_including_whitespace_and_comments() {
                if matches!(t, Token::CurlyBracketBlock | Token::AtKeyword(_))
                    || matches!(t, Token::Ident(k) if *k == "composes")
                    || t.is_parse_error()
                {
                    return Err(body.new_custom_error::<(), ()>(()));
                }
            }
            Ok(body.position())
        })
        .ok()?;
    (parser.slice_from(end) == "}").then_some(())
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
        Ok(())
    }

    #[test]
    fn scopes_nested_groups_and_selector_lists() -> anyhow::Result<()> {
        let source = r#"@media (min-width: 1px) { @supports (display: grid) { :global(.dark) :is(.title,.subtitle) { color: rgb(12, 34, 56); } } }"#;
        let (css, names) =
            scoped_classes("a.module.css", source).ok_or_else(|| anyhow::anyhow!("CSS"))?;
        let names: BTreeMap<String, String> = serde_json::from_str(&names)?;
        assert_eq!(names.len(), 2);
        assert_eq!(
            css,
            source
                .replace(":global(.dark)", ".dark")
                .replace(".title", &format!(".{}", names["title"]))
                .replace(".subtitle", &format!(".{}", names["subtitle"]))
        );
        Ok(())
    }

    #[test]
    fn preserves_conditions_attributes_and_declarations() -> anyhow::Result<()> {
        let source = r#"@layer base{@container card (width > 1px){@supports selector(.a){.b:has(:where(.c):not([data-x=".d"])){content:".e"}}}}"#;
        let (css, names) =
            scoped_classes("a.module.css", source).ok_or_else(|| anyhow::anyhow!("CSS"))?;
        let names: BTreeMap<String, String> = serde_json::from_str(&names)?;
        assert_eq!(names.len(), 2);
        assert_eq!(
            css,
            source
                .replace(".b", &format!(".{}", names["b"]))
                .replace(".c", &format!(".{}", names["c"]))
        );
        Ok(())
    }

    #[test]
    fn unsupported_or_incomplete_rules_fall_back() {
        for source in [
            "@keyframes move {from{opacity:0}}",
            "@media screen {.x {composes: y}}",
            "@media screen {.x {color:red}",
            ".x{.nested{color:red}}",
            ":global .x{}",
            ":global(.a,.b) .x{}",
            ":is(.a,:unknown(.b)){}",
            ":is(){}",
            ":where(.x,){}",
            ":not(,.x){}",
            ".x:where(.x",
        ] {
            assert!(scoped_classes("a.module.css", source).is_none(), "{source}");
        }
    }
}
