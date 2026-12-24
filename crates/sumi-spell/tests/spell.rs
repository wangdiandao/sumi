//! Integration tests for `sumi-spell`
//! (`docs/design/settings.md#spell-checking-dictionaries`).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers outside #[test]
#![allow(clippy::single_range_in_vec_init)] // skip lists with one range

use pretty_assertions::assert_eq;
use std::cell::RefCell;
use std::sync::OnceLock;
use sumi_config::AppDirs;
use sumi_spell::{
    CancelToken, DictionaryFetcher, DictionaryFiles, DictionaryStore, FetchError,
    InstalledDictionary, LanguageTag, Misspelling, RemoteFile, SpellChecker, SpellDictionary,
    SpellingActions, UserDictionary, WordSet, catalog_entry, word_at,
};

const TINY_AFF: &str = "SET UTF-8\nTRY aehlltw\n";
const TINY_DIC: &str = "2\nhallo\nwelt\n";

fn tag(s: &str) -> LanguageTag {
    LanguageTag::parse(s).unwrap()
}

fn en_us() -> &'static SpellDictionary {
    static D: OnceLock<SpellDictionary> = OnceLock::new();
    D.get_or_init(|| SpellDictionary::bundled(&tag("en-US")).unwrap().unwrap())
}

fn en_gb() -> &'static SpellDictionary {
    static D: OnceLock<SpellDictionary> = OnceLock::new();
    D.get_or_init(|| SpellDictionary::bundled(&tag("en-GB")).unwrap().unwrap())
}

fn tiny_files() -> DictionaryFiles {
    DictionaryFiles {
        aff: TINY_AFF.into(),
        dic: TINY_DIC.into(),
        license: Some(b"test license".to_vec()),
    }
}

fn empty_user() -> (tempfile::TempDir, UserDictionary) {
    let dir = tempfile::tempdir().unwrap();
    let user = UserDictionary::load(&AppDirs::at(dir.path())).unwrap();
    (dir, user)
}

#[test]
fn bundled_english_us_and_uk() {
    assert_eq!(en_us().tag().as_str(), "en-US");
    assert!(en_us().check("color"));
    assert!(en_us().check("optimize"));
    assert!(!en_us().check("optimise"));
    assert!(en_gb().check("colour"));
    assert!(en_gb().check("optimise"));
    assert!(SpellDictionary::bundled(&tag("de")).is_none());
}

#[test]
fn typographic_apostrophe_is_accepted() {
    assert!(en_us().check("don't"));
    assert!(en_us().check("don\u{2019}t"));
}

#[test]
fn reports_misspelled_ranges_in_scalar_offsets() {
    let (_d, user) = empty_user();
    let checker = SpellChecker::new(en_us(), &user);
    let text = "中文 This sentnce has a wrod.";
    let found = checker.check(text, &[]);
    assert_eq!(
        found,
        [
            Misspelling {
                range: 8..15,
                word: "sentnce".into()
            },
            Misspelling {
                range: 22..26,
                word: "wrod".into()
            },
        ]
    );
}

#[test]
fn skips_code_math_urls_and_html_ranges() {
    let (_d, user) = empty_user();
    let checker = SpellChecker::new(en_us(), &user);
    // The caller (editor) supplies Markdown ranges: inline code, math, HTML tag.
    let text = "Use `let mian()` and $\\alpah$ with <spna> at https://exmaple.com/pth please";
    let ranges: Vec<_> = ["`let mian()`", "$\\alpah$", "<spna>"]
        .iter()
        .map(|needle| {
            let b = text.find(needle).unwrap();
            let s = text[..b].chars().count();
            s..s + needle.chars().count()
        })
        .collect();
    assert_eq!(checker.check(text, &ranges), []);
    // Without the ranges the same words are flagged; the URL never is.
    let words: Vec<_> = checker
        .check(text, &[])
        .into_iter()
        .map(|m| m.word)
        .collect();
    assert_eq!(words, ["mian", "alpah", "spna"]);
}

#[test]
fn suggestions_offer_the_intended_word() {
    let (_d, user) = empty_user();
    let checker = SpellChecker::new(en_us(), &user);
    assert!(checker.suggestions("wrod").iter().any(|s| s == "word"));
    assert!(
        checker
            .suggestions("recieve")
            .iter()
            .any(|s| s == "receive")
    );
}

#[test]
fn learn_and_unlearn_drive_checking_and_context_menu() {
    let (dir, mut user) = empty_user();
    {
        let checker = SpellChecker::new(en_us(), &user);
        let actions = checker.actions("Sumi");
        assert!(actions.learn);
        assert!(!actions.unlearn);
        assert_eq!(checker.check("Sumi rocks", &[]).len(), 1);
        assert_eq!(checker.actions("word"), SpellingActions::default());
    }
    user.learn("Sumi").unwrap();
    {
        let checker = SpellChecker::new(en_us(), &user);
        assert_eq!(checker.check("Sumi rocks. SUMI!", &[]), []);
        assert_eq!(
            checker.actions("Sumi"),
            SpellingActions {
                suggestions: vec![],
                learn: false,
                unlearn: true
            }
        );
    }
    // The user dictionary lives in the user data directory and survives reloads.
    let reloaded = UserDictionary::load(&AppDirs::at(dir.path())).unwrap();
    assert!(reloaded.contains("Sumi"));
    user.unlearn("Sumi").unwrap();
    let checker = SpellChecker::new(en_us(), &user);
    assert_eq!(checker.check("Sumi", &[]).len(), 1);
}

