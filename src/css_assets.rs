// Resolve assets before concatenating stylesheets. Keep comments, strings,
// data URLs, external URLs and references to the document unchanged.
use anyhow::{Result, anyhow, ensure};
use cssparser::{ParseError, Parser, ParserInput, Token};
use std::ops::Range;

fn urls<'i>(
    parser: &mut Parser<'i, '_>,
    refs: &mut Vec<(Range<usize>, String)>,
    depth: usize,
) -> Result<(), ParseError<'i, ()>> {
    if depth > 64 {
        return Err(parser.new_custom_error(()));
    }
    loop {
        let start = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments() else {
            break;
        };
        let spec = match token {
            Token::UnquotedUrl(s) => s.to_string(),
            Token::Function(f) if f.eq_ignore_ascii_case("url") => {
                parser.parse_nested_block(|p| Ok(p.expect_string_cloned()?.to_string()))?
            }
            Token::Function(_)
            | Token::CurlyBracketBlock
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock => {
                parser.parse_nested_block(|p| urls(p, refs, depth + 1))?;
                continue;
            }
            _ => continue,
        };
        if !spec.is_empty()
            && !spec.starts_with('#')
            && (!spec.starts_with('/') || spec.starts_with("/src/"))
            && !spec.contains(':')
        {
            refs.push((start..parser.position().byte_index(), spec));
        }
    }
    Ok(())
}

pub(crate) fn append(
    out: &mut String,
    css: &str,
    mut asset: impl FnMut(&str) -> Result<String>,
) -> Result<()> {
    if !css.contains('(') {
        out.push_str(css);
        return Ok(());
    }
    let mut input = ParserInput::new(css);
    let mut refs = Vec::new();
    urls(&mut Parser::new(&mut input), &mut refs, 0)
        .map_err(|_| anyhow!("cannot resolve CSS URLs"))?;
    let mut last = 0;
    for (range, spec) in refs {
        out.push_str(&css[last..range.start]);
        let (path, fragment) = spec.split_at(spec.find('#').unwrap_or(spec.len()));
        let path = if let Some((file, query)) = path.split_once('?') {
            ensure!(
                query.split('&').all(|part| part == "inline"
                    || part.starts_with("v=")
                    || part.starts_with("t=")),
                "cannot resolve CSS asset query {query}"
            );
            file
        } else {
            path
        };
        let mut uri = asset(path)?;
        uri.push_str(fragment);
        // Repeated references to a large image must not expand without bound.
        ensure!(
            out.len() + uri.len() <= 4 * crate::MAX_BYTES,
            "cannot resolve oversized inline CSS assets"
        );
        out.push_str("url(");
        cssparser::serialize_string(&uri, out)?;
        out.push(')');
        last = range.end;
    }
    out.push_str(&css[last..]);
    Ok(())
}
