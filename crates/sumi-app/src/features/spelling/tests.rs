#![allow(clippy::unwrap_used)]

use super::menu::{SpellingAction, SpellingOp, items, native, popup};
use super::service::{self, SpellService};
use super::session::{ATTENTION_TIME, SpellSession, SpellState, store_setting};
use crate::commands::Run;
use crate::shell::state::AppState;
use crate::shell::window::SumiWindow;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{
    Bounds, Entity, EntityInputHandler as _, Focusable as _, Modifiers, MouseButton,
    TestAppContext, VisualTestContext, point,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sumi_document::{Selection, TextEdit};
use sumi_editor::{Editor, Mode};
use sumi_net::{HttpRequest, HttpResponse, NetError, Transport};
use sumi_spell::{DownloadFiles, FileDigest, LanguageTag, RemoteFile};

/// Canned HTTP responses; unknown URLs fail like a dead network.
#[derive(Default)]
struct Fake {
    routes: Mutex<HashMap<String, Vec<u8>>>,
    log: Mutex<Vec<String>>,
}

impl Fake {
    fn requests(&self) -> usize {
        self.log.lock().unwrap().len()
    }

    /// Serves the files of [`remote`].
    fn serve(&self) {
        let mut routes = self.routes.lock().unwrap();
        for (name, body) in [("aff", AFF), ("dic", DIC), ("license", LICENSE)] {
            routes.insert(url(name), body.as_bytes().to_vec());
        }
    }
}

impl Transport for Fake {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, NetError> {
        self.log.lock().unwrap().push(request.url.clone());
        let body = self
            .routes
            .lock()
            .unwrap()
            .get(&request.url)
            .cloned()
            .ok_or_else(|| NetError::Transport {
                url: request.url.clone(),
                message: "offline".into(),
            })?;
        Ok(HttpResponse {
            status: 200,
            content_length: Some(body.len() as u64),
            body: Box::new(Cursor::new(body)),
        })
    }
}

const AFF: &str = "SET UTF-8\n";
const DIC: &str = "3\ndie\nKatze\nschläft\n";
const LICENSE: &str = "test\n";
const GERMAN: &str =
    "Die Rechtschreibprüfung soll nur natürlichsprachlichen Text prüfen und keinen Code.";

fn url(name: &str) -> String {
    format!("https://example.org/de/{name}")
}

/// A small German dictionary instead of the one in the catalog.
fn remote(tag: &LanguageTag) -> Option<DownloadFiles> {
    let file = |name: &str, body: &str, sha256: &'static str| RemoteFile {
        url: url(name),
        digest: FileDigest {
            size: body.len() as u64,
            sha256,
        },
    };
    (tag.as_str() == "de").then(|| DownloadFiles {
        aff: file(
            "aff",
            AFF,
            "7f6d7c55043d4b09d0a4380720847457b7954048bf1dac70512593006bae8c37",
        ),
        dic: file(
            "dic",
            DIC,
            "0af01e73528da6135e36bd527656666c260b4f034bc5c1e98eb2a9a7ff37ccf1",
        ),
        license: file(
            "license",
            LICENSE,
            "f2ca1bb6c7e907d06dafe4687e579fce76b37e4e93b7605022da52e6ccc26fd2",
        ),
    })
}

fn de() -> LanguageTag {
    LanguageTag::parse("de").unwrap()
}

struct App<'a> {
    view: Entity<SumiWindow>,
    fake: Arc<Fake>,
    vcx: &'a mut VisualTestContext,
}

