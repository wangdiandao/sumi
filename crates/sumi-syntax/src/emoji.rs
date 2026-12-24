//! Emoji shortcode search (`docs/design/editing.md#autocomplete`).

/// An emoji found by [`search_emoji`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiMatch {
    /// Shortcode without colons.
    pub shortcode: &'static str,
    /// The glyph.
    pub glyph: &'static str,
    /// Unicode (CLDR) name.
    pub name: &'static str,
}

/// Finds emoji whose shortcodes or name words contain `query`
/// (case-insensitive), best matches first: shortcode prefix, word prefix,
/// then any position. An empty query lists all in Unicode order.
#[must_use]
pub fn search_emoji(query: &str, limit: usize) -> Vec<EmojiMatch> {
    let query = query.trim().to_lowercase().replace(' ', "_");
    let mut hits: Vec<(u8, usize, EmojiMatch)> = Vec::new();
    for e in emojis::iter() {
        let Some(best) = e
            .shortcodes()
            .filter_map(|s| rank(s, &query).map(|r| (r, s.len(), s)))
            .min()
            .or_else(|| {
                let name = e.name().to_lowercase().replace([' ', '-'], "_");
                let r = rank(&name, &query)?;
                e.shortcode().map(|s| (r + 1, s.len(), s))
            })
        else {
            continue;
        };
        let length = if query.is_empty() { 0 } else { best.1 };
        hits.push((
            best.0,
            length,
            EmojiMatch {
                shortcode: best.2,
                glyph: e.as_str(),
                name: e.name(),
            },
        ));
    }
    hits.sort_by_key(|(r, len, _)| (*r, *len));
    hits.into_iter().take(limit).map(|(_, _, m)| m).collect()
}

fn rank(text: &str, query: &str) -> Option<u8> {
    if text == query {
        Some(0)
    } else if text.starts_with(query) {
        Some(1)
    } else if text.split('_').any(|w| w.starts_with(query)) {
        Some(2)
    } else {
        text.contains(query).then_some(4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_shortcode_and_name() {
        let first = |q: &str| search_emoji(q, 5).first().map(|m| m.shortcode);
        assert_eq!(first("smile"), Some("smile"));
        assert_eq!(first("TADA"), Some("tada"));
        // "tada" is named "party popper".
        assert!(search_emoji("popper", 5).iter().any(|m| m.glyph == "🎉"));
        assert!(search_emoji("no_such_emoji", 5).is_empty());
        assert_eq!(search_emoji("", 7).len(), 7);
    }

    #[test]
    fn every_result_is_a_shortcode_the_parser_knows() {
        for m in search_emoji("", usize::MAX) {
            assert_eq!(
                emojis::get_by_shortcode(m.shortcode).map(emojis::Emoji::as_str),
                Some(m.glyph)
            );
        }
    }
}
