//! Command registry (`docs/design/settings.md#commands-shortcuts-platform-mapping`):
//! command IDs, the menu tree and shortcuts. Menus, shortcuts and buttons
//! only dispatch command IDs; each command has one handler in the window
//! shell or the editor.

use gpui_kit::{Action, App, KeyBinding, Menu, MenuItem, SharedString};
use rust_i18n::t;
use std::path::PathBuf;
use sumi_config::{Keymap, SessionState, platform_accelerator};

/// Runs the application command with this ID.
#[derive(Clone, PartialEq, Eq, Debug, Action)]
#[action(namespace = sumi, no_json)]
pub struct Run(pub &'static str);

/// Opens a recent file.
#[derive(Clone, PartialEq, Eq, Debug, Action)]
#[action(namespace = sumi, no_json)]
pub struct OpenRecent(pub PathBuf);

/// Exports with the export profile of this ID (File → Export).
#[derive(Clone, PartialEq, Eq, Debug, Action)]
#[action(namespace = sumi, no_json)]
pub struct ExportWith(pub SharedString);

/// Switches the theme.
#[derive(Clone, PartialEq, Eq, Debug, Action)]
#[action(namespace = sumi, no_json)]
pub struct SetTheme(pub SharedString);

/// Commands implemented in this version, in menu order per menu. Only these
/// appear in menus and receive shortcuts (no placeholder entries).
const FILE: &[&str] = &[
    "file.new",
    "file.new_window",
    "file.open",
    "file.open_folder",
    "|recent",
    "file.quick_open",
    "-",
    "file.reload",
    "file.save",
    "file.save_as",
    "file.move_to",
    "file.save_all",
    "-",
    "file.properties",
    "file.open_location",
    "file.reveal_in_sidebar",
    "file.delete",
    "-",
    "file.import",
    "|export",
    "file.print",
    "-",
    "file.preferences",
    "-",
    "file.close",
];

/// Fixed entries at the bottom of File → Export, after the profiles.
const EXPORT_TAIL: &[&str] = &[
    "file.export_last",
    "file.export_last_overwrite",
    "file.export_settings",
];
/// First entry of File → Open Recent.
const REOPEN: &str = "file.reopen_closed";
const EDIT: &[&str] = &[
    "edit.undo",
    "edit.redo",
    "-",
    "edit.cut",
    "edit.copy",
    "edit.paste",
    "-",
    "edit.select_all",
    ">menu.selection:edit.select_block,edit.select_line,edit.select_style,edit.select_word",
    ">menu.delete_range:edit.delete_block,edit.delete_line,edit.delete_style,edit.delete_word",
    "-",
    ">menu.find_replace:edit.find,edit.find_next,edit.find_previous,edit.replace",
];
const PARAGRAPH: &[&str] = &[
    "paragraph.heading1",
    "paragraph.heading2",
    "paragraph.heading3",
    "paragraph.heading4",
    "paragraph.heading5",
    "paragraph.heading6",
    "-",
    "paragraph.paragraph",
    "-",
    "paragraph.promote",
    "paragraph.demote",
    "-",
    "paragraph.math_block",
    "paragraph.code_block",
    "-",
    "paragraph.quote",
    "-",
    "paragraph.ordered_list",
    "paragraph.unordered_list",
    "paragraph.task_list",
    ">menu.list_indent:paragraph.indent,paragraph.outdent",
    "-",
    "paragraph.insert_above",
    "paragraph.insert_below",
    "-",
    "paragraph.link_reference",
    "paragraph.footnote",
    "-",
    "paragraph.horizontal_rule",
    "paragraph.toc",
    "paragraph.front_matter",
];
const FORMAT: &[&str] = &[
    "format.bold",
    "format.italic",
    "format.underline",
    "format.code",
    "-",
    "format.strikethrough",
    "format.highlight",
    "format.superscript",
    "format.subscript",
    "-",
    "format.clear",
];
const VIEW: &[&str] = &[
    "view.toggle_sidebar",
    "view.outline",
    "view.articles",
    "view.file_tree",
    "view.search",
    "-",
    "view.switch_documents",
    "-",
    "view.source_mode",
    "view.read_only",
    "view.focus_mode",
    "view.typewriter_mode",
    "-",
    "view.status_bar",
    "view.toolbar",
    "view.word_count",
    "-",
    "view.fullscreen",
    "-",
    "view.actual_size",
    "view.zoom_in",
    "view.zoom_out",
    "-",
    "view.dev_tools",
];
const HELP: &[&str] = &[
    "help.whats_new",
    "-",
    "help.quick_start",
    "help.markdown_reference",
    "help.pandoc",
    "help.custom_themes",
    "help.images",
    "help.recovery",
    "-",
    "help.credits",
    "help.changelog",
    "-",
    "help.website",
    "help.repository",
    "help.feedback",
    "-",
    "help.check_updates",
    "help.welcome",
    "help.about",
];

/// The check mark of a mode command in the View menu.
fn checked(id: &str, session: SessionState) -> bool {
    match id {
        "view.source_mode" => session.source_mode,
        "view.read_only" => session.read_only,
        "view.focus_mode" => session.focus_mode,
        "view.typewriter_mode" => session.typewriter_mode,
        "view.status_bar" => session.status_bar,
        "view.toolbar" => session.toolbar,
        "view.word_count" => session.word_count,
        _ => false,
    }
}

/// Commands that change the text; Read-Only Mode disables them
/// (`docs/design/settings.md#read-only-unavailable-states`).
fn mutates(id: &str) -> bool {
    id.starts_with("paragraph.")
        || id.starts_with("format.")
        || id.starts_with("edit.delete_")
        || matches!(
            id,
            "edit.undo"
                | "edit.redo"
                | "edit.cut"
                | "edit.paste"
                | "edit.replace"
                | "file.move_to"
                | "file.delete"
        )
}

/// Whether a command has nothing to act on in this state.
fn unavailable(id: &str, session: SessionState) -> bool {
    match id {
        "file.move_to" | "file.open_location" | "file.reveal_in_sidebar" | "file.delete" => {
            !session.has_file
        }
        // The word count is hidden in Source Code Mode.
        "view.word_count" => session.source_mode,
        "view.dev_tools" => !session.inspector,
        _ => false,
    }
}

/// A menu entry for a command with its mode check mark and read-only state.
fn command_item(id: &str, action: Box<dyn Action>, session: SessionState) -> MenuItem {
    MenuItem::Action {
        name: label(id).into(),
        action,
        os_action: None,
        checked: checked(id, session),
        disabled: session.read_only && mutates(id) || unavailable(id, session),
    }
}

/// Editor commands that map to `sumi-editor` actions instead of [`Run`].
fn editor_action(id: &str) -> Option<Box<dyn Action>> {
    Some(match id {
        "edit.undo" => Box::new(sumi_editor::Undo),
        "edit.redo" | "edit.redo_alt" => Box::new(sumi_editor::Redo),
        "edit.cut" => Box::new(sumi_editor::Cut),
        "edit.copy" => Box::new(sumi_editor::Copy),
        "edit.paste" => Box::new(sumi_editor::Paste),
        "edit.select_all" => Box::new(sumi_editor::SelectAll),
        _ => return None,
    })
}

fn static_id(id: &str) -> Option<&'static str> {
    sumi_config::DEFAULT_BINDINGS
        .iter()
        .find(|b| b.command == id)
        .map(|b| b.command)
}