fn open<'a>(dir: &Path, text: &str, cx: &'a mut TestAppContext) -> App<'a> {
    let fake = Arc::new(Fake::default());
    let transport = fake.clone();
    cx.update(|cx| {
        gpui_kit::init(cx);
        rust_i18n::set_locale("en-US");
        cx.bind_keys(sumi_editor::bindings());
        cx.set_global(AppState::new(
            sumi_config::Preferences::default(),
            Some(sumi_config::AppDirs::at(dir)),
            sumi_theme::ThemeRegistry::builtin(),
            sumi_workspace::RecentItems::default(),
            sumi_config::Keymap::new(&std::collections::BTreeMap::new()),
            None,
        ));
        service::install(transport, cx);
    });
    let view_text = text.to_owned();
    let session = cx.update(|cx| {
        let s = cx.global_mut::<AppState>();
        let id = s.next_document_id();
        sumi_persist::Session::untitled(id, &s.prefs, sumi_document::EditSettings::default())
    });
    let (view, vcx) = cx.add_window_view(move |window, cx| SumiWindow::new(session, window, cx));
    let handle = vcx.update(|window, _| window.window_handle());
    let weak = view.downgrade();
    vcx.update(|window, cx| {
        cx.global_mut::<AppState>().windows.push((handle, weak));
        let focus = view.read(cx).editor_for_test().read(cx).focus_handle(cx);
        focus.focus(window, cx);
        view.update(cx, |v, cx| v.type_for_test(&view_text, cx));
    });
    let mut app = App { view, fake, vcx };
    app.settle();
    app
}

impl App<'_> {
    fn settle(&mut self) {
        // Detection, dictionary loading and the check follow each other.
        for _ in 0..4 {
            self.vcx.run_until_parked();
            self.vcx
                .executor()
                .advance_clock(Duration::from_millis(250));
        }
        self.vcx.run_until_parked();
    }

    fn editor(&mut self) -> Entity<Editor> {
        self.vcx
            .update(|_, cx| self.view.read(cx).editor_for_test())
    }

    fn session(&mut self) -> Entity<SpellSession> {
        self.vcx.update(|_, cx| {
            let ui = self.view.read(cx).spelling_for_test();
            ui.read(cx).session().unwrap().clone()
        })
    }

    fn state(&mut self) -> SpellState {
        let session = self.session();
        self.vcx.update(|_, cx| session.read(cx).state().clone())
    }

    fn service(&mut self) -> Entity<SpellService> {
        self.vcx.update(|_, cx| service::get(cx).unwrap())
    }

    fn marks(&mut self) -> Vec<String> {
        let editor = self.editor();
        self.vcx.update(|_, cx| {
            let marks = editor.read(cx).spelling_marks().iter();
            marks.map(|m| m.word.clone()).collect()
        })
    }

    fn text(&mut self) -> String {
        self.vcx.update(|_, cx| self.view.read(cx).editor_text(cx))
    }

    fn pref(&mut self) -> String {
        self.vcx
            .update(|_, cx| AppState::get(cx).prefs.editor.spell_check.clone())
    }

    fn caret(&mut self, at: usize) {
        let editor = self.editor();
        self.vcx.update(|_, cx| {
            editor.update(cx, |e, cx| e.select(Selection::caret(at), cx));
        });
        self.vcx.run_until_parked();
    }

    /// Labels and actions offered for the word at the caret.
    fn menu(&mut self) -> Vec<(String, Option<SpellingAction>, bool)> {
        let editor = self.editor();
        // Opening the menu looks the suggestions up.
        self.vcx.update(|window, cx| {
            // Each mode has its own menu.
            if editor.read(cx).mode() == Mode::Source {
                native(NativeMenu::new(), &editor, cx);
                return;
            }
            PopupMenu::build(window, cx, |menu, window, cx| {
                popup(menu, &editor, window, cx, |menu, _, _| menu)
            });
        });
        self.vcx.run_until_parked();
        self.vcx.update(|_, cx| {
            let (a, b) = items(editor.read(cx), cx);
            a.into_iter()
                .chain(b)
                .map(|i| (i.label, i.action, i.enabled))
                .collect()
        })
    }

    fn choose(&mut self, op: impl Fn(&SpellingOp) -> bool) {
        let action = self
            .menu()
            .into_iter()
            .filter_map(|(_, a, _)| a)
            .find(|a| op(&a.op))
            .unwrap();
        self.vcx.dispatch_action(action);
        self.settle();
    }

    fn use_test_dictionary(&mut self) {
        let service = self.service();
        self.vcx
            .update(|_, cx| service.update(cx, |s, _| s.set_remote_for_test(remote)));
    }

    fn run(&mut self, id: &'static str) {
        self.vcx.dispatch_action(Run(id));
        self.vcx.run_until_parked();
    }

    /// Chooses the panel row of `value`.
    fn pick(&mut self, value: &str) {
        let ui = self
            .vcx
            .update(|_, cx| self.view.read(cx).spelling_for_test());
        self.vcx.update(|_, cx| {
            let panel = ui.read(cx).panel().unwrap().clone();
            panel.update(cx, |p, cx| {
                let ix = p
                    .rows()
                    .iter()
                    .position(|r| r.setting.to_pref() == value)
                    .unwrap();
                p.choose(ix, cx);
            });
        });
        self.vcx.run_until_parked();
    }

    fn panel_open(&mut self) -> bool {
        self.vcx.update(|_, cx| {
            let ui = self.view.read(cx).spelling_for_test();
            ui.read(cx).panel().is_some()
        })
    }
}