#[test]
fn word_under_pointer() {
    let text = "a wrod `code`";
    assert_eq!(word_at(text, 3, &[], true), Some((2..6, "wrod".into())));
    assert_eq!(word_at(text, 6, &[], true), Some((2..6, "wrod".into())));
    assert_eq!(word_at(text, 9, &[7..13], true), None);
}

#[test]
fn checks_with_a_downloaded_style_dictionary() {
    let dict = SpellDictionary::from_hunspell(tag("de"), TINY_AFF, TINY_DIC).unwrap();
    let (_d, user) = empty_user();
    let checker = SpellChecker::new(&dict, &user);
    let found: Vec<_> = checker
        .check("hallo welt walt", &[])
        .into_iter()
        .map(|m| m.word)
        .collect();
    assert_eq!(found, ["walt"]);
    // Non-English dictionaries still check non-Latin words.
    assert_eq!(checker.check("Привет", &[]).len(), 1);
}

#[test]
fn invalid_dictionaries_are_rejected() {
    let err =
        SpellDictionary::from_hunspell_bytes(tag("de"), b"SET UTF-8\n", &[0xff, 0xfe]).unwrap_err();
    assert_eq!(err.code(), "spell.dictionary.invalid");
    let err = SpellDictionary::from_hunspell(tag("de"), "FLAG num\n", "1\nword/abc\n").unwrap_err();
    assert_eq!(err.code(), "spell.dictionary.invalid");
}

#[test]
fn store_lists_bundled_then_downloaded() {
    let dir = tempfile::tempdir().unwrap();
    let dirs = AppDirs::at(dir.path());
    let store = DictionaryStore::new(&dirs);
    assert_eq!(store.dir(), dirs.dictionaries());
    let bundled = vec![
        InstalledDictionary {
            tag: tag("en-US"),
            bundled: true,
        },
        InstalledDictionary {
            tag: tag("en-GB"),
            bundled: true,
        },
    ];
    // Missing directory: only the bundled dictionaries.
    assert_eq!(store.installed(), bundled);

    store.install(&tag("fr"), &tiny_files()).unwrap();
    store.install(&tag("de"), &tiny_files()).unwrap();
    // Noise: the user dictionary, an orphan .dic, a non-tag name.
    UserDictionary::load(&dirs).unwrap().learn("x").unwrap();
    std::fs::write(store.dir().join("it.dic"), TINY_DIC).unwrap();
    std::fs::write(store.dir().join("not a tag.aff"), TINY_AFF).unwrap();

    let mut expected = bundled;
    expected.extend(["de", "fr"].map(|t| InstalledDictionary {
        tag: tag(t),
        bundled: false,
    }));
    assert_eq!(store.installed(), expected);
    assert!(store.is_installed(&tag("de")));
    assert!(!store.is_installed(&tag("it")));
    assert_eq!(
        std::fs::read(store.dir().join("de.license")).unwrap(),
        b"test license"
    );
    let de = store.load(&tag("de")).unwrap();
    assert!(de.check("hallo"));
    assert_eq!(
        store.load(&tag("it")).unwrap_err().code(),
        "spell.dictionary.notInstalled"
    );
    assert!(store.load(&tag("en-GB")).unwrap().check("colour"));
}

#[test]
fn install_validates_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let store = DictionaryStore::at(dir.path());
    let bad = DictionaryFiles {
        aff: b"FLAG num\n".to_vec(),
        dic: b"1\nword/abc\n".to_vec(),
        license: None,
    };
    assert!(store.install(&tag("de"), &bad).is_err());
    assert!(!store.is_installed(&tag("de")));
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    assert_eq!(
        store
            .install(&tag("en-US"), &tiny_files())
            .unwrap_err()
            .code(),
        "spell.dictionary.bundled"
    );
}

#[test]
fn remove_downloaded_dictionary() {
    let dir = tempfile::tempdir().unwrap();
    let store = DictionaryStore::at(dir.path());
    store.install(&tag("fr"), &tiny_files()).unwrap();
    assert!(store.remove(&tag("fr")).unwrap());
    assert!(!store.is_installed(&tag("fr")));
    assert!(!dir.path().join("fr.license").exists());
    assert!(!store.remove(&tag("fr")).unwrap());
    assert!(store.remove(&tag("en-US")).is_err());
}

