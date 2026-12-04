//! Line-ending detection, LF normalization and round-trip bookkeeping.
//!
//! The document text is always LF-normalized. [`LineEndingMap`] records the
//! dominant style of the file plus the positions of every line break whose
//! original style differs, so that unedited regions of a mixed-ending file are
//! written back byte-for-byte (`docs/design/document.md#save-rules`).

/// A line terminator style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineEnding {
    /// `\n`
    #[default]
    Lf,
    /// `\r\n`
    Crlf,
    /// A lone `\r` (classic Mac); only preserved, never offered for new files.
    Cr,
}

impl LineEnding {
    /// The terminator text.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
            Self::Cr => "\r",
        }
    }

    /// Stable identifier used in settings and front matter.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Lf => "lf",
            Self::Crlf => "crlf",
            Self::Cr => "cr",
        }
    }

    /// Parses [`Self::id`] (case-insensitive).
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id.to_ascii_lowercase().as_str() {
            "lf" => Some(Self::Lf),
            "crlf" => Some(Self::Crlf),
            "cr" => Some(Self::Cr),
            _ => None,
        }
    }

    /// Platform default for new files: CRLF on Windows, LF elsewhere.
    #[must_use]
    pub fn platform_default() -> Self {
        if cfg!(windows) { Self::Crlf } else { Self::Lf }
    }
}

/// Dominant line ending plus exceptions, tracked through edits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineEndingMap {
    dominant: LineEnding,
    /// Sorted scalar offsets of LF characters (in normalized text) whose
    /// original terminator differs from `dominant`, with that terminator.
    exceptions: Vec<(usize, LineEnding)>,
}

impl LineEndingMap {
    /// A map where every line break uses `ending`.
    #[must_use]
    pub fn uniform(ending: LineEnding) -> Self {
        Self {
            dominant: ending,
            exceptions: Vec::new(),
        }
    }

    /// The dominant style; also used for newly inserted line breaks.
    #[must_use]
    pub fn dominant(&self) -> LineEnding {
        self.dominant
    }

    /// Whether the original file mixed styles and some exceptions survive.
    #[must_use]
    pub fn is_mixed(&self) -> bool {
        !self.exceptions.is_empty()
    }

    /// Switches the whole document to `ending` ("Edit → Line Endings").
    pub fn set_uniform(&mut self, ending: LineEnding) {
        self.dominant = ending;
        self.exceptions.clear();
    }

    /// Normalizes `raw` to LF and returns the text and its line-ending map.
    ///
    /// For files without any line break, `fallback` becomes the dominant style.
    #[must_use]
    pub fn normalize(raw: &str, fallback: LineEnding) -> (String, Self) {
        let mut text = String::with_capacity(raw.len());
        let mut endings: Vec<(usize, LineEnding)> = Vec::new();
        let (mut lf, mut crlf, mut cr) = (0usize, 0usize, 0usize);
        let mut scalar = 0usize;
        let mut chars = raw.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\r' => {
                    let ending = if chars.peek() == Some(&'\n') {
                        chars.next();
                        crlf += 1;
                        LineEnding::Crlf
                    } else {
                        cr += 1;
                        LineEnding::Cr
                    };
                    endings.push((scalar, ending));
                    text.push('\n');
                }
                '\n' => {
                    lf += 1;
                    endings.push((scalar, LineEnding::Lf));
                    text.push('\n');
                }
                other => text.push(other),
            }
            scalar += 1;
        }
        let dominant = if lf + crlf + cr == 0 {
            fallback
        } else if crlf >= lf && crlf >= cr {
            LineEnding::Crlf
        } else if lf >= cr {
            LineEnding::Lf
        } else {
            LineEnding::Cr
        };
        let exceptions = endings
            .into_iter()
            .filter(|&(_, e)| e != dominant)
            .collect();
        (
            text,
            Self {
                dominant,
                exceptions,
            },
        )
    }

    /// Updates exception positions after `removed` scalars at `start` were replaced
    /// by `inserted` scalars. Breaks inside the removed range are dropped; new
    /// breaks take the dominant style.
    pub fn apply_edit(&mut self, start: usize, removed: usize, inserted: usize) {
        if self.exceptions.is_empty() {
            return;
        }
        let end = start + removed;
        self.exceptions
            .retain(|&(pos, _)| pos < start || pos >= end);
        for (pos, _) in &mut self.exceptions {
            if *pos >= end {
                *pos = *pos - removed + inserted;
            }
        }
    }

    /// Writes LF-normalized `text` with original/dominant terminators.
    #[must_use]
    pub fn denormalize(&self, text: &str) -> String {
        if self.exceptions.is_empty() && self.dominant == LineEnding::Lf {
            return text.to_owned();
        }
        let dominant = self.dominant.as_str();
        let mut out = String::with_capacity(text.len() + text.len() / 16);
        let mut exceptions = self.exceptions.iter().peekable();
        for (scalar, c) in text.chars().enumerate() {
            if c == '\n' {
                while exceptions.peek().is_some_and(|(pos, _)| *pos < scalar) {
                    exceptions.next();
                }
                match exceptions.peek() {
                    Some(&&(pos, ending)) if pos == scalar => {
                        out.push_str(ending.as_str());
                        exceptions.next();
                    }
                    _ => out.push_str(dominant),
                }
            } else {
                out.push(c);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crlf_round_trip() {
        let raw = "# A\r\n\r\nB\r\n";
        let (text, map) = LineEndingMap::normalize(raw, LineEnding::Lf);
        assert_eq!(text, "# A\n\nB\n");
        assert_eq!(map.dominant(), LineEnding::Crlf);
        assert!(!map.is_mixed());
        assert_eq!(map.denormalize(&text), raw);
    }

    #[test]
    fn mixed_round_trip_and_edit() {
        let raw = "a\r\nb\nc\r\nd\re";
        let (text, mut map) = LineEndingMap::normalize(raw, LineEnding::Lf);
        assert_eq!(text, "a\nb\nc\nd\ne");
        assert_eq!(map.dominant(), LineEnding::Crlf);
        assert_eq!(map.denormalize(&text), raw);
        // Insert "XY\n" at the start: exceptions shift by 3; the new break is CRLF.
        map.apply_edit(0, 0, 3);
        let edited = format!("XY\n{text}");
        assert_eq!(map.denormalize(&edited), format!("XY\r\n{raw}"));
        // Delete "b\n" (scalars 5..7 after the insert): its LF exception disappears.
        map.apply_edit(5, 2, 0);
        let edited = "XY\na\nc\nd\ne";
        assert_eq!(map.denormalize(edited), "XY\r\na\r\nc\r\nd\re");
    }

    #[test]
    fn no_breaks_uses_fallback() {
        let (_, map) = LineEndingMap::normalize("A", LineEnding::Crlf);
        assert_eq!(map.dominant(), LineEnding::Crlf);
    }
}