#[gpui_kit::test]
fn suggestions_replace_as_one_undo_step(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "This sentense is wrong, `sentense` is not.", cx);
    assert_eq!(app.marks(), ["sentense"]);
    app.caret(7);
    let menu = app.menu();
    assert!(
        menu.iter().any(|(l, _, on)| l == "sentence" && *on),
        "{menu:?}"
    );
    let labels: Vec<_> = menu.iter().map(|(l, ..)| l.as_str()).collect();
    assert!(labels.ends_with(&["Learn Spelling", "Ignore Spelling"]));
    let before = app.text();
    app.choose(|op| matches!(op, SpellingOp::Correct(s) if s == "sentence"));
    assert_eq!(app.text(), before.replacen("sentense", "sentence", 1));
    assert!(app.marks().is_empty());
    let editor = app.editor();
    app.vcx
        .update(|window, cx| editor.update(cx, |e, cx| e.undo(window, cx)));
    assert_eq!(app.text(), before);
    // A correct word and code have no entries.
    app.caret(1);
    assert!(app.menu().is_empty());
    app.caret(28);
    assert!(app.menu().is_empty());
}

#[gpui_kit::test]
fn a_slow_search_does_not_hold_up_the_menu(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "This sentense is wrong.", cx);
    app.caret(7);
    let editor = app.editor();
    // Never let a menu see the search finish while it opens.
    app.vcx.executor().set_block_on_ticks(0..=0);
    let labels = |app: &mut App<'_>| {
        app.vcx.update(|_, cx| {
            let (found, _) = items(editor.read(cx), cx);
            found.into_iter().map(|i| i.label).collect::<Vec<_>>()
        })
    };
    app.vcx.update(|_, cx| {
        native(NativeMenu::new(), &editor, cx);
    });
    assert_eq!(labels(&mut app), ["Looking for suggestions..."]);
    app.vcx.run_until_parked();
    assert!(labels(&mut app).contains(&"sentence".to_owned()));
}

#[gpui_kit::test]
fn right_click_opens_the_menu_on_the_word(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "This sentense is wrong.", cx);
    let editor = app.editor();
    let at = app.vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
        editor.update(cx, |e, cx| {
            let b = e
                .bounds_for_range(8..8, Bounds::default(), window, cx)
                .unwrap();
            point(b.left(), b.center().y)
        })
    });
    app.vcx
        .simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    app.vcx
        .simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    app.vcx.run_until_parked();
    // The first entry is a suggestion.
    app.vcx.simulate_keystrokes("down enter");
    app.settle();
    let text = app.text();
    assert!(!text.contains("sentense"), "{text}");
    assert!(app.marks().is_empty());
}

#[gpui_kit::test]
fn read_only_documents_can_learn_but_not_replace(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "This sentense is wrong.", cx);
    app.caret(7);
    app.run("view.read_only");
    for (label, action, enabled) in app.menu() {
        let corrects = matches!(action.unwrap().op, SpellingOp::Correct(_));
        assert_eq!(enabled, !corrects, "{label}");
    }
}

