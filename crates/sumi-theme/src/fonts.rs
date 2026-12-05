//! Fonts bundled with the built-in themes
//! (`docs/design/interface.md#font-roles`, `docs/architecture.md#settings-and-themes`).
//!
//! Open Sans (Clean), PT Serif (Paper), Vollkorn (Folio), Merriweather and
//! Lato (Journal) are embedded unmodified, all under the SIL Open Font
//! License 1.1 (see `NOTICE` and `fonts/<family>/OFL.txt`). Only the faces the
//! themes use are shipped: regular, bold and italic of each body font, and
//! bold Lato for Journal headings. `sumi-app` registers them with GPUI and the
//! export pipeline feeds them to its text layout; other weights and styles
//! are synthesized or fall back like any system font.

/// Upright or italic face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontStyle {
    /// Upright.
    Normal,
    /// Italic.
    Italic,
}

/// One embedded font face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BundledFont {
    /// Family name as written in theme `fonts` lists (e.g. `"PT Serif"`).
    pub family: &'static str,
    /// CSS-style weight 100–900.
    pub weight: u16,
    /// Upright or italic.
    pub style: FontStyle,
    /// File name under `fonts/<family>/`.
    pub file_name: &'static str,
    /// The TrueType file.
    pub data: &'static [u8],
}

/// A bundled font family's license (SIL Open Font License 1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontLicense {
    /// Family name.
    pub family: &'static str,
    /// Full text of the family's `OFL.txt`, including its copyright line.
    pub text: &'static str,
}

macro_rules! face {
    ($family:literal, $dir:literal, $file:literal, $weight:literal, $style:ident) => {
        BundledFont {
            family: $family,
            weight: $weight,
            style: FontStyle::$style,
            file_name: $file,
            data: include_bytes!(concat!("../fonts/", $dir, "/", $file)),
        }
    };
}

/// Every embedded face, grouped by family in theme order.
pub const BUNDLED_FONTS: &[BundledFont] = &[
    face!(
        "Open Sans",
        "open-sans",
        "OpenSans-Regular.ttf",
        400,
        Normal
    ),
    face!("Open Sans", "open-sans", "OpenSans-Bold.ttf", 700, Normal),
    face!("Open Sans", "open-sans", "OpenSans-Italic.ttf", 400, Italic),
    face!(
        "PT Serif",
        "pt-serif",
        "PT_Serif-Web-Regular.ttf",
        400,
        Normal
    ),
    face!("PT Serif", "pt-serif", "PT_Serif-Web-Bold.ttf", 700, Normal),
    face!(
        "PT Serif",
        "pt-serif",
        "PT_Serif-Web-Italic.ttf",
        400,
        Italic
    ),
    face!("Vollkorn", "vollkorn", "Vollkorn-Regular.ttf", 400, Normal),
    face!("Vollkorn", "vollkorn", "Vollkorn-Bold.ttf", 700, Normal),
    face!("Vollkorn", "vollkorn", "Vollkorn-Italic.ttf", 400, Italic),
    face!(
        "Merriweather",
        "merriweather",
        "Merriweather-Regular.ttf",
        400,
        Normal
    ),
    face!(
        "Merriweather",
        "merriweather",
        "Merriweather-Bold.ttf",
        700,
        Normal
    ),
    face!(
        "Merriweather",
        "merriweather",
        "Merriweather-Italic.ttf",
        400,
        Italic
    ),
    face!("Lato", "lato", "Lato-Bold.ttf", 700, Normal),
];

/// License of each bundled family.
pub const FONT_LICENSES: &[FontLicense] = &[
    FontLicense {
        family: "Open Sans",
        text: include_str!("../fonts/open-sans/OFL.txt"),
    },
    FontLicense {
        family: "PT Serif",
        text: include_str!("../fonts/pt-serif/OFL.txt"),
    },
    FontLicense {
        family: "Vollkorn",
        text: include_str!("../fonts/vollkorn/OFL.txt"),
    },
    FontLicense {
        family: "Merriweather",
        text: include_str!("../fonts/merriweather/OFL.txt"),
    },
    FontLicense {
        family: "Lato",
        text: include_str!("../fonts/lato/OFL.txt"),
    },
];

