//! Automatic language detection
//! (`docs/design/settings.md#spell-checking-dictionaries`).
//!
//! About 100 characters from the first blocks of the document are identified
//! with `whatlang`; the dictionary changes only when the detection is
//! reliable. Chinese, Japanese, Hindi and Thai documents are checked as
//! English.

use crate::catalog::catalog_entry;
use crate::dictionary::DEFAULT_TAG;
use crate::store::DictionaryStore;
use crate::tag::LanguageTag;
use whatlang::Lang;

/// Number of characters used for language identification.
pub const SAMPLE_CHARS: usize = 100;

/// Builds the detection sample from the document's leading blocks (their
/// checkable text, in document order): blank blocks are skipped, blocks are
/// joined with a space and the result is cut at [`SAMPLE_CHARS`] characters.
#[must_use]
pub fn language_sample<'a>(blocks: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    let mut count = 0;
    for block in blocks {
        let block = block.trim();
        if block.is_empty() {
            continue;
        }
        if count > 0 {
            out.push(' ');
            count += 1;
        }
        for c in block.chars() {
            if count >= SAMPLE_CHARS {
                return out;
            }
            out.push(c);
            count += 1;
        }
        if count >= SAMPLE_CHARS {
            break;
        }
    }
    out
}

/// Dictionary tag for a detected language, if the catalog has one.
fn dictionary_for(lang: Lang) -> Option<&'static str> {
    Some(match lang {
        Lang::Epo => "eo",
        Lang::Rus => "ru",
        Lang::Spa => "es",
        Lang::Por => "pt",
        Lang::Ita => "it",
        Lang::Fra => "fr",
        Lang::Deu => "de",
        Lang::Ukr => "uk",
        Lang::Kat => "ka",
        Lang::Heb => "he",
        Lang::Pol => "pl",
        Lang::Kor => "ko",
        Lang::Nob => "nb",
        Lang::Dan => "da",
        Lang::Swe => "sv",
        Lang::Tur => "tr",
        Lang::Nld => "nl",
        Lang::Hun => "hu",
        Lang::Ces => "cs",
        Lang::Ell => "el",
        Lang::Bul => "bg",
        Lang::Ron => "ro",
        Lang::Slv => "sl",
        Lang::Hrv => "hr",
        Lang::Srp => "sr",
        Lang::Mkd => "mk",
        Lang::Lit => "lt",
        Lang::Lav => "lv",
        Lang::Est => "et",
        Lang::Vie => "vi",
        Lang::Pes => "fa",
        Lang::Nep => "ne",
        Lang::Tuk => "tk",
        Lang::Lat => "la",
        Lang::Slk => "sk",
        Lang::Cat => "ca",
        Lang::Hye => "hy",
        Lang::Cym => "cy",
        _ => return None,
    })
}

/// Identifies the language of `sample`.
///
/// Returns `None` (keep the current dictionary) when detection is not
/// reliable or the language has no dictionary in the catalog. English,
/// Chinese, Japanese, Hindi and Thai map to English: the current dictionary
/// if it is already an English variant, otherwise `en-US`. Chinese, Japanese,
/// Hindi and Thai only need to be the best candidate, because they never
/// switch to a non-English dictionary.
#[must_use]
pub fn detect_language(sample: &str, current: &LanguageTag) -> Option<LanguageTag> {
    let info = whatlang::detect(sample)?;
    let english = || {
        Some(if current.is_english() {
            current.clone()
        } else {
            LanguageTag::from_static(DEFAULT_TAG)
        })
    };
    match info.lang() {
        // These map to the default dictionary, so the best candidate is
        // enough; whatlang rarely rates Hindi reliable because Devanagari is
        // shared with Marathi and Nepali.
        Lang::Cmn | Lang::Jpn | Lang::Hin | Lang::Tha => english(),
        _ if !info.is_reliable() => None,
        Lang::Eng => english(),
        other => dictionary_for(other)
            .map(LanguageTag::from_static)
            .filter(|t| catalog_entry(t).is_some()),
    }
}

/// What automatic detection asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoLanguage {
    /// Keep checking with the current dictionary.
    Keep,
    /// Switch to this installed dictionary.
    Switch(LanguageTag),
    /// The document is in this language but its dictionary is not installed;
    /// keep the current dictionary until the user downloads it.
    NeedsDownload(LanguageTag),
}