#[gpui_kit::test]
fn learn_ignore_and_unlearn(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "The wrod and the helo word.", cx);
    assert_eq!(app.marks(), ["wrod", "helo"]);
    app.caret(5);
    app.choose(|op| *op == SpellingOp::Learn);
    assert_eq!(app.marks(), ["helo"]);
    let file = sumi_config::AppDirs::at(dir.path()).user_dictionary();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "wrod\n");
    app.caret(19);
    app.choose(|op| *op == SpellingOp::Ignore);
    assert!(app.marks().is_empty());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "wrod\n",
        "not stored"
    );
    app.caret(5);
    let labels: Vec<_> = app.menu().into_iter().map(|(l, ..)| l).collect();
    assert_eq!(labels, ["Unlearn Spelling"]);
    app.choose(|op| *op == SpellingOp::Unlearn);
    assert_eq!(app.marks(), ["wrod"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
}

#[gpui_kit::test]
fn an_unreadable_user_dictionary_is_never_overwritten(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = sumi_config::AppDirs::at(dir.path()).user_dictionary();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"ok\n\xff\xfe\n").unwrap();
    let mut app = open(dir.path(), "The wrod.", cx);
    app.caret(5);
    app.choose(|op| *op == SpellingOp::Learn);
    assert!(app.vcx.has_pending_prompt());
    app.vcx.simulate_prompt_answer("OK");
    app.settle();
    assert_eq!(app.marks(), ["wrod"]);
    assert_eq!(std::fs::read(&file).unwrap(), b"ok\n\xff\xfe\n");
}

#[gpui_kit::test]
fn the_preference_applies_live(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "The colour of the wrod.", cx);
    assert_eq!(app.marks(), ["colour", "wrod"]);
    app.vcx.update(|_, cx| store_setting("en-GB", cx));
    app.settle();
    assert_eq!(app.marks(), ["wrod"]);
    app.vcx.update(|_, cx| store_setting("disabled", cx));
    app.settle();
    assert_eq!((app.marks(), app.state()), (vec![], SpellState::Off));
    app.caret(20);
    assert!(app.menu().is_empty());
    // A language without a dictionary checks nothing and downloads nothing.
    app.vcx.update(|_, cx| store_setting("de", cx));
    app.settle();
    assert_eq!(
        (app.marks(), app.state()),
        (vec![], SpellState::Missing(de()))
    );
    app.vcx.update(|_, cx| store_setting("auto", cx));
    app.settle();
    assert_eq!(app.marks(), ["colour", "wrod"]);
    assert_eq!(app.fake.requests(), 0);
}

#[gpui_kit::test]
fn selecting_a_language_downloads_it_first(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "Katze Hund", cx);
    app.use_test_dictionary();
    app.fake.serve();
    app.run("edit.spell_check");
    app.pick("de");
    app.settle();
    assert_eq!(app.fake.requests(), 3);
    assert_eq!(app.pref(), "de");
    assert_eq!(app.state(), SpellState::On(de()));
    assert_eq!(app.marks(), ["Hund"]);
    let dirs = sumi_config::AppDirs::at(dir.path());
    assert!(dirs.dictionaries().join("de.dic").is_file());
    let left = std::fs::read_dir(dirs.temp().join("dictionaries")).unwrap();
    assert_eq!(left.count(), 0, "temporary files are removed");
    // Preferences lists it from now on.
    let listed = app
        .vcx
        .update(|_, cx| crate::features::preferences::installed_dictionaries(cx));
    assert!(listed.contains(&("de".to_owned(), "German".to_owned())));
}

