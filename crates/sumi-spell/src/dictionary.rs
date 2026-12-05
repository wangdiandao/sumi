//! Hunspell dictionaries loaded with `spellbook`, including the bundled
//! English dictionaries.

use crate::error::SpellError;
use crate::tag::LanguageTag;
use std::fmt;

/// `en_US` affix file (SCOWL size 60, packaged by `wooorm/dictionaries`).
const EN_US_AFF: &str = include_str!("../dictionaries/en-US/en_US.aff");
/// `en_US` word list.
const EN_US_DIC: &str = include_str!("../dictionaries/en-US/en_US.dic");
/// `en_GB` (`-ise` spelling) affix file.
const EN_GB_AFF: &str = include_str!("../dictionaries/en-GB/en_GB.aff");
/// `en_GB` word list.
const EN_GB_DIC: &str = include_str!("../dictionaries/en-GB/en_GB.dic");

/// Tags of the dictionaries that ship with Sumi.
pub const BUNDLED_TAGS: [&str; 2] = ["en-US", "en-GB"];

/// The fallback language: used when automatic detection is unsure and for
/// Chinese, Japanese, Hindi and Thai documents.
pub const DEFAULT_TAG: &str = "en-US";

/// A loaded Hunspell dictionary for one language.
pub struct SpellDictionary {
    tag: LanguageTag,
    inner: spellbook::Dictionary,
}

impl fmt::Debug for SpellDictionary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpellDictionary")
            .field("tag", &self.tag)
            .finish_non_exhaustive()
    }
}

impl SpellDictionary {
    /// Parses a dictionary from the contents of its `.aff` and `.dic` files.
    ///
    /// # Errors
    /// [`SpellError::InvalidDictionary`] if `spellbook` rejects the files.
    pub fn from_hunspell(tag: LanguageTag, aff: &str, dic: &str) -> Result<Self, SpellError> {
        let aff = aff.strip_prefix('\u{feff}').unwrap_or(aff);
        let dic = dic.strip_prefix('\u{feff}').unwrap_or(dic);
        match spellbook::Dictionary::new(aff, dic) {
            Ok(inner) => Ok(Self { tag, inner }),
            Err(e) => Err(SpellError::InvalidDictionary {
                tag: tag.to_string(),
                message: e.to_string(),
            }),
        }
    }

    /// Parses dictionary files given as raw bytes (they must be UTF-8).
    ///
    /// # Errors
    /// [`SpellError::InvalidDictionary`] for non-UTF-8 or unparsable files.
    pub fn from_hunspell_bytes(
        tag: LanguageTag,
        aff: &[u8],
        dic: &[u8],
    ) -> Result<Self, SpellError> {
        fn utf8<'b>(tag: &LanguageTag, bytes: &'b [u8], what: &str) -> Result<&'b str, SpellError> {
            std::str::from_utf8(bytes).map_err(|_| SpellError::InvalidDictionary {
                tag: tag.to_string(),
                message: format!("{what} file is not UTF-8"),
            })
        }
        let aff = utf8(&tag, aff, ".aff")?;
        let dic = utf8(&tag, dic, ".dic")?;
        Self::from_hunspell(tag, aff, dic)
    }

    /// Loads a bundled dictionary; `None` if `tag` is not bundled.
    ///
    /// # Errors
    /// Only if the bundled files are corrupt (a build defect).
    pub fn bundled(tag: &LanguageTag) -> Option<Result<Self, SpellError>> {
        let (aff, dic) = match tag.as_str() {
            "en-US" => (EN_US_AFF, EN_US_DIC),
            "en-GB" => (EN_GB_AFF, EN_GB_DIC),
            _ => return None,
        };
        Some(Self::from_hunspell(tag.clone(), aff, dic))
    }

    /// Dictionary language.
    #[must_use]
    pub fn tag(&self) -> &LanguageTag {
        &self.tag
    }

    /// Whether the dictionary accepts `word` (Hunspell rules, including
    /// case variants and affixes).
    #[must_use]
    pub fn check(&self, word: &str) -> bool {
        self.inner.check(word)
    }

    /// Replacement suggestions for `word`, best first.
    #[must_use]
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.inner.suggest(word, &mut out);
        out
    }
}

/// Whether `tag` names a bundled dictionary.
#[must_use]
pub fn is_bundled(tag: &LanguageTag) -> bool {
    BUNDLED_TAGS.contains(&tag.as_str())
}
