//! HTML block start/end conditions (CommonMark §4.6).

/// End condition of an open HTML block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HtmlEnd {
    /// Types 1–5: the block ends at the line containing the terminator.
    Contains(&'static str),
    /// `</script>`, `</pre>`, `</style>` or `</textarea>` (type 1, case-insensitive).
    RawTag,
    /// Types 6–7: the block ends before a blank line.
    BlankLine,
}

const RAW_TAGS: [&str; 4] = ["script", "pre", "style", "textarea"];

const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

fn tag_name(s: &str) -> &str {
    let end = s
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(s.len());
    &s[..end]
}

/// Returns the end condition if `rest` (the line from the first non-space char)
/// starts an HTML block. `in_paragraph` disables type 7.
pub(crate) fn html_block_start(rest: &str, in_paragraph: bool) -> Option<HtmlEnd> {
    let bytes = rest.as_bytes();
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let after = &rest[1..];
    // Type 1
    let name = tag_name(after);
    if RAW_TAGS.iter().any(|t| t.eq_ignore_ascii_case(name)) {
        let next = after[name.len()..].chars().next();
        if matches!(next, None | Some(' ' | '\t' | '>')) {
            return Some(HtmlEnd::RawTag);
        }
    }
    if after.starts_with("!--") {
        return Some(HtmlEnd::Contains("-->"));
    }
    if after.starts_with('?') {
        return Some(HtmlEnd::Contains("?>"));
    }
    if after.starts_with("![CDATA[") {
        return Some(HtmlEnd::Contains("]]>"));
    }
    if after.starts_with('!') && after[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Some(HtmlEnd::Contains(">"));
    }
    // Type 6
    let closing = after.starts_with('/');
    let tag_part = if closing { &after[1..] } else { after };
    let name = tag_name(tag_part);
    if !name.is_empty() && BLOCK_TAGS.iter().any(|t| t.eq_ignore_ascii_case(name)) {
        let tail = &tag_part[name.len()..];
        if tail.is_empty() || tail.starts_with([' ', '\t', '>']) || tail.starts_with("/>") {
            return Some(HtmlEnd::BlankLine);
        }
    }
    // Type 7
    if !in_paragraph && is_complete_tag_line(after) {
        return Some(HtmlEnd::BlankLine);
    }
    None
}

/// Whether `s` (after `<`) is a complete open or closing tag followed only by whitespace.
fn is_complete_tag_line(s: &str) -> bool {
    let (closing, body) = match s.strip_prefix('/') {
        Some(b) => (true, b),
        None => (false, s),
    };
    if !body.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return false;
    }
    let name = tag_name(body);
    let mut rest = &body[name.len()..];
    if closing {
        rest = rest.trim_start_matches([' ', '\t']);
        return rest.strip_prefix('>').is_some_and(|t| t.trim().is_empty());
    }
    loop {
        let trimmed = rest.trim_start_matches([' ', '\t']);
        if let Some(t) = trimmed
            .strip_prefix("/>")
            .or_else(|| trimmed.strip_prefix('>'))
        {
            return t.trim().is_empty();
        }
        if trimmed.len() == rest.len() {
            return false; // attributes need leading whitespace
        }
        rest = trimmed;
        // attribute name
        let name_len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '-')))
            .unwrap_or(rest.len());
        if name_len == 0
            || !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == ':')
        {
            return false;
        }
        rest = &rest[name_len..];
        let spaced = rest.trim_start_matches([' ', '\t']);
        if let Some(value) = spaced.strip_prefix('=') {
            let value = value.trim_start_matches([' ', '\t']);
            if let Some(v) = value.strip_prefix('"') {
                let Some(end) = v.find('"') else { return false };
                rest = &v[end + 1..];
            } else if let Some(v) = value.strip_prefix('\'') {
                let Some(end) = v.find('\'') else {
                    return false;
                };
                rest = &v[end + 1..];
            } else {
                let end = value
                    .find(|c: char| c.is_whitespace() || "\"'=<>`".contains(c))
                    .unwrap_or(value.len());
                if end == 0 {
                    return false;
                }
                rest = &value[end..];
            }
        }
    }
}

/// Whether `line` satisfies `end` (types 1–5 only).
pub(crate) fn html_block_ends(line: &str, end: HtmlEnd) -> bool {
    match end {
        HtmlEnd::Contains(needle) => line.contains(needle),
        HtmlEnd::RawTag => {
            let lower = line.to_ascii_lowercase();
            RAW_TAGS.iter().any(|t| lower.contains(&format!("</{t}>")))
        }
        HtmlEnd::BlankLine => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_conditions() {
        assert_eq!(html_block_start("<div>", false), Some(HtmlEnd::BlankLine));
        assert_eq!(
            html_block_start("<DIV class=\"x\">", true),
            Some(HtmlEnd::BlankLine)
        );
        assert_eq!(html_block_start("<script>", true), Some(HtmlEnd::RawTag));
        assert_eq!(
            html_block_start("<!-- c", true),
            Some(HtmlEnd::Contains("-->"))
        );
        assert_eq!(
            html_block_start("<span a=\"1\">", false),
            Some(HtmlEnd::BlankLine)
        );
        assert_eq!(html_block_start("<span a=\"1\">", true), None);
        assert_eq!(html_block_start("<span>text", false), None);
        assert_eq!(html_block_start("</span>", false), Some(HtmlEnd::BlankLine));
        assert_eq!(html_block_start("<3", false), None);
    }
}