fn action_for(id: &str) -> Option<Box<dyn Action>> {
    editor_action(id).or_else(|| static_id(id).map(|s| Box::new(Run(s)) as Box<dyn Action>))
}

fn implemented() -> impl Iterator<Item = &'static str> {
    [FILE, EDIT, PARAGRAPH, FORMAT, VIEW, HELP]
        .into_iter()
        .flat_map(|m| m.iter().copied())
        .flat_map(|e| {
            let list: Vec<&'static str> = match e.strip_prefix('>') {
                Some(rest) => rest
                    .split_once(':')
                    .map(|(_, ids)| ids.split(',').collect())
                    .unwrap_or_default(),
                None => vec![e],
            };
            list
        })
        .filter(|e| !e.starts_with('-') && !e.starts_with('|'))
        .chain(EXPORT_TAIL.iter().copied())
        .chain([REOPEN, "edit.redo_alt"])
}

/// Whether this version has the command.
pub fn is_implemented(id: &str) -> bool {
    implemented().any(|c| c == id)
}

/// Converts a `Primary+Shift+N` accelerator to a GPUI keystroke.
pub fn keystroke(accel: &str) -> Option<String> {
    if accel.is_empty() {
        return None;
    }
    let mac = cfg!(target_os = "macos");
    let platform = platform_accelerator(accel, mac);
    let parts: Vec<&str> = platform.split('+').collect();
    let (key, mods) = parts.split_last()?;
    let mut out: Vec<String> = mods
        .iter()
        .map(|m| match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "ctrl".to_owned(),
            "cmd" | "command" => "cmd".to_owned(),
            "alt" | "option" => "alt".to_owned(),
            "shift" => "shift".to_owned(),
            other => other.to_owned(),
        })
        .collect();
    let key = match *key {
        "" => "+".to_owned(),
        k => k.to_ascii_lowercase(),
    };
    out.push(key);
    Some(out.join("-"))
}

