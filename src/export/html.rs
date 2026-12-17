//! Markdown as one self-contained HTML page. Nothing is fetched from the
//! network and no scripts can run.

use std::path::Path;

use base64::Engine;
use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};

/// The one theme so far. Others would be other stylesheets.
pub const GITHUB_LIGHT: &str = include_str!("../../assets/export/github-light.css");

/// A code block of at most this many lines is not split between pages.
const SHORT_BLOCK: usize = 20;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// An image file as a `data:` URL, so the page needs no access to the disk.
fn embedded(source: &str, folder: Option<&Path>) -> Option<String> {
    if source.contains("://") || source.starts_with("data:") {
        return None;
    }
    let path = Path::new(source);
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        folder?.join(path)
    };
    let kind = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "png",
        "jpg" | "jpeg" => "jpeg",
        "gif" => "gif",
        "webp" => "webp",
        "svg" => "svg+xml",
        _ => return None,
    };
    let bytes = std::fs::read(path).ok()?;
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:image/{kind};base64,{data}"))
}

/// Editors write `%20` for a space in a file name.
fn decoded(source: &str) -> String {
    source.replace("%20", " ")
}

/// `folder` is the document's, against which image paths are resolved.
pub fn page(markdown: &str, title: &str, folder: Option<&Path>, css: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;

    let mut events: Vec<Event> = Vec::new();
    let mut code: Option<String> = None;
    let mut front_matter = false;
    // WebKit cannot "keep with next", so a heading is wrapped together with
    // the block that follows it.
    let mut depth = 0usize;
    let mut keeping = false;
    for event in Parser::new_ext(markdown, options) {
        match &event {
            Event::Start(tag) => {
                if depth == 0 && !keeping && matches!(tag, Tag::Heading { .. }) {
                    events.push(Event::Html(CowStr::Borrowed("<div class=\"keep\">\n")));
                    keeping = true;
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
        let block_done = keeping
            && depth == 0
            && matches!(&event, Event::End(end) if !matches!(end, TagEnd::Heading(_)));
        match event {
            Event::Start(Tag::MetadataBlock(_)) => front_matter = true,
            Event::End(TagEnd::MetadataBlock(_)) => front_matter = false,
            _ if front_matter => {}
            Event::Start(Tag::CodeBlock(kind)) => {
                // Written out whole at its end, when its length is known.
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().map(escape),
                    CodeBlockKind::Indented => None,
                };
                code = Some(language.unwrap_or_default());
                events.push(Event::Html(CowStr::Borrowed("")));
            }
            Event::End(TagEnd::CodeBlock) => code = None,
            Event::Text(text) if code.is_some() => {
                let class = if text.lines().count() <= SHORT_BLOCK {
                    " class=\"short\""
                } else {
                    ""
                };
                let language = code.as_deref().unwrap_or_default();
                events.push(Event::Html(
                    format!(
                        "<pre{class}><code data-language=\"{language}\">{}</code></pre>\n",
                        escape(&text)
                    )
                    .into(),
                ));
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest_url = embedded(&decoded(&dest_url), folder).map_or(dest_url, Into::into);
                events.push(Event::Start(Tag::Image {
                    link_type,
                    dest_url,
                    title,
                    id,
                }));
            }
            Event::TaskListMarker(done) => {
                // Marks the item so that it loses its bullet.
                if let Some(at) = events
                    .iter()
                    .rposition(|e| matches!(e, Event::Start(Tag::Item)))
                {
                    events[at] = Event::Html(CowStr::Borrowed("<li class=\"task\">"));
                }
                let checked = if done { " checked" } else { "" };
                events.push(Event::Html(
                    format!("<input type=\"checkbox\" disabled{checked}> ").into(),
                ));
            }
            other => events.push(other),
        }
        if block_done {
            events.push(Event::Html(CowStr::Borrowed("</div>\n")));
            keeping = false;
        }
    }
    if keeping {
        events.push(Event::Html(CowStr::Borrowed("</div>\n")));
    }

    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, events.into_iter());
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         style-src 'unsafe-inline'; img-src data:\">\n\
         <title>{}</title>\n<style>\n{css}</style>\n</head>\n<body>\n{body}</body>\n</html>\n",
        escape(title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::file::tests::Dir;

    fn body(markdown: &str) -> String {
        let html = page(markdown, "t", None, "");
        let from = html.find("<body>\n").unwrap() + 7;
        html[from..html.find("</body>").unwrap()].to_owned()
    }

    #[test]
    fn renders_the_extensions() {
        let html = body(
            "| a |\n|---|\n| 1 |\n\n~~gone~~\n\n- [x] done\n- [ ] not\n\nx[^1]\n\n[^1]: note\n",
        );
        for part in [
            "<table>",
            "<del>gone</del>",
            "<li class=\"task\"><input type=\"checkbox\" disabled checked> done",
            "disabled> not",
            "footnote-definition",
        ] {
            assert!(html.contains(part), "{part} in {html}");
        }
    }

    #[test]
    fn code_is_escaped_and_short_blocks_are_kept_whole() {
        let html = body("```rust\nlet a = \"<b>\";\n```\n");
        assert!(html.contains("<pre class=\"short\"><code data-language=\"rust\">let a = &quot;&lt;b&gt;&quot;;\n</code></pre>"), "{html}");
        let long = format!("```\n{}```\n", "x\n".repeat(30));
        assert!(body(&long).contains("<pre><code"));
    }

    #[test]
    fn headings_stay_with_the_block_after_them() {
        let html = body("# a\n\n## b\n\n```\nc\n```\n\nd\n\n### e\n");
        assert_eq!(html.matches("<div class=\"keep\">").count(), 2);
        assert_eq!(html.matches("</div>").count(), 2);
        let first = &html[..html.find("</div>").unwrap()];
        assert!(
            first.contains("<h2>b</h2>") && first.contains("</pre>"),
            "{html}"
        );
        assert!(!first.contains("<p>d</p>"));
    }

    #[test]
    fn front_matter_is_left_out() {
        assert_eq!(body("---\ntitle: x\n---\n\nHello\n"), "<p>Hello</p>\n");
    }

    #[test]
    fn local_images_are_embedded_and_nothing_else() {
        let dir = Dir::new();
        dir.file("a b.png", "pixels");
        dir.file("secret.txt", "secret");
        let html = page(
            "![one](a%20b.png) ![two](secret.txt) ![three](https://example.com/x.png)",
            "t",
            Some(&dir.0),
            "",
        );
        assert!(html.contains("data:image/png;base64,cGl4ZWxz"));
        assert!(html.contains("src=\"secret.txt\""));
        assert!(html.contains("src=\"https://example.com/x.png\""));
        assert!(
            html.contains("img-src data:"),
            "which the policy then blocks"
        );
    }
}