#[gpui_kit::test]
fn a_failed_download_keeps_the_selection(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "The wrod.", cx);
    // The catalog's own files, with content of the right size that does not
    // match the digest.
    let files = sumi_spell::catalog_entry(&de())
        .unwrap()
        .download_files()
        .unwrap();
    let body = vec![b'x'; usize::try_from(files.aff.digest.size).unwrap()];
    app.fake.routes.lock().unwrap().insert(files.aff.url, body);
    app.run("edit.spell_check");
    app.pick("de");
    app.settle();
    let service = app.service();
    let failure = app.vcx.update(|_, cx| service.read(cx).failure().cloned());
    let (tag, reason) = failure.unwrap();
    assert_eq!(tag, de());
    assert!(reason.contains("verification"), "{reason}");
    assert_eq!(app.fake.requests(), 1, "stops at the first bad file");
    assert_eq!(app.pref(), "auto");
    assert_eq!(app.marks(), ["wrod"], "the old dictionary stays in use");
    assert!(app.panel_open(), "the panel shows the failure");
    app.vcx.update(|window, cx| window.draw(cx).clear(cx));
    // Offline.
    app.use_test_dictionary();
    app.pick("de");
    app.settle();
    let failure = app.vcx.update(|_, cx| service.read(cx).failure().cloned());
    assert!(failure.unwrap().1.contains("Could not connect"));
    assert!(!dir.path().join("dictionaries").join("de.aff").exists());
}

#[gpui_kit::test]
fn a_cancelled_download_installs_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "The wrod.", cx);
    app.use_test_dictionary();
    app.fake.serve();
    app.run("edit.spell_check");
    let service = app.service();
    app.vcx.update(|_, cx| {
        service.update(cx, |s, cx| {
            s.download(de(), service::AfterDownload::Select, cx);
            assert!(s.progress().is_some());
            s.cancel_download(cx);
            assert!(s.progress().is_none());
        });
    });
    app.settle();
    let (installed, failure) = app.vcx.update(|_, cx| {
        let s = service.read(cx);
        (s.is_installed(&de()), s.failure().cloned())
    });
    assert!(!installed);
    assert_eq!(failure, None, "cancelling is not a failure");
    assert_eq!(app.pref(), "auto");
}

#[gpui_kit::test]
fn detection_offers_a_missing_language_and_uses_it_once_installed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), GERMAN, cx);
    app.use_test_dictionary();
    app.fake.serve();
    let session = app.session();
    let suggested = app
        .vcx
        .update(|_, cx| session.read(cx).suggested().cloned());
    assert_eq!(suggested, Some(de()));
    assert_eq!(app.fake.requests(), 0, "detection never downloads");
    app.run("edit.spell_check");
    let ui = app
        .vcx
        .update(|_, cx| app.view.read(cx).spelling_for_test());
    app.vcx.update(|_, cx| {
        let panel = ui.read(cx).panel().unwrap().clone();
        panel.update(cx, |p, cx| p.download_offered(cx));
    });
    app.settle();
    assert_eq!(app.pref(), "auto", "the preference stays automatic");
    assert_eq!(app.state(), SpellState::On(de()));
    assert!(!app.marks().contains(&"Die".to_owned()));
    // Rewritten in English, it goes back.
    let editor = app.editor();
    app.vcx.update(|_, cx| {
        editor.update(cx, |e, cx| {
            let doc = e.document();
            let end = doc.text().chars().count();
            let text = "Spell checking only checks natural language text and never code or math.";
            let req = sumi_document::EditRequest {
                base_revision: doc.revision(),
                edits: vec![TextEdit::new(0..end, text)],
                selection_after: Selection::caret(0),
                origin: sumi_document::Origin::Typing,
                merge: None,
                replaces_document: false,
            };
            e.apply(req, cx).unwrap();
        });
    });
    app.settle();
    assert_eq!(
        app.state(),
        SpellState::On(LanguageTag::parse("en-US").unwrap())
    );
    assert!(app.marks().is_empty());
}