/// Whether `family` (ASCII case-insensitive) is a bundled family.
#[must_use]
pub fn is_bundled_family(family: &str) -> bool {
    BUNDLED_FONTS
        .iter()
        .any(|f| f.family.eq_ignore_ascii_case(family.trim()))
}

/// The bundled face of `family` (ASCII case-insensitive) and `style` that
/// best matches `weight`, using the CSS font-weight matching order: for
/// 400–500 the exact weight, then heavier weights up to 500, then lighter
/// weights, then heavier ones; below 400 lighter first; above 500 heavier
/// first. `None` when the family has no face in that style (the caller
/// synthesizes it from the upright face or falls back).
#[must_use]
pub fn bundled_font(family: &str, weight: u16, style: FontStyle) -> Option<&'static BundledFont> {
    let family = family.trim();
    let w = i32::from(weight);
    // Lower key = better match.
    let rank = |face: i32| -> (u8, i32) {
        if face == w {
            (0, 0)
        } else if (400..=500).contains(&w) && face > w && face <= 500 {
            (1, face - w)
        } else if w <= 500 && face < w {
            (2, w - face)
        } else if w <= 500 {
            (3, face - w)
        } else if face > w {
            (1, face - w)
        } else {
            (2, w - face)
        }
    };
    BUNDLED_FONTS
        .iter()
        .filter(|f| f.style == style && f.family.eq_ignore_ascii_case(family))
        .min_by_key(|f| rank(i32::from(f.weight)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_is_a_truetype_file() {
        for f in BUNDLED_FONTS {
            // TrueType outlines: version 0x00010000.
            assert_eq!(f.data.get(..4), Some(&[0, 1, 0, 0][..]), "{}", f.file_name);
            assert!(f.data.len() > 10_000, "{}", f.file_name);
            assert!(
                FONT_LICENSES.iter().any(|l| l.family == f.family),
                "{}",
                f.family
            );
        }
        for l in FONT_LICENSES {
            assert!(
                l.text
                    .to_ascii_uppercase()
                    .contains("SIL OPEN FONT LICENSE"),
                "{}",
                l.family
            );
            assert!(l.text.contains("Copyright"), "{}", l.family);
        }
    }

    #[test]
    fn theme_fonts_are_bundled() {
        // Font roles of docs/design/interface.md#font-roles.
        for family in ["Open Sans", "PT Serif", "Vollkorn", "Merriweather", "Lato"] {
            assert!(is_bundled_family(family), "{family}");
        }
        assert!(is_bundled_family(" open sans "));
        assert!(!is_bundled_family("Arial"));
    }

    #[test]
    fn weight_matching() {
        let file = |family, weight, style| bundled_font(family, weight, style).map(|f| f.file_name);
        use FontStyle::*;
        assert_eq!(file("Open Sans", 400, Normal), Some("OpenSans-Regular.ttf"));
        assert_eq!(file("open sans", 700, Normal), Some("OpenSans-Bold.ttf"));
        assert_eq!(file("Open Sans", 400, Italic), Some("OpenSans-Italic.ttf"));
        // No bold italic: the italic face is the closest italic.
        assert_eq!(file("Open Sans", 700, Italic), Some("OpenSans-Italic.ttf"));
        assert_eq!(
            file("PT Serif", 500, Normal),
            Some("PT_Serif-Web-Regular.ttf")
        );
        assert_eq!(file("PT Serif", 600, Normal), Some("PT_Serif-Web-Bold.ttf"));
        assert_eq!(
            file("PT Serif", 300, Normal),
            Some("PT_Serif-Web-Regular.ttf")
        );
        assert_eq!(file("Vollkorn", 900, Normal), Some("Vollkorn-Bold.ttf"));
        // Only bold Lato is bundled.
        assert_eq!(file("Lato", 400, Normal), Some("Lato-Bold.ttf"));
        assert_eq!(file("Lato", 700, Italic), None);
        assert_eq!(file("Arial", 400, Normal), None);
    }
}
