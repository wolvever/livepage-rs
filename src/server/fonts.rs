// Only the first compiled preview may use fallback text while swap fonts load.
// Keep the source, release, CSS URLs and the order of the cascade intact.
use crate::project::Site;
use std::sync::Arc;

const CATALOG: &str = r#"<link rel="stylesheet" id="fonts-code" crossorigin="anonymous" href="https://miaoda-font.cdn.bcebos.com/static/font_v1/fonts-code.css">"#;
const STYLE: &str = r#"<link rel="stylesheet" crossorigin href="/site/"#;
const SWAP: &str = r#"<link data-lp-font media="print" onload="this.onload=null;this.media='all'" onerror="this.onerror=null;this.media='all'" "#;

fn google(url: &str) -> bool {
    url.starts_with("https://fonts.googleapis.com/css2?family=")
        && url.ends_with("&display=swap")
        && url
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/:?=+@,;&%_-.".contains(&c))
}

fn font_link(tag: &str) -> bool {
    if tag == CATALOG {
        return true;
    }
    let mut parts = tag.split_ascii_whitespace();
    parts.next() == Some("<link")
        && parts
            .next()
            .and_then(|s| s.strip_prefix("href=\"")?.strip_suffix('"'))
            .is_some_and(google)
        && parts.next() == Some("rel=\"stylesheet\"")
        && parts.next() == Some("/>")
        && parts.next().is_none()
}

pub(super) fn preview(site: &Site) -> Site {
    let mut changed = Site::new();
    let Some(html) = site.get("index.html").filter(|h| h.len() <= 65536) else {
        return changed;
    };
    let Some((head, _)) = html.split_once("</head>") else {
        return changed;
    };
    let lower = head.to_ascii_lowercase();
    if [
        "content-security-policy",
        "integrity=",
        "<base",
        "<noscript",
        "<template",
    ]
    .iter()
    .any(|tag| lower.contains(tag))
    {
        return changed;
    }
    let mut rest = head;
    let mut output = String::new();
    let mut start = 0;
    while let Some((_, next)) = rest.split_once('<') {
        // Skip raw text, including examples inside scripts and comments.
        let name = &lower[head.len() - next.len()..];
        let end = if name.starts_with("!--") {
            "-->"
        } else if name.starts_with("script") {
            "</script>"
        } else if name.starts_with("style") {
            "</style>"
        } else if name.starts_with("title") {
            "</title>"
        } else {
            ">"
        };
        let Some((_, after)) = next.split_once(end) else {
            return Site::new();
        };
        let pos = head.len() - next.len() - 1;
        rest = after;
        let tag = &head[pos..head.len() - rest.len()];
        if font_link(tag) {
            output.push_str(&head[start..pos]);
            output.push_str(SWAP);
            start = pos + "<link ".len();
        } else if let Some(name) = tag.strip_prefix(STYLE).and_then(|s| s.strip_suffix("\">"))
            && name.starts_with("assets/")
            && name.ends_with(".css")
            && let Some(css) = site.get(name)
            && let Some((url, rules)) = css
                .strip_prefix("@import url('")
                .and_then(|s| s.split_once("');"))
            && google(url)
            && !rules.split('@').skip(1).any(|s| {
                s.get(..6)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("import"))
            })
        {
            // A sole leading import has the same priority as a preceding link.
            output.push_str(&head[start..pos]);
            output.push_str(SWAP);
            output.push_str("rel=\"stylesheet\" href=\"");
            output.push_str(&url.replace('&', "&amp;"));
            output.push_str("\">");
            start = pos;
            changed.insert(name.to_owned(), Arc::new(rules.to_owned()));
        }
    }
    if !output.is_empty() {
        output.push_str(&html[start..]);
        changed.insert("index.html".into(), Arc::new(output));
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = r#"<link rel="stylesheet" crossorigin href="/site/assets/main.css">"#;
    const GOOGLE: &str =
        "https://fonts.googleapis.com/css2?family=Noto+Serif:wght@500;700&display=swap";

    fn page(head: &str, css: &str) -> Site {
        Site::from([
            (
                "index.html".into(),
                Arc::new(format!("<head>{head}</head><body></body>")),
            ),
            ("assets/main.css".into(), Arc::new(css.into())),
        ])
    }

    #[test]
    fn deferred_styles_leave_original_assets_and_cascade_intact() {
        let css = format!("@import url('{GOOGLE}');a{{background:url(./icon.svg)}}");
        let site = page(&format!("{CATALOG}{SHEET}"), &css);
        let preview = preview(&site);
        let html = &preview["index.html"];
        assert_eq!(html.matches("data-lp-font").count(), 2);
        assert!(html.contains(&format!("&amp;display=swap\">{SHEET}")));
        assert_eq!(
            &**preview["assets/main.css"],
            "a{background:url(./icon.svg)}"
        );
        assert_eq!(&**site["assets/main.css"], &css);
        assert!(!site["index.html"].contains("data-lp-font"));
    }

    #[test]
    fn only_exact_font_styles_in_the_head_are_eligible() {
        let google = format!("<link\n href=\"{GOOGLE}\"\n rel=\"stylesheet\"\n />");
        assert!(preview(&page(&google, ""))["index.html"].contains("data-lp-font"));
        for head in [
            format!("<!-- {CATALOG} -->"),
            format!("<script>let sample='{CATALOG}'</script>"),
            format!("<title>{CATALOG}</title>"),
            format!("<meta http-equiv=\"Content-Security-Policy\">{CATALOG}"),
            google.replace("swap", "block"),
            google.replace("/>", "media=\"screen\" />"),
            google.replace("googleapis.com", "googleapis.com.example.org"),
        ] {
            assert!(preview(&page(&head, "")).is_empty());
        }
        for rules in [
            format!("@import url('{GOOGLE}') screen;"),
            format!("@import url('{GOOGLE}');@IMPORT url('other.css');"),
            format!("@import url('{GOOGLE}') layer(foo);"),
            "@import url('local.css');".to_string(),
        ] {
            assert!(preview(&page(SHEET, &rules)).is_empty());
        }
    }
}