/// Key bindings for the implemented commands, honoring `keyBinding`
/// overrides from the advanced configuration.
pub fn bindings(keymap: &Keymap, cx: &App) -> Vec<KeyBinding> {
    let mut out = Vec::new();
    for id in implemented() {
        let Some(accel) = keymap.accelerator(id) else {
            continue;
        };
        let Some(keys) = keystroke(accel) else {
            continue;
        };
        let Some(action) = action_for(id) else {
            continue;
        };
        let context = editor_action(id).is_some().then(|| {
            std::rc::Rc::new(
                gpui_kit::KeyBindingContextPredicate::parse(sumi_editor::CONTEXT)
                    .unwrap_or_else(|_| unreachable_predicate()),
            )
        });
        if let Ok(b) = KeyBinding::load(&keys, action, context, false, None, cx) {
            out.push(b);
        }
    }
    out
}

fn unreachable_predicate() -> gpui_kit::KeyBindingContextPredicate {
    gpui_kit::KeyBindingContextPredicate::Identifier(sumi_editor::CONTEXT.into())
}

/// The menu text of a command.
pub fn label(id: &str) -> String {
    t!(format!("cmd.{id}")).to_string()
}

/// Strips `&` mnemonic markers (the drawn menu bar shows plain labels).
fn plain(label: &str) -> String {
    label.replace('&', "")
}

/// File → Export: one entry per export profile, then the fixed entries
/// (`docs/design/settings.md#menu-structure`).
fn export_menu(profiles: &[(String, String)], session: SessionState) -> MenuItem {
    let mut sub: Vec<MenuItem> = profiles
        .iter()
        .map(|(id, name)| MenuItem::action(name.clone(), ExportWith(id.clone().into())))
        .collect();
    sub.push(MenuItem::separator());
    sub.extend(
        EXPORT_TAIL
            .iter()
            .filter_map(|id| action_for(id).map(|a| command_item(id, a, session))),
    );
    MenuItem::submenu(Menu {
        name: plain(&t!("menu.export")).into(),
        items: sub,
        disabled: false,
    })
}

fn items(
    spec: &[&str],
    recent: &[PathBuf],
    export: &[(String, String)],
    session: SessionState,
) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for e in spec {
        if *e == "-" {
            out.push(MenuItem::separator());
        } else if *e == "|export" {
            out.push(export_menu(export, session));
        } else if *e == "|recent" {
            let mut sub: Vec<MenuItem> = action_for(REOPEN)
                .map(|a| command_item(REOPEN, a, session))
                .into_iter()
                .collect();
            sub.push(MenuItem::separator());
            sub.extend(
                recent
                    .iter()
                    .map(|p| MenuItem::action(p.display().to_string(), OpenRecent(p.clone()))),
            );
            if !recent.is_empty() {
                sub.push(MenuItem::separator());
            }
            sub.push(MenuItem::action(
                plain(&t!("menu.clear_recent")),
                Run("file.clear_recent"),
            ));
            out.push(MenuItem::submenu(Menu {
                name: plain(&t!("menu.open_recent")).into(),
                items: sub,
                disabled: false,
            }));
        } else if let Some(rest) = e.strip_prefix('>') {
            let Some((name, ids)) = rest.split_once(':') else {
                continue;
            };
            let sub = ids
                .split(',')
                .filter_map(|id| action_for(id).map(|a| command_item(id, a, session)))
                .collect();
            out.push(MenuItem::submenu(Menu {
                name: plain(&t!(name)).into(),
                items: sub,
                disabled: false,
            }));
        } else if let Some(a) = action_for(e) {
            out.push(command_item(e, a, session));
        }
    }
    out
}