#[gpui_kit::test]
fn the_panel_filters_and_selects(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "The wrod.", cx);
    app.run("edit.spell_check");
    assert!(app.panel_open());
    app.vcx.update(|window, cx| window.draw(cx).clear(cx));
    // The filter box has the focus.
    app.vcx.simulate_input("kingdom");
    app.vcx.run_until_parked();
    let ui = app
        .vcx
        .update(|_, cx| app.view.read(cx).spelling_for_test());
    let labels = app.vcx.update(|_, cx| {
        let panel = ui.read(cx).panel().unwrap().read(cx);
        let rows = panel.rows().iter();
        rows.map(|r| (r.label.clone(), r.installed))
            .collect::<Vec<_>>()
    });
    assert_eq!(labels, [("English (United Kingdom)".to_owned(), true)]);
    app.vcx.simulate_keystrokes("enter");
    app.settle();
    assert_eq!(app.pref(), "en-GB");
    assert!(!app.panel_open());
    // The editor has the focus again.
    let editor = app.editor();
    assert!(
        app.vcx
            .update(|window, cx| { editor.read(cx).focus_handle(cx).is_focused(window) })
    );
    // Escape and the command itself close the panel.
    app.run("edit.spell_check");
    app.vcx.simulate_keystrokes("escape");
    app.vcx.run_until_parked();
    assert!(!app.panel_open());
    app.run("edit.spell_check");
    app.run("edit.spell_check");
    assert!(!app.panel_open());
    // It opens without a status bar and in Source Code Mode, too.
    app.run("view.status_bar");
    app.run("view.source_mode");
    app.run("edit.spell_check");
    app.vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(app.panel_open());
}

#[gpui_kit::test]
fn the_status_button_shows_a_change_for_a_while(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "The wrod.", cx);
    let session = app.session();
    let shown = |app: &mut App<'_>| app.vcx.update(|_, cx| session.read(cx).wants_attention());
    assert!(!shown(&mut app), "opening a document is not a change");
    app.vcx.update(|_, cx| store_setting("disabled", cx));
    app.vcx.run_until_parked();
    assert!(shown(&mut app));
    app.vcx.executor().advance_clock(ATTENTION_TIME);
    app.vcx.run_until_parked();
    assert!(!shown(&mut app));
}

#[gpui_kit::test]
fn source_mode_offers_the_same_commands(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "This sentense is wrong.", cx);
    app.run("view.source_mode");
    app.settle();
    let editor = app.editor();
    assert_eq!(app.vcx.update(|_, cx| editor.read(cx).mode()), Mode::Source);
    app.caret(7);
    assert_eq!(app.marks(), ["sentense"]);
    app.choose(|op| matches!(op, SpellingOp::Correct(s) if s == "sentence"));
    assert_eq!(app.text().trim_end(), "This sentence is wrong.");
}

#[gpui_kit::test]
fn ignored_words_apply_to_a_document_opened_later(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "The wrod.", cx);
    app.caret(5);
    app.choose(|op| *op == SpellingOp::Ignore);
    let session = app.vcx.update(|_, cx| {
        let s = cx.global_mut::<AppState>();
        let id = s.next_document_id();
        sumi_persist::Session::untitled(id, &s.prefs, sumi_document::EditSettings::default())
    });
    let view = app.view.clone();
    app.vcx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.replace_session(session, window, cx);
            v.type_for_test("A wrod and a helo.", cx);
        });
    });
    app.settle();
    assert_eq!(app.marks(), ["helo"], "the new editor is checked");
}

/// Suggestions that arrive after the menu opened rebuild it; the editing
/// entries below them must be added again.
#[gpui_kit::test]
fn late_suggestions_keep_the_editing_entries(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(dir.path(), "This sentense is wrong.", cx);
    app.settle();
    app.caret(7);
    let editor = app.editor();
    // Every wait times out at once, as for a slow dictionary.
    app.vcx.executor().set_block_on_ticks(0..=0);
    let built = Rc::new(Cell::new(0));
    let count = built.clone();
    let _menu = app.vcx.update(|window, cx| {
        PopupMenu::build(window, cx, |menu, window, cx| {
            popup(menu, &editor, window, cx, move |menu, _, _| {
                count.set(count.get() + 1);
                menu
            })
        })
    });
    assert_eq!(built.get(), 1);
    app.settle();
    assert_eq!(built.get(), 2, "rebuilt with the editing entries");
}
