//! Spelling items of the editing-area context menu
//! (`docs/design/settings.md#spell-checking-dictionaries`). Both editing
//! surfaces dispatch the same [`SpellingAction`].

use super::service;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::*;
use rust_i18n::t;
use std::rc::Rc;
use std::time::Duration;
use sumi_editor::{Editor, Mode, SpellConfig, SpellTarget};

/// Most suggestions shown.
const MAX_SUGGESTIONS: usize = 5;
/// How long opening a menu may wait for suggestions.
const POPUP_WAIT: Duration = Duration::from_millis(30);
const NATIVE_WAIT: Duration = Duration::from_millis(150);

/// What to do with a word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpellingOp {
    /// Replace it (one undo step).
    Correct(SharedString),
    /// Add it to the user dictionary.
    Learn,
    /// Accept it until Sumi quits.
    Ignore,
    /// Remove it from the user dictionary.
    Unlearn,
}

/// Applies a spelling command to the word the menu was opened on.
#[derive(Clone, PartialEq, Eq, Debug, Action)]
#[action(namespace = sumi, no_json)]
pub struct SpellingAction {
    /// Command.
    pub op: SpellingOp,
    /// Word, valid for the document revision it was taken from.
    pub target: SpellTarget,
}

/// One menu entry.
#[derive(Debug, Clone, PartialEq)]
pub struct SpellingItem {
    /// Label.
    pub label: String,
    /// Command; `None` for the "No suggestions" note.
    pub action: Option<SpellingAction>,
    /// Whether it can be chosen.
    pub enabled: bool,
}

/// The word at the caret when it is misspelled.
fn misspelled(editor: &Editor, cx: &App) -> Option<(SpellConfig, SpellTarget)> {
    let config = editor.spelling()?;
    let target = editor.spell_target(cx)?;
    let word = &target.mark.word;
    (!config.user.contains(word) && !config.checker().is_correct(word))
        .then(|| (config.clone(), target))
}

/// Looks up suggestions for the word at the caret, waiting at most `wait`:
/// some dictionaries need up to a second for a word. The task that is
/// returned ends when a longer search has finished and [`items`] has its
/// result.
fn look_up(editor: &Entity<Editor>, wait: Duration, cx: &mut App) -> Option<Task<()>> {
    let service = service::get(cx)?;
    let (config, target) = misspelled(editor.read(cx), cx)?;
    let tag = config.dictionary.tag().clone();
    let word = target.mark.word;
    if service.read(cx).suggestions(&tag, &word).is_some() {
        return None;
    }
    let search = {
        let word = word.clone();
        cx.background_executor()
            .spawn(async move { config.checker().suggestions(&word) })
    };
    match cx.foreground_executor().block_with_timeout(wait, search) {
        Ok(found) => {
            service.update(cx, |s, _| s.set_suggestions(tag, word, found));
            None
        }
        Err(search) => Some(cx.spawn(async move |cx| {
            let found = search.await;
            cx.update(|cx| service.update(cx, |s, _| s.set_suggestions(tag, word, found)));
        })),
    }
}

/// The entries for the word at the caret of `editor`: suggestions, then
/// Learn and Ignore, or Unlearn for a learned word. Empty for any other word.
pub fn items(editor: &Editor, cx: &App) -> (Vec<SpellingItem>, Vec<SpellingItem>) {
    let item = |label: String, op: SpellingOp, target: &SpellTarget, enabled: bool| SpellingItem {
        label,
        action: Some(SpellingAction {
            op,
            target: target.clone(),
        }),
        enabled,
    };
    let note = |label: String| SpellingItem {
        label,
        action: None,
        enabled: false,
    };
    let Some((config, target)) = misspelled(editor, cx) else {
        let learned = editor.spelling().and_then(|config| {
            let target = editor.spell_target(cx)?;
            config.user.contains(&target.mark.word).then_some(target)
        });
        let unlearn = learned.map(|target| {
            item(
                t!("spell.unlearn").to_string(),
                SpellingOp::Unlearn,
                &target,
                true,
            )
        });
        return (Vec::new(), unlearn.into_iter().collect());
    };
    let editable = !editor.document().is_read_only();
    let found = service::get(cx).and_then(|s| {
        s.read(cx)
            .suggestions(config.dictionary.tag(), &target.mark.word)
            .map(<[String]>::to_vec)
    });
    let suggestions = match found {
        None => vec![note(t!("spell.searching").to_string())],
        Some(found) if found.is_empty() => vec![note(t!("spell.no_suggestions").to_string())],
        Some(found) => found
            .into_iter()
            .take(MAX_SUGGESTIONS)
            .map(|s| item(s.clone(), SpellingOp::Correct(s.into()), &target, editable))
            .collect(),
    };
    let words = vec![
        item(
            t!("spell.learn").to_string(),
            SpellingOp::Learn,
            &target,
            true,
        ),
        item(
            t!("spell.ignore").to_string(),
            SpellingOp::Ignore,
            &target,
            true,
        ),
    ];
    (suggestions, words)
}

