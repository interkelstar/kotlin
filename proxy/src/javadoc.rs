//! Render raw javadoc in hovers as markdown.
//!
//! For Java symbols kotlin-lsp does not render documentation at all: the hover
//! contains the *source text* of the doc comment — `/** … */`, leading asterisks,
//! `<p>`, `{@code}`, `{@link}` and all — wrapped in a ````java fence, so clients
//! display it as an unformatted code block. Kotlin symbols get real markdown, which
//! is why KDoc looks fine and javadoc doesn't. This module detects such fences and
//! replaces them with a markdown rendering of the comment.

/// Replace every ````java fence whose body is a bare `/** … */` comment with
/// markdown. Fences holding actual code (signatures) are left untouched.
pub fn render_javadoc_fences(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<Vec<&str>> = None;

    for line in text.split('\n') {
        let trimmed = line.trim();
        match &mut fence {
            None if trimmed == "````java" || trimmed == "```java" => fence = Some(Vec::new()),
            None => out.push(line.to_string()),
            Some(body) => {
                if trimmed == "````" || trimmed == "```" {
                    let taken = fence.take().unwrap();
                    match doc_comment_body(&taken) {
                        Some(doc) => out.push(javadoc_to_markdown(&doc)),
                        None => {
                            // Not a doc comment: put the fence back verbatim.
                            out.push("````java".to_string());
                            out.extend(taken.iter().map(|l| l.to_string()));
                            out.push("````".to_string());
                        }
                    }
                } else {
                    body.push(line);
                }
            }
        }
    }
    if let Some(body) = fence {
        // Unterminated fence: restore as-is.
        out.push("````java".to_string());
        out.extend(body.iter().map(|l| l.to_string()));
    }
    out.join("\n")
}

/// If the fence body is exactly one `/** … */` comment, return its text with the
/// comment markers and leading asterisks stripped.
fn doc_comment_body(lines: &[&str]) -> Option<String> {
    let joined = lines.join("\n");
    let trimmed = joined.trim();
    if !trimmed.starts_with("/**") || !trimmed.ends_with("*/") {
        return None;
    }
    let inner = &trimmed[3..trimmed.len() - 2];
    let stripped: Vec<String> = inner
        .split('\n')
        .map(|l| {
            let l = l.trim_start();
            l.strip_prefix("* ")
                .or_else(|| l.strip_prefix('*'))
                .unwrap_or(l)
                .to_string()
        })
        .collect();
    Some(stripped.join("\n"))
}

/// Best-effort javadoc → markdown: inline tags, common HTML, block tags. The goal
/// is a readable tooltip, not a spec-complete converter.
fn javadoc_to_markdown(doc: &str) -> String {
    let mut text = replace_inline_tags(doc);

    // HTML that maps 1:1 onto markdown.
    for (from, to) in [
        ("<p>", "\n\n"),
        ("</p>", ""),
        ("<br>", "\n"),
        ("<br/>", "\n"),
        ("<b>", "**"),
        ("</b>", "**"),
        ("<strong>", "**"),
        ("</strong>", "**"),
        ("<i>", "*"),
        ("</i>", "*"),
        ("<em>", "*"),
        ("</em>", "*"),
        ("<code>", "`"),
        ("</code>", "`"),
        ("<ul>", "\n"),
        ("</ul>", "\n"),
        ("<ol>", "\n"),
        ("</ol>", "\n"),
        ("<li>", "\n- "),
        ("</li>", ""),
        ("<pre>", "\n```\n"),
        ("</pre>", "\n```\n"),
    ] {
        text = text.replace(from, to);
    }
    for h in ["h1", "h2", "h3", "h4"] {
        text = text.replace(&format!("<{h}>"), "\n\n**");
        text = text.replace(&format!("</{h}>"), "**\n\n");
    }
    for (from, to) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ] {
        text = text.replace(from, to);
    }

    // Block tags (@param, @return, …) start their own lines; bold the tag.
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix('@') {
            let (tag, arg) = rest.split_once(' ').unwrap_or((rest, ""));
            if !tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphabetic()) {
                lines.push(format!("- **@{tag}** {arg}"));
                continue;
            }
        }
        lines.push(line.to_string());
    }
    let text = lines.join("\n");

    // Collapse the blank-line runs the replacements above tend to produce.
    let mut compact = String::with_capacity(text.len());
    let mut blank_run = 0;
    for line in text.split('\n') {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run > 1 {
                continue;
            }
            compact.push('\n');
        } else {
            blank_run = 0;
            compact.push_str(line.trim_end());
            compact.push('\n');
        }
    }
    compact.trim().to_string()
}

