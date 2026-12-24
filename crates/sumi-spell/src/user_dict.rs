//! The user dictionary behind "Learn Spelling" / "Unlearn Spelling"
//! (`docs/design/settings.md#spell-checking-dictionaries`).
//!
//! Stored in the user data directory ([`AppDirs::user_dictionary`]) as UTF-8
//! text, one word per line, sorted, LF line endings. It is shared by every
//! language. Each change is written through immediately with an atomic
//! replace; a failed write leaves memory and disk unchanged.

use crate::error::SpellError;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use sumi_config::AppDirs;

/// A set of accepted words with Hunspell case rules.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WordSet(BTreeSet<String>);

/// Words the user has taught Sumi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDictionary {
    path: PathBuf,
    words: WordSet,
}

/// Normalizes a word for storage and lookup: trims it and folds the
/// typographic apostrophe to `'`.
fn normalize(word: &str) -> String {
    word.trim().replace('\u{2019}', "'")
}

fn title_case(lower: &str) -> String {
    let mut chars = lower.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

impl WordSet {
    /// Adds `word`; `false` if it was already there.
    pub fn insert(&mut self, word: &str) -> bool {
        self.0.insert(normalize(word))
    }

    /// Removes `word`; `false` if it was not there.
    pub fn remove(&mut self, word: &str) -> bool {
        self.0.remove(&normalize(word))
    }

    /// Whether `word` is in the set exactly as given.
    #[must_use]
    pub fn contains(&self, word: &str) -> bool {
        self.0.contains(&normalize(word))
    }

    /// Whether the set accepts `word`, following Hunspell case rules: a
    /// lowercase word also accepts its title-case and all-caps forms, a
    /// title-case word also accepts all caps.
    #[must_use]
    pub fn accepts(&self, word: &str) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let word = normalize(word);
        if self.0.contains(&word) {
            return true;
        }
        let lower = word.to_lowercase();
        let title = title_case(&lower);
        let is_upper = word == word.to_uppercase() && word != lower;
        if (word == title || is_upper) && self.0.contains(&lower) {
            return true;
        }
        is_upper && self.0.contains(&title)
    }
}

