//! Display modes of the editing surface (`docs/design/interface.md#display-modes-zoom-preview`):
//! Focus Mode dimming and the Typewriter Mode scroll rule. Pure logic, so
//! it is tested without a window.

use gpui_kit::{HighlightStyle, Hsla};
use std::ops::Range;

/// Typewriter Mode state (`docs/design/interface.md#typewriter-mode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Typewriter {
    /// Typewriter Mode is on.
    pub enabled: bool,
    /// "Always keep the insertion point in the middle".
    pub keep_center: bool,
    /// The user scrolled: centering waits for the next content input.
    paused: bool,
}

impl Typewriter {
    /// Turns the mode on or off; turning it on clears a pause.
    pub fn set_enabled(&mut self, on: bool, keep_center: bool) {
        self.enabled = on;
        self.keep_center = keep_center;
        self.paused = false;
    }

    /// The user scrolled the viewport (wheel, scrollbar).
    pub fn user_scrolled(&mut self) {
        if self.enabled {
            self.paused = true;
        }
    }

    /// Content input happened: centering resumes.
    pub fn content_input(&mut self) {
        self.paused = false;
    }

    /// Whether centering is paused by a user scroll.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The vertical scroll offset that keeps the caret line visible, or
    /// `None` when the view stays. Offsets follow GPUI (≤ 0, content moves
    /// up as the offset decreases). `caret` and `view` are `(top, bottom)` in
    /// window coordinates at the current `offset`.
    ///
    /// Ordinary typing keeps the caret `margin` from the edges
    /// (`docs/design/editing.md#scroll-guarantees`); Typewriter Mode centers
    /// the caret line, always with "keep in the middle", otherwise whenever
    /// the ordinary rule would scroll. A paused Typewriter Mode follows the
    /// ordinary rule.
    #[must_use]
    pub fn scroll_target(
        &self,
        caret: (f32, f32),
        view: (f32, f32),
        margin: f32,
        offset: f32,
    ) -> Option<f32> {
        let (top, bottom) = caret;
        let (view_top, view_bottom) = view;
        let ordinary = if bottom > view_bottom - margin {
            Some(offset - (bottom - (view_bottom - margin)))
        } else if top < view_top + margin {
            Some(offset + (view_top + margin - top))
        } else {
            None
        };
        let center = self.enabled && !self.paused && (self.keep_center || ordinary.is_some());
        let target = if center {
            let mid = f32::midpoint(view_top, view_bottom);
            Some(offset + (mid - f32::midpoint(top, bottom)))
        } else {
            ordinary
        }?
        .min(0.0);
        ((target - offset).abs() >= 0.5).then_some(target)
    }
}

/// Byte range of the line of `text` containing byte `at`, without its `\n`.
#[must_use]
pub fn line_range(text: &str, at: usize) -> Range<usize> {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    start..end
}

/// Focus Mode in a code block: syntax styles survive only inside `keep`
/// (the caret line of the focused block); everything else takes the dimmed
/// color. `keep = None` dims the whole block. The result does not overlap.
#[must_use]
pub fn dim_code(
    styles: Vec<(Range<usize>, HighlightStyle)>,
    len: usize,
    keep: Option<Range<usize>>,
    blur: Hsla,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let dim = HighlightStyle {
        color: Some(blur),
        ..HighlightStyle::default()
    };
    let Some(keep) = keep.filter(|k| k.start <= k.end && k.end <= len) else {
        return if len == 0 {
            Vec::new()
        } else {
            vec![(0..len, dim)]
        };
    };
    let mut out = Vec::new();
    if keep.start > 0 {
        out.push((0..keep.start, dim));
    }
    for (range, style) in styles {
        let start = range.start.max(keep.start);
        let end = range.end.min(keep.end);
        if start < end {
            out.push((start..end, style));
        }
    }
    if keep.end < len {
        out.push((keep.end..len, dim));
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

#[cfg(test)]
mod tests {
    use super::{Typewriter, dim_code, line_range};
    use gpui_kit::{HighlightStyle, hsla};

    fn on(keep_center: bool) -> Typewriter {
        let mut t = Typewriter::default();
        t.set_enabled(true, keep_center);
        t
    }

    #[test]
    fn typewriter_centers_the_caret_line() {
        let t = on(true);
        // View 0..400, caret line 300..320 → its middle (310) moves to 200.
        assert_eq!(
            t.scroll_target((300., 320.), (0., 400.), 24., 0.),
            Some(-110.)
        );
        assert_eq!(
            t.scroll_target((300., 320.), (0., 400.), 24., -50.),
            Some(-160.)
        );
        // Already centered: nothing to do.
        assert_eq!(t.scroll_target((190., 210.), (0., 400.), 24., -10.), None);
    }

    #[test]
    fn user_scroll_pauses_until_content_input() {
        let mut t = on(true);
        t.user_scrolled();
        assert!(t.paused());
        // Paused: the ordinary margin rule applies (caret inside the view stays).
        assert_eq!(t.scroll_target((300., 320.), (0., 400.), 24., -50.), None);
        t.content_input();
        assert!(!t.paused());
        assert!(
            t.scroll_target((300., 320.), (0., 400.), 24., -50.)
                .is_some()
        );
    }

    #[test]
    fn ordinary_rule_and_keep_center_off() {
        let off = Typewriter::default();
        // Caret below the bottom margin scrolls just enough.
        assert_eq!(
            off.scroll_target((390., 410.), (0., 400.), 24., 0.),
            Some(-34.)
        );
        // Never scrolls above the start.
        assert_eq!(off.scroll_target((10., 30.), (0., 400.), 24., 0.), None);
        let t = on(false);
        // Inside the band: stays; leaving it: centers.
        assert_eq!(t.scroll_target((300., 320.), (0., 400.), 24., -50.), None);
        assert_eq!(
            t.scroll_target((390., 410.), (0., 400.), 24., 0.),
            Some(-200.)
        );
        let mut idle = Typewriter::default();
        idle.user_scrolled();
        assert!(!idle.paused(), "a disabled mode never pauses");
    }

    #[test]
    fn code_dimming_keeps_only_the_caret_line() {
        let text = "let a = 1;\nlet b = 2;\nlet c = 3;";
        assert_eq!(line_range(text, 13), 11..21);
        assert_eq!(line_range(text, 0), 0..10);
        assert_eq!(line_range(text, text.len()), 22..32);
        let blur = hsla(0., 0., 0.8, 1.);
        let kw = HighlightStyle {
            color: Some(hsla(0.6, 1., 0.5, 1.)),
            ..HighlightStyle::default()
        };
        let styles = vec![(0..3, kw), (11..14, kw), (22..25, kw)];
        let out = dim_code(styles.clone(), text.len(), Some(11..21), blur);
        let ranges: Vec<_> = out.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(ranges, [0..11, 11..14, 21..32]);
        assert_eq!(out[1].1, kw);
        assert_eq!(out[0].1.color, Some(blur));
        let all = dim_code(styles, text.len(), None, blur);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0, 0..text.len());
    }
}