/// `{@code x}` → `` `x` ``, `{@link a.b.C label}` → `` `label` `` (or the last
/// path segment when there is no label), `{@literal x}` → `x`. Handles nested
/// braces inside the tag body.
fn replace_inline_tags(doc: &str) -> String {
    let mut out = String::with_capacity(doc.len());
    let mut rest = doc;
    while let Some(start) = rest.find("{@") {
        out.push_str(&rest[..start]);
        let tag_body = &rest[start + 2..];
        let Some((tag, after_tag)) = tag_body.split_once([' ', '\n']).or({
            // `{@inheritDoc}` — tag with no argument.
            tag_body.split_once('}').map(|(t, r)| (t, r))
        }) else {
            out.push_str(&rest[start..]);
            return out;
        };
        // Find the matching closing brace, tolerating nested `{}` in the body.
        let mut depth = 1usize;
        let mut end = None;
        for (i, c) in after_tag.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            out.push_str(&rest[start..]);
            return out;
        };
        let body = after_tag[..end].trim().replace('\n', " ");
        match tag {
            "code" => {
                out.push('`');
                out.push_str(&body);
                out.push('`');
            }
            "link" | "linkplain" => {
                // "a.b.C#m label" → label; "a.b.C#m" → C#m's display part.
                let display = match body.split_once(' ') {
                    Some((_, label)) => label.to_string(),
                    None => body.rsplit('.').next().unwrap_or(&body).to_string(),
                };
                out.push('`');
                out.push_str(display.trim_start_matches('#'));
                out.push('`');
            }
            "literal" | "value" | "inheritDoc" => out.push_str(&body),
            _ => {
                out.push_str(&body);
            }
        }
        rest = &after_tag[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_instant_style_javadoc() {
        let hover = "````java\n/**\n * An instantaneous point on the time-line.\n * <p>\n * The range requires a number larger than a {@code long}.\n *\n * <h2>Time-scale</h2>\n * <p>\n * The length of the solar day.\n */\n````\n";
        let md = render_javadoc_fences(hover);
        assert!(md.contains("An instantaneous point on the time-line."));
        assert!(md.contains("`long`"));
        assert!(md.contains("**Time-scale**"));
        assert!(!md.contains("````java"));
        assert!(!md.contains("<p>"));
        assert!(!md.contains("* "));
    }

    #[test]
    fn links_and_tags() {
        let doc = "See {@link Controller @Controller} and {@link RequestMapping}.\n@author Rossen Stoyanchev\n@since 4.0";
        let md = javadoc_to_markdown(doc);
        assert!(md.contains("`@Controller`"));
        assert!(md.contains("`RequestMapping`"));
        assert!(md.contains("- **@author** Rossen Stoyanchev"));
        assert!(md.contains("- **@since** 4.0"));
    }

    #[test]
    fn signature_fences_survive() {
        let hover = "````kotlin\nannotation class RestController(value: String)\n````\n";
        assert_eq!(
            render_javadoc_fences(hover),
            hover.trim_end_matches('\n').to_string() + "\n"
        );
    }

    #[test]
    fn java_fence_with_code_survives() {
        let hover = "````java\nint x = 1;\n````";
        assert_eq!(render_javadoc_fences(hover), hover);
    }
}
