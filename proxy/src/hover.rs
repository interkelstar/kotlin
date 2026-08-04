//! Strip dead links from hover markdown.
//!
//! kotlin-lsp renders KDoc references (`[Foo]`, `[Foo.bar]`) as markdown links whose
//! targets are absolute `file://` paths on the *server* machine, with a nonstandard
//! `#line,col` fragment. Zed hands hover-link clicks to the client OS, so with a
//! Windows client talking to a WSL server the path is meaningless — Windows answers
//! with the "look for an app in the Store" dialog. Web links stay clickable; anything
//! else keeps its text (as inline code, the way IntelliJ renders references) and loses
//! the target.

use serde_json::Value;

/// Rewrite link targets in a `textDocument/hover` response. Returns `true` if the
/// contents changed. Handles the `contents` shapes the spec allows: `MarkupContent`,
/// a bare string, a `MarkedString` object, or an array of the latter two.
pub fn rewrite_hover_links(msg: &mut Value) -> bool {
    let Some(contents) = msg.pointer_mut("/result/contents") else {
        return false;
    };

    let mut changed = false;
    let mut visit = |value: &mut Value| {
        if let Some(text) = value.as_str() {
            let rewritten = crate::javadoc::render_javadoc_fences(&strip_dead_links(text));
            if rewritten != text {
                *value = Value::String(rewritten);
                changed = true;
            }
        }
    };

    match contents {
        Value::String(_) => visit(contents),
        Value::Object(_) => {
            if let Some(v) = contents.get_mut("value") {
                visit(v);
            }
        }
        Value::Array(items) => {
            for item in items {
                match item {
                    Value::String(_) => visit(item),
                    Value::Object(_) => {
                        if let Some(v) = item.get_mut("value") {
                            visit(v);
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    changed
}

/// Replace `[text](target)` with `` `text` `` for every non-web target, leaving
/// fenced code blocks and inline code spans untouched (Kotlin code can legitimately
/// contain `a[0](b)`).
fn strip_dead_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_fence = false;
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }
        // Split on backticks; even segments are prose, odd ones are inline code.
        for (j, segment) in line.split('`').enumerate() {
            if j > 0 {
                out.push('`');
            }
            if j % 2 == 0 {
                out.push_str(&strip_links_in_prose(segment));
            } else {
                out.push_str(segment);
            }
        }
    }
    out
}

fn strip_links_in_prose(prose: &str) -> String {
    let mut out = String::with_capacity(prose.len());
    let mut rest = prose;
    while let Some(open) = rest.find('[') {
        let Some(close_rel) = rest[open..].find(']') else {
            break;
        };
        let close = open + close_rel;
        let after = &rest[close + 1..];
        if !after.starts_with('(') {
            out.push_str(&rest[..close + 1]);
            rest = after;
            continue;
        }
        let Some(paren_rel) = after.find(')') else {
            break;
        };
        let text = &rest[open + 1..close];
        let target = &after[1..paren_rel];
        out.push_str(&rest[..open]);
        if target.starts_with("http://") || target.starts_with("https://") {
            out.push_str(&rest[open..close + 2 + paren_rel]);
        } else {
            out.push('`');
            out.push_str(text);
            out.push('`');
        }
        rest = &after[paren_rel + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_file_links_keeps_web_links() {
        let s = strip_dead_links(
            "See [generate](file:///home/u/G.kt#116,9) and [docs](https://kotl.in/x).",
        );
        assert_eq!(s, "See `generate` and [docs](https://kotl.in/x).");
    }

    #[test]
    fn leaves_code_fences_and_inline_code_alone() {
        let s = "prose [a](file:///x)\n````kotlin\nval y = a[0](b)\n````\n`a[1](c)` done";
        let out = strip_dead_links(s);
        assert_eq!(
            out,
            "prose `a`\n````kotlin\nval y = a[0](b)\n````\n`a[1](c)` done"
        );
    }

    #[test]
    fn plain_brackets_survive() {
        assert_eq!(
            strip_dead_links("a [ref] with [no](x) target"),
            "a [ref] with `no` target"
        );
    }

    #[test]
    fn rewrites_markup_content() {
        let mut msg = json!({"result": {"contents": {"kind": "markdown",
            "value": "[f](file:///a.kt#1,1)"}}});
        assert!(rewrite_hover_links(&mut msg));
        assert_eq!(
            msg.pointer("/result/contents/value")
                .unwrap()
                .as_str()
                .unwrap(),
            "`f`"
        );
    }

    #[test]
    fn untouched_returns_false() {
        let mut msg = json!({"result": {"contents": {"kind": "markdown", "value": "plain"}}});
        assert!(!rewrite_hover_links(&mut msg));
    }
}