/// Combines [`detect_language`] with the install state of `store`.
#[must_use]
pub fn resolve_auto(sample: &str, current: &LanguageTag, store: &DictionaryStore) -> AutoLanguage {
    match detect_language(sample, current) {
        None => AutoLanguage::Keep,
        Some(tag) if &tag == current => AutoLanguage::Keep,
        Some(tag) if store.is_installed(&tag) => AutoLanguage::Switch(tag),
        Some(tag) => AutoLanguage::NeedsDownload(tag),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn tag(s: &str) -> LanguageTag {
        LanguageTag::parse(s).unwrap()
    }

    #[test]
    fn sample_takes_about_100_chars_from_leading_blocks() {
        let long = "a".repeat(80);
        let s = language_sample(["Title", "", "  ", long.as_str(), "tail text here", "never"]);
        assert_eq!(s.chars().count(), SAMPLE_CHARS);
        assert!(s.starts_with("Title aaaa"));
        assert!(!s.contains("never"));
        assert_eq!(language_sample(["short"]), "short");
        assert_eq!(language_sample(std::iter::empty()), "");
    }

    #[test]
    fn sample_counts_characters_not_bytes() {
        let han = "漢".repeat(150);
        assert_eq!(
            language_sample([han.as_str()]).chars().count(),
            SAMPLE_CHARS
        );
    }

    #[test]
    fn detects_german_and_french() {
        let us = tag("en-US");
        let de =
            "Die Rechtschreibprüfung soll nur natürlichsprachlichen Text prüfen und keinen Code.";
        assert_eq!(detect_language(de, &us), Some(tag("de")));
        let fr = "La vérification orthographique ne vérifie que le texte en langage naturel du document.";
        assert_eq!(detect_language(fr, &us), Some(tag("fr")));
    }

    #[test]
    fn cjk_hindi_thai_are_checked_as_english() {
        let samples = [
            "拼写检查只检查自然语言正文，不检查代码、数学公式、网址和标签。这是一个中文段落。",
            "スペルチェックは自然言語の本文だけを確認し、コードや数式は確認しません。",
            "वर्तनी जाँच केवल प्राकृतिक भाषा के पाठ की जाँच करती है, कोड की नहीं।",
            "การตรวจสอบการสะกดจะตรวจสอบเฉพาะข้อความภาษาธรรมชาติเท่านั้น ไม่ตรวจโค้ด",
        ];
        for s in samples {
            assert_eq!(detect_language(s, &tag("de")), Some(tag("en-US")), "{s}");
            assert_eq!(detect_language(s, &tag("en-GB")), Some(tag("en-GB")), "{s}");
        }
    }

    #[test]
    fn english_keeps_current_variant() {
        let s = "Spell checking only checks natural language text and never code or math.";
        assert_eq!(detect_language(s, &tag("en-GB")), Some(tag("en-GB")));
        assert_eq!(detect_language(s, &tag("fr")), Some(tag("en-US")));
    }

    #[test]
    fn unreliable_detection_keeps_current() {
        assert_eq!(detect_language("ok", &tag("en-US")), None);
        assert_eq!(detect_language("", &tag("en-US")), None);
    }

    #[test]
    fn languages_without_dictionary_keep_current() {
        let ar = "يتحقق مدقق الإملاء من النص المكتوب باللغة الطبيعية فقط وليس من الشيفرة البرمجية.";
        assert_eq!(detect_language(ar, &tag("en-US")), None);
    }

    #[test]
    fn every_mapped_language_is_in_the_catalog() {
        for lang in Lang::all() {
            if let Some(t) = dictionary_for(*lang) {
                assert!(catalog_entry(&tag(t)).is_some(), "{t}");
            }
        }
    }

    #[test]
    fn resolve_auto_reports_switch_keep_and_download() {
        let dir = tempfile::tempdir().unwrap();
        let store = DictionaryStore::at(dir.path());
        let en = "Spell checking only checks natural language text and never code or math.";
        assert_eq!(resolve_auto(en, &tag("en-US"), &store), AutoLanguage::Keep);
        assert_eq!(
            resolve_auto(en, &tag("de"), &store),
            AutoLanguage::Switch(tag("en-US"))
        );
        let de =
            "Die Rechtschreibprüfung soll nur natürlichsprachlichen Text prüfen und keinen Code.";
        assert_eq!(
            resolve_auto(de, &tag("en-US"), &store),
            AutoLanguage::NeedsDownload(tag("de"))
        );
        assert_eq!(
            resolve_auto("ok", &tag("en-US"), &store),
            AutoLanguage::Keep
        );
    }
}