/// Records requested URLs and serves the tiny dictionary.
struct FakeFetcher {
    urls: RefCell<Vec<String>>,
    fail: Option<FetchError>,
    cancel_after: Option<usize>,
}

impl FakeFetcher {
    fn ok() -> Self {
        Self {
            urls: RefCell::default(),
            fail: None,
            cancel_after: None,
        }
    }
}

impl DictionaryFetcher for FakeFetcher {
    fn fetch(&self, file: &RemoteFile, cancel: &CancelToken) -> Result<Vec<u8>, FetchError> {
        let url = &file.url;
        self.urls.borrow_mut().push(url.clone());
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        if self.cancel_after == Some(self.urls.borrow().len()) {
            cancel.cancel();
        }
        Ok(if url.ends_with(".aff") {
            TINY_AFF.into()
        } else if url.ends_with(".dic") {
            TINY_DIC.into()
        } else {
            b"license".to_vec()
        })
    }
}

#[test]
fn download_fetches_pinned_catalog_files_and_installs() {
    let dir = tempfile::tempdir().unwrap();
    let store = DictionaryStore::at(dir.path());
    let fetcher = FakeFetcher::ok();
    let dict = store
        .download(&tag("de"), &fetcher, &CancelToken::new())
        .unwrap();
    assert!(dict.check("welt"));
    let urls = catalog_entry(&tag("de")).unwrap().download_urls();
    assert_eq!(*fetcher.urls.borrow(), [urls.aff, urls.dic, urls.license]);
    assert!(store.is_installed(&tag("de")));
}

#[test]
fn download_rejects_bundled_and_unknown_languages_without_fetching() {
    let dir = tempfile::tempdir().unwrap();
    let store = DictionaryStore::at(dir.path());
    let fetcher = FakeFetcher::ok();
    let cancel = CancelToken::new();
    assert_eq!(
        store
            .download(&tag("en-GB"), &fetcher, &cancel)
            .unwrap_err()
            .code(),
        "spell.dictionary.bundled"
    );
    assert_eq!(
        store
            .download(&tag("xx"), &fetcher, &cancel)
            .unwrap_err()
            .code(),
        "spell.dictionary.notInCatalog"
    );
    assert!(fetcher.urls.borrow().is_empty());
}

#[test]
fn download_failures_and_cancellation_write_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = DictionaryStore::at(dir.path());

    let failing = FakeFetcher {
        fail: Some(FetchError::Failed("HTTP 404".into())),
        ..FakeFetcher::ok()
    };
    let err = store
        .download(&tag("fr"), &failing, &CancelToken::new())
        .unwrap_err();
    assert_eq!(err.code(), "spell.download.failed");

    // Cancelled before the first request.
    let cancel = CancelToken::new();
    cancel.cancel();
    let fetcher = FakeFetcher::ok();
    let err = store.download(&tag("fr"), &fetcher, &cancel).unwrap_err();
    assert_eq!(err.code(), "spell.download.cancelled");
    assert!(fetcher.urls.borrow().is_empty());

    // Cancelled while the last file arrives: nothing is committed.
    let late = FakeFetcher {
        cancel_after: Some(3),
        ..FakeFetcher::ok()
    };
    let err = store
        .download(&tag("fr"), &late, &CancelToken::new())
        .unwrap_err();
    assert_eq!(err.code(), "spell.download.cancelled");
    assert!(!store.is_installed(&tag("fr")));
    assert!(std::fs::read_dir(dir.path()).map_or(true, |mut d| d.next().is_none()));
}

#[test]
fn language_list_filters_and_reports_install_state() {
    let dir = tempfile::tempdir().unwrap();
    let store = DictionaryStore::at(dir.path());
    store.install(&tag("de-AT"), &tiny_files()).unwrap();
    let rows: Vec<_> = store
        .language_list("germ")
        .into_iter()
        .map(|r| (r.entry.tag().to_string(), r.installed))
        .collect();
    assert_eq!(
        rows,
        [
            ("de".to_owned(), false),
            ("de-AT".to_owned(), true),
            ("de-CH".to_owned(), false),
            ("nds".to_owned(), false),
        ]
    );
    let english: Vec<_> = store
        .language_list("EN-")
        .into_iter()
        .filter(|r| r.installed)
        .map(|r| r.entry.tag().to_string())
        .collect();
    assert_eq!(english, ["en-US", "en-GB"]);
    assert_eq!(store.language_list("").len(), sumi_spell::catalog().len());
}

#[test]
fn ignored_words_are_accepted_but_not_learned() {
    let dir = tempfile::tempdir().unwrap();
    let user = UserDictionary::empty(dir.path().join("user.dic"));
    let mut ignored = WordSet::default();
    ignored.insert("wrod");
    let checker = SpellChecker::new(en_us(), &user).ignoring(&ignored);
    assert!(checker.check("Wrod wrod", &[]).is_empty());
    assert_eq!(checker.check("wrods", &[]).len(), 1);
    assert_eq!(checker.actions("wrod"), SpellingActions::default());
    assert!(!user.path().exists());
}