impl UserDictionary {
    /// An empty dictionary that persists to `path`.
    #[must_use]
    pub fn empty(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            words: WordSet::default(),
        }
    }

    /// Loads the user dictionary from the user data directory.
    ///
    /// # Errors
    /// See [`UserDictionary::load_from`].
    pub fn load(dirs: &AppDirs) -> Result<Self, SpellError> {
        Self::load_from(dirs.user_dictionary())
    }

    /// Loads `path`; a missing file is an empty dictionary. Blank lines are
    /// ignored.
    ///
    /// # Errors
    /// [`SpellError::Io`] if the file exists but cannot be read as UTF-8.
    pub fn load_from(path: impl Into<PathBuf>) -> Result<Self, SpellError> {
        let path = path.into();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(SpellError::io(&path, &e)),
        };
        let words = text
            .lines()
            .map(normalize)
            .filter(|w| !w.is_empty())
            .collect();
        Ok(Self {
            path,
            words: WordSet(words),
        })
    }

    /// File the dictionary persists to.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Learned words, sorted.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.words.0.iter().map(String::as_str)
    }

    /// Whether `word` was learned exactly as given (the condition for
    /// offering "Unlearn Spelling").
    #[must_use]
    pub fn contains(&self, word: &str) -> bool {
        self.words.contains(word)
    }

    /// Whether the user dictionary accepts `word` ([`WordSet::accepts`]).
    #[must_use]
    pub fn accepts(&self, word: &str) -> bool {
        self.words.accepts(word)
    }

    /// "Learn Spelling": adds `word` and persists. Returns `false` if it was
    /// already learned.
    ///
    /// # Errors
    /// [`SpellError::InvalidWord`] for empty input or input with whitespace;
    /// [`SpellError::Io`] if persisting fails (the word is not added).
    pub fn learn(&mut self, word: &str) -> Result<bool, SpellError> {
        let word = normalize(word);
        if word.is_empty() || word.chars().any(char::is_whitespace) {
            return Err(SpellError::InvalidWord(word));
        }
        if !self.words.insert(&word) {
            return Ok(false);
        }
        if let Err(e) = self.save() {
            self.words.remove(&word);
            return Err(e);
        }
        Ok(true)
    }

    /// "Unlearn Spelling": removes `word` and persists. Returns `false` if it
    /// was not learned.
    ///
    /// # Errors
    /// [`SpellError::Io`] if persisting fails (the word is kept).
    pub fn unlearn(&mut self, word: &str) -> Result<bool, SpellError> {
        if !self.words.remove(word) {
            return Ok(false);
        }
        if let Err(e) = self.save() {
            self.words.insert(word);
            return Err(e);
        }
        Ok(true)
    }

    fn save(&self) -> Result<(), SpellError> {
        let mut text = String::new();
        for w in &self.words.0 {
            text.push_str(w);
            text.push('\n');
        }
        crate::store::write_atomic(&self.path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn learn_persists_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = AppDirs::at(dir.path());
        let mut user = UserDictionary::load(&dirs).unwrap();
        assert_eq!(user.words().count(), 0);
        assert!(user.learn("Sumi").unwrap());
        assert!(user.learn("gpui").unwrap());
        assert!(!user.learn("gpui").unwrap());
        let text = std::fs::read_to_string(dirs.user_dictionary()).unwrap();
        assert_eq!(text, "Sumi\ngpui\n");
        let again = UserDictionary::load(&dirs).unwrap();
        assert_eq!(again, user);
    }

    #[test]
    fn unlearn_removes_and_persists() {
        let dir = tempfile::tempdir().unwrap();
        let mut user = UserDictionary::empty(dir.path().join("user.dic"));
        user.learn("ropey").unwrap();
        assert!(user.unlearn("ropey").unwrap());
        assert!(!user.unlearn("ropey").unwrap());
        assert!(!user.accepts("ropey"));
        let text = std::fs::read_to_string(user.path()).unwrap();
        assert_eq!(text, "");
    }

    #[test]
    fn case_rules_follow_hunspell() {
        let dir = tempfile::tempdir().unwrap();
        let mut user = UserDictionary::empty(dir.path().join("user.dic"));
        user.learn("gpui").unwrap();
        user.learn("Sumi").unwrap();
        assert!(user.accepts("gpui"));
        assert!(user.accepts("Gpui"));
        assert!(user.accepts("GPUI"));
        assert!(!user.accepts("gPui"));
        assert!(user.accepts("Sumi"));
        assert!(user.accepts("SUMI"));
        assert!(!user.accepts("sumi"));
    }

    #[test]
    fn typographic_apostrophe_is_folded() {
        let dir = tempfile::tempdir().unwrap();
        let mut user = UserDictionary::empty(dir.path().join("user.dic"));
        user.learn("y\u{2019}all").unwrap();
        assert!(user.accepts("y'all"));
        assert!(user.contains("y\u{2019}all"));
    }

    #[test]
    fn rejects_non_words() {
        let dir = tempfile::tempdir().unwrap();
        let mut user = UserDictionary::empty(dir.path().join("user.dic"));
        assert_eq!(
            user.learn("two words").unwrap_err().code(),
            "spell.userDictionary.invalidWord"
        );
        assert!(user.learn("  ").is_err());
    }

    #[test]
    fn failed_write_keeps_state() {
        let dir = tempfile::tempdir().unwrap();
        // The parent "directory" is a file, so persisting fails.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        let mut user = UserDictionary::empty(blocker.join("user.dic"));
        let err = user.learn("word").unwrap_err();
        assert_eq!(err.code(), "spell.io");
        assert!(!user.contains("word"));
    }

    #[test]
    fn load_ignores_blank_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("user.dic");
        std::fs::write(&path, "alpha\r\n\r\n  beta  \n").unwrap();
        let user = UserDictionary::load_from(&path).unwrap();
        assert_eq!(user.words().collect::<Vec<_>>(), ["alpha", "beta"]);
    }
}
