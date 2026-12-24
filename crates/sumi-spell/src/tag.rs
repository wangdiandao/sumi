//! Language tags and the spell-check preference value.

use std::fmt;

/// A dictionary language tag such as `en-US`, `de` or `sr-Latn`.
///
/// Tags name dictionary files, so they are restricted to ASCII letters,
/// digits and `-`: a primary subtag of 2–3 letters followed by subtags of
/// 2–8 alphanumerics. Parsing accepts `_` as a separator (`en_US`) and
/// canonicalizes the case of catalog tags.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageTag(String);

impl LanguageTag {
    /// Parses and canonicalizes a tag; `None` if it is not a valid tag.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let s = input.trim().replace('_', "-");
        let mut parts = s.split('-');
        let primary = parts.next()?;
        if !(2..=3).contains(&primary.len()) || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        for sub in parts {
            if !(2..=8).contains(&sub.len()) || !sub.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
        }
        if let Some(e) = crate::catalog::catalog()
            .iter()
            .find(|e| e.tag().0.eq_ignore_ascii_case(&s))
        {
            return Some(e.tag());
        }
        Some(Self(s))
    }

    pub(crate) fn from_static(tag: &'static str) -> Self {
        Self(tag.to_owned())
    }

    /// The tag text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this is an English dictionary (`en`, `en-*`).
    #[must_use]
    pub fn is_english(&self) -> bool {
        self.0 == "en" || self.0.starts_with("en-")
    }
}

/// The language checked before any other is chosen or detected.
impl Default for LanguageTag {
    fn default() -> Self {
        Self::from_static(crate::dictionary::DEFAULT_TAG)
    }
}

impl fmt::Display for LanguageTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The Preferences value "spell check": auto-detect language, disabled, or a
/// specific language (`EditorPrefs::spell_check` in `sumi-config`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpellSetting {
    /// Detect the document language automatically (the default).
    Auto,
    /// Spell checking is off.
    Disabled,
    /// Always check with this language.
    Language(LanguageTag),
}

impl SpellSetting {
    /// Reads the stored preference string. Unknown or malformed values fall
    /// back to [`SpellSetting::Auto`], the product default.
    #[must_use]
    pub fn from_pref(value: &str) -> Self {
        match value.trim() {
            "auto" | "" => Self::Auto,
            "disabled" => Self::Disabled,
            other => LanguageTag::parse(other).map_or(Self::Auto, Self::Language),
        }
    }

    /// The preference string to store.
    #[must_use]
    pub fn to_pref(&self) -> String {
        match self {
            Self::Auto => "auto".into(),
            Self::Disabled => "disabled".into(),
            Self::Language(tag) => tag.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_canonicalizes_catalog_tags() {
        assert_eq!(LanguageTag::parse("en_us").unwrap().as_str(), "en-US");
        assert_eq!(LanguageTag::parse("SR-latn").unwrap().as_str(), "sr-Latn");
        assert_eq!(LanguageTag::parse("de").unwrap().as_str(), "de");
        // Unknown but well-formed tags are kept (manually installed dictionaries).
        assert_eq!(LanguageTag::parse("xx-YY").unwrap().as_str(), "xx-YY");
    }

    #[test]
    fn parse_rejects_path_like_input() {
        for bad in [
            "",
            "e",
            "../en",
            "en/US",
            "en-",
            "en US",
            "engl",
            "en-ü1",
            "en-123456789",
        ] {
            assert_eq!(LanguageTag::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn english_detection() {
        assert!(LanguageTag::parse("en-GB").unwrap().is_english());
        assert!(!LanguageTag::parse("eo").unwrap().is_english());
    }

    #[test]
    fn setting_round_trip_and_default() {
        assert_eq!(SpellSetting::from_pref("auto"), SpellSetting::Auto);
        assert_eq!(SpellSetting::from_pref("disabled"), SpellSetting::Disabled);
        let fr = SpellSetting::from_pref("fr");
        assert_eq!(fr.to_pref(), "fr");
        assert_eq!(SpellSetting::from_pref("not a tag"), SpellSetting::Auto);
        assert_eq!(
            SpellSetting::from_pref(&sumi_config::Preferences::default().editor.spell_check),
            SpellSetting::Auto
        );
    }
}