fn fill(mut menu: PopupMenu, editor: &Editor, cx: &App) -> PopupMenu {
    let (suggestions, words) = items(editor, cx);
    let entry = |i: SpellingItem| {
        let mut out = PopupMenuItem::new(i.label).disabled(!i.enabled);
        if let Some(action) = i.action {
            out = out.action(Box::new(action));
        }
        out
    };
    let split = !suggestions.is_empty();
    for i in suggestions {
        menu = menu.item(entry(i));
    }
    if split {
        menu = menu.separator();
    }
    let any = !words.is_empty();
    for i in words {
        menu = menu.item(entry(i));
    }
    // What follows are the editing entries.
    if any { menu.separator() } else { menu }
}

/// The Live Preview context menu. Suggestions that take longer replace
/// their placeholder when they are found. `rest` adds the editing entries
/// below the spelling items, again after every rebuild.
pub fn popup(
    menu: PopupMenu,
    editor: &Entity<Editor>,
    window: &mut Window,
    cx: &mut Context<'_, PopupMenu>,
    rest: impl Fn(PopupMenu, &mut Window, &mut Context<'_, PopupMenu>) -> PopupMenu + 'static,
) -> PopupMenu {
    if editor.read(cx).mode() == Mode::Source {
        // The code editor has its own menu (see [`native`]).
        return menu;
    }
    let menu = menu.action_context(editor.read(cx).focus_handle(cx));
    let rest = Rc::new(rest);
    if let Some(search) = look_up(editor, POPUP_WAIT, cx) {
        let editor = editor.downgrade();
        let rest = rest.clone();
        cx.spawn_in(window, async move |menu, cx| {
            search.await;
            menu.update_in(cx, |menu, window, cx| {
                if let Some(editor) = editor.upgrade() {
                    menu.rebuild(window, cx, |menu, window, cx| {
                        rest(fill(menu, editor.read(cx), cx), window, cx)
                    });
                }
            })
            .ok();
        })
        .detach();
    }
    rest(fill(menu, editor.read(cx), cx), window, cx)
}

/// Adds the entries to the Source Code Mode context menu. The system draws
/// it, so it cannot change once open: a longer search is there the next time.
pub fn native(mut menu: NativeMenu, editor: &Entity<Editor>, cx: &mut App) -> NativeMenu {
    if let Some(search) = look_up(editor, NATIVE_WAIT, cx) {
        search.detach();
    }
    let (suggestions, words) = items(editor.read(cx), cx);
    if words.is_empty() {
        return menu;
    }
    let split = !suggestions.is_empty();
    let add = |menu: NativeMenu, i: SpellingItem| {
        let action: Box<dyn Action> = match i.action {
            Some(a) => Box::new(a),
            None => Box::new(NoAction),
        };
        menu.menu_with_disabled(i.label, !i.enabled, action)
    };
    menu = suggestions.into_iter().fold(menu, add);
    if split {
        menu = menu.separator();
    }
    words.into_iter().fold(menu, add).separator()
}

/// Runs a chosen entry. A target from an older revision does nothing.
pub fn run(action: &SpellingAction, editor: &Entity<Editor>, window: &mut Window, cx: &mut App) {
    let word = &action.target.mark.word;
    let learned = match &action.op {
        SpellingOp::Correct(with) => {
            editor.update(cx, |e, cx| {
                e.correct_spelling(&action.target, with, window, cx)
            });
            return;
        }
        SpellingOp::Ignore => {
            if let Some(service) = service::get(cx) {
                service.update(cx, |s, cx| s.ignore(word, cx));
            }
            return;
        }
        SpellingOp::Learn => true,
        SpellingOp::Unlearn => false,
    };
    let Some(service) = service::get(cx) else {
        return;
    };
    if let Err(detail) = service.update(cx, |s, cx| s.set_learned(word, learned, cx)) {
        let ok = t!("dialog.ok").to_string();
        drop(window.prompt(
            PromptLevel::Warning,
            &t!("spell.user_failed"),
            Some(&detail),
            &[ok.as_str()],
            cx,
        ));
    }
}