/// The application menu tree; `export` lists the export profiles as
/// `(id, display name)`, `session` is the state of the active window (View
/// menu check marks, commands disabled by Read-Only Mode).
pub fn menus(
    recent: &[PathBuf],
    themes: &[(String, String)],
    current_theme: &str,
    export: &[(String, String)],
    session: SessionState,
) -> Vec<Menu> {
    let menu = |key: &str, spec: &[&str]| Menu {
        name: plain(&t!(key)).into(),
        items: items(spec, recent, export, session),
        disabled: false,
    };
    let theme_items = themes
        .iter()
        .map(|(id, name)| MenuItem::Action {
            name: name.clone().into(),
            action: Box::new(SetTheme(id.clone().into())),
            os_action: None,
            checked: id == current_theme,
            disabled: false,
        })
        .collect();
    vec![
        menu("menu.file", FILE),
        menu("menu.edit", EDIT),
        menu("menu.paragraph", PARAGRAPH),
        menu("menu.format", FORMAT),
        menu("menu.view", VIEW),
        Menu {
            name: plain(&t!("menu.themes")).into(),
            items: theme_items,
            disabled: false,
        },
        menu("menu.help", HELP),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accelerators_convert_to_keystrokes() {
        let primary = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        assert_eq!(
            keystroke("Primary+Shift+N").as_deref(),
            Some(format!("{primary}-shift-n").as_str())
        );
        assert_eq!(keystroke("F3").as_deref(), Some("f3"));
        assert_eq!(keystroke("Alt+Up").as_deref(), Some("alt-up"));
        assert_eq!(keystroke(""), None);
    }

    #[test]
    fn view_menu_shows_mode_check_marks_and_read_only_disables_edits() {
        let session = SessionState {
            read_only: true,
            focus_mode: true,
            ..SessionState::default()
        };
        let find = |items: &[MenuItem], want: &str| -> Option<(bool, bool)> {
            items.iter().find_map(|i| match i {
                MenuItem::Action {
                    name,
                    checked,
                    disabled,
                    ..
                } if name.as_ref() == label(want) => Some((*checked, *disabled)),
                _ => None,
            })
        };
        let view = items(VIEW, &[], &[], session);
        assert_eq!(find(&view, "view.read_only"), Some((true, false)));
        assert_eq!(find(&view, "view.focus_mode"), Some((true, false)));
        assert_eq!(find(&view, "view.typewriter_mode"), Some((false, false)));
        assert_eq!(find(&view, "view.zoom_in"), Some((false, false)));
        let format = items(FORMAT, &[], &[], session);
        assert_eq!(find(&format, "format.bold"), Some((false, true)));
        let edit = items(EDIT, &[], &[], session);
        assert_eq!(find(&edit, "edit.copy"), Some((false, false)), "copy stays");
        assert_eq!(find(&edit, "edit.paste"), Some((false, true)));
        // The document's file: nothing to act on while untitled, and locked
        // in Read-Only Mode.
        let file = |session| items(FILE, &[], &[], session);
        let untitled = file(SessionState::default());
        assert_eq!(find(&untitled, "file.delete"), Some((false, true)));
        assert_eq!(find(&untitled, "file.save_all"), Some((false, false)));
        let saved = SessionState {
            has_file: true,
            ..SessionState::default()
        };
        assert_eq!(find(&file(saved), "file.delete"), Some((false, false)));
        let locked = SessionState {
            read_only: true,
            ..saved
        };
        assert_eq!(find(&file(locked), "file.move_to"), Some((false, true)));
        assert_eq!(
            find(&file(locked), "file.open_location"),
            Some((false, false))
        );
        assert_eq!(find(&view, "view.dev_tools"), Some((false, true)));
        let unlocked = items(FORMAT, &[], &[], SessionState::default());
        assert_eq!(find(&unlocked, "format.bold"), Some((false, false)));
    }

    #[test]
    fn every_implemented_command_has_an_id_and_label() {
        for id in implemented() {
            assert!(action_for(id).is_some(), "{id}");
            // The alternative Redo shortcut is not a menu entry.
            assert!(
                id == "edit.redo_alt" || !label(id).starts_with("cmd."),
                "{id} has no label"
            );
        }
    }
}

#[cfg(test)]
mod gpui_tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn every_default_shortcut_loads(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let keymap = Keymap::new(&std::collections::BTreeMap::new());
            let loaded = bindings(&keymap, cx);
            let expected = implemented()
                .filter(|id| keymap.accelerator(id).is_some_and(|a| !a.is_empty()))
                .count();
            let missing: Vec<_> = implemented()
                .filter(|id| {
                    keymap.accelerator(id).and_then(keystroke).is_some_and(|k| {
                        KeyBinding::load(&k, Box::new(Run("x")), None, false, None, cx).is_err()
                    })
                })
                .collect();
            assert!(missing.is_empty(), "{missing:?}");
            assert_eq!(loaded.len(), expected);
        });
    }
}
