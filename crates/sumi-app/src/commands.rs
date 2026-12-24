//! Command registry (`docs/design/settings.md#commands-shortcuts-platform-mapping`):
//! command IDs, the menu tree and shortcuts. Menus, shortcuts and buttons
//! only dispatch command IDs; each command has one handler in the window
//! shell or the editor.

use gpui_kit::{Action, App, KeyBinding, Menu, MenuItem, SharedString};
use rust_i18n::t;
use std::path::PathBuf;
use sumi_config::{Keymap, SessionState, platform_accelerator};
use sumi_text::LineEnding;

/// What check marks and enabling conditions of the menus depend on, for the
/// active window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct MenuState {
    /// Read-Only, Focus, Typewriter and Source Code Mode.
    pub session: SessionState,
    /// Line endings of the document (`None` when mixed).
    pub line_ending: Option<LineEnding>,
    /// "Insert Final Newline on Save".
    pub final_newline: bool,
    /// The caret is in a table.
    pub table: bool,
    /// The caret is in a code block.
    pub code: bool,
    /// The caret is at an image.
    pub image: bool,
}

impl From<SessionState> for MenuState {
    fn from(session: SessionState) -> Self {
        Self {
            session,
            ..Self::default()
        }
    }
}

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
    "edit.copy_image",
    "edit.copy_plain",
    "edit.copy_markdown",
    "edit.copy_html",
    "edit.copy_without_style",
    "edit.paste_plain",
    "-",
    "edit.select_all",
    ">menu.selection:edit.select_block,edit.select_line,edit.select_style,edit.select_word",
    ">menu.jump:edit.jump_top,edit.jump_selection,edit.jump_bottom,edit.jump_line_start,edit.jump_line_end,-,edit.extend_top,edit.extend_bottom,edit.extend_line_start,edit.extend_line_end",
    "-",
    "edit.delete",
    ">menu.delete_range:edit.delete_block,edit.delete_line,edit.delete_style,edit.delete_word",
    "-",
    ">menu.math_tools:edit.refresh_math",
    ">menu.line_endings:edit.line_ending_crlf,edit.line_ending_lf,-,edit.final_newline",
    "edit.spell_check",
    "-",
    ">menu.find_replace:edit.find,edit.find_next,edit.find_previous,edit.replace",
    "-",
    "edit.emoji",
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
    "|table",
    "-",
    "paragraph.math_block",
    "paragraph.code_block",
    "|code_tools",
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
/// Paragraph → Table and the context menu of a table.
pub const TABLE: &[&str] = &[
    "table.insert",
    "-",
    "table.row_above",
    "table.row_below",
    "table.column_left",
    "table.column_right",
    "-",
    "table.move_row_up",
    "table.move_row_down",
    "table.move_column_left",
    "table.move_column_right",
    "-",
    "table.delete_row",
    "table.delete_column",
    "-",
    "table.copy",
    "table.prettify",
    "-",
    "table.delete",
];
/// Paragraph → Code Tools and the context menu of a code block.
pub const CODE_TOOLS: &[&str] = &[
    "code.copy",
    "-",
    "code.auto_indent_selected",
    "code.auto_indent_all",
];
const FORMAT: &[&str] = &[
    "format.bold",
    "format.italic",
    "format.underline",
    "format.code",
    "-",
    "format.inline_math",
    "format.strikethrough",
    "format.highlight",
    "format.superscript",
    "format.subscript",
    "format.comment",
    "-",
    "format.link",
    "-",
    ">menu.image:format.insert_image",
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

/// The check mark of a mode or document format command.
fn checked(id: &str, state: MenuState) -> bool {
    let session = state.session;
    match id {
        "edit.line_ending_crlf" => state.line_ending == Some(LineEnding::Crlf),
        "edit.line_ending_lf" => state.line_ending == Some(LineEnding::Lf),
        "edit.final_newline" => state.final_newline,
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
        || (id.starts_with("table.") && id != "table.copy")
        || id.starts_with("code.auto_")
        || matches!(
            id,
            "edit.undo"
                | "edit.redo"
                | "edit.cut"
                | "edit.paste"
                | "edit.replace"
                | "edit.paste_plain"
                | "edit.delete"
                | "edit.line_ending_crlf"
                | "edit.line_ending_lf"
                | "edit.final_newline"
                | "edit.emoji"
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

/// Whether a command cannot run in this state.
pub fn disabled(id: &str, state: MenuState) -> bool {
    let live_only = id.starts_with("table.")
        || id.starts_with("code.")
        || id.starts_with("format.")
        || id.starts_with("paragraph.")
        || matches!(id, "edit.copy_image" | "edit.refresh_math");
    (state.session.read_only && mutates(id))
        || unavailable(id, state.session)
        || (state.session.source_mode && live_only)
        || match id {
            "table.insert" => false,
            "edit.copy_image" => !state.image,
            _ if id.starts_with("table.") => !state.table,
            _ if id.starts_with("code.") => !state.code,
            _ => false,
        }
}

/// GPUI opens the system Emoji panel on macOS only; elsewhere the entry is
/// left out (Windows opens its panel with Win+. in any text field).
fn available(id: &str) -> bool {
    id != "edit.emoji" || cfg!(target_os = "macos")
}

/// A menu entry for a command with its mode check mark and read-only state.
fn command_item(id: &str, action: Box<dyn Action>, state: MenuState) -> MenuItem {
    MenuItem::Action {
        name: label(id).into(),
        action,
        os_action: None,
        checked: checked(id, state),
        disabled: disabled(id, state),
    }
}

/// Editor commands that map to `sumi-editor` actions instead of [`Run`].
pub fn editor_action(id: &str) -> Option<Box<dyn Action>> {
    Some(match id {
        "edit.undo" => Box::new(sumi_editor::Undo),
        "edit.redo" | "edit.redo_alt" => Box::new(sumi_editor::Redo),
        "edit.cut" => Box::new(sumi_editor::Cut),
        "edit.copy" => Box::new(sumi_editor::Copy),
        "edit.paste" => Box::new(sumi_editor::Paste),
        "edit.select_all" => Box::new(sumi_editor::SelectAll),
        "edit.delete" => Box::new(sumi_editor::Delete),
        "edit.jump_top" => Box::new(sumi_editor::MoveDocStart),
        "edit.jump_bottom" => Box::new(sumi_editor::MoveDocEnd),
        "edit.jump_line_start" => Box::new(sumi_editor::MoveLineStart),
        "edit.jump_line_end" => Box::new(sumi_editor::MoveLineEnd),
        "edit.extend_top" => Box::new(sumi_editor::SelectDocStart),
        "edit.extend_bottom" => Box::new(sumi_editor::SelectDocEnd),
        "edit.extend_line_start" => Box::new(sumi_editor::SelectLineStart),
        "edit.extend_line_end" => Box::new(sumi_editor::SelectLineEnd),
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
    [FILE, EDIT, PARAGRAPH, TABLE, CODE_TOOLS, FORMAT, VIEW, HELP]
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
        .filter(|e| !e.starts_with('-') && !e.starts_with('|') && available(e))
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
        let context = context_for(id).map(|context| {
            std::rc::Rc::new(
                gpui_kit::KeyBindingContextPredicate::parse(&context)
                    .unwrap_or_else(|_| unreachable_predicate()),
            )
        });
        if let Ok(b) = KeyBinding::load(&keys, action, context, false, None, cx) {
            out.push(b);
        }
    }
    out
}

/// Where the shortcut of a command works: `None` in the whole window. Keys
/// with a meaning in text fields stay with the fields outside the editor.
fn context_for(id: &str) -> Option<String> {
    if editor_action(id).is_some() || id.starts_with("table.") || id.starts_with("code.") {
        return Some(sumi_editor::CONTEXT.to_owned());
    }
    (id.starts_with("edit.copy_") || matches!(id, "edit.paste_plain" | "edit.jump_selection")).then(
        || {
            format!(
                "{} || {}",
                sumi_editor::CONTEXT,
                sumi_editor::SOURCE_CONTEXT
            )
        },
    )
}

fn unreachable_predicate() -> gpui_kit::KeyBindingContextPredicate {
    gpui_kit::KeyBindingContextPredicate::Identifier(sumi_editor::CONTEXT.into())
}

/// The menu text of a command.
pub fn label(id: &str) -> String {
    t!(format!("cmd.{id}")).to_string()
}

/// Strips `&` mnemonic markers (the drawn menu bar shows plain labels).
pub fn plain(label: &str) -> String {
    label.replace('&', "")
}

/// File → Export: one entry per export profile, then the fixed entries
/// (`docs/design/settings.md#menu-structure`).
fn export_menu(profiles: &[(String, String)], state: MenuState) -> MenuItem {
    let mut sub: Vec<MenuItem> = profiles
        .iter()
        .map(|(id, name)| MenuItem::action(name.clone(), ExportWith(id.clone().into())))
        .collect();
    sub.push(MenuItem::separator());
    sub.extend(
        EXPORT_TAIL
            .iter()
            .filter_map(|id| action_for(id).map(|a| command_item(id, a, state))),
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
    state: MenuState,
) -> Vec<MenuItem> {
    let mut out = Vec::new();
    for e in spec {
        if *e == "-" {
            out.push(MenuItem::separator());
        } else if *e == "|export" {
            out.push(export_menu(export, state));
        } else if *e == "|table" {
            out.push(submenu("menu.table", TABLE.iter().copied(), state));
        } else if *e == "|code_tools" {
            out.push(submenu(
                "menu.code_tools",
                CODE_TOOLS.iter().copied(),
                state,
            ));
        } else if *e == "|recent" {
            let mut sub: Vec<MenuItem> = action_for(REOPEN)
                .map(|a| command_item(REOPEN, a, state))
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
            out.push(submenu(name, ids.split(','), state));
        } else if let Some(a) = action_for(e).filter(|_| available(e)) {
            out.push(command_item(e, a, state));
        }
    }
    while matches!(out.last(), Some(MenuItem::Separator)) {
        out.pop();
    }
    out
}

fn submenu<'a>(name: &str, ids: impl Iterator<Item = &'a str>, state: MenuState) -> MenuItem {
    MenuItem::submenu(Menu {
        name: plain(&t!(name)).into(),
        items: ids
            .filter_map(|id| {
                if id == "-" {
                    return Some(MenuItem::separator());
                }
                action_for(id).map(|a| command_item(id, a, state))
            })
            .collect(),
        disabled: false,
    })
}

/// The application menu tree; `export` lists the export profiles as
/// `(id, display name)`, `state` describes the active window (check marks and
/// disabled commands).
pub fn menus(
    recent: &[PathBuf],
    themes: &[(String, String)],
    current_theme: &str,
    export: &[(String, String)],
    state: MenuState,
) -> Vec<Menu> {
    let menu = |key: &str, spec: &[&str]| Menu {
        name: plain(&t!(key)).into(),
        items: items(spec, recent, export, state),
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
        let view = items(VIEW, &[], &[], session.into());
        assert_eq!(find(&view, "view.read_only"), Some((true, false)));
        assert_eq!(find(&view, "view.focus_mode"), Some((true, false)));
        assert_eq!(find(&view, "view.typewriter_mode"), Some((false, false)));
        assert_eq!(find(&view, "view.zoom_in"), Some((false, false)));
        let format = items(FORMAT, &[], &[], session.into());
        assert_eq!(find(&format, "format.bold"), Some((false, true)));
        let edit = items(EDIT, &[], &[], session.into());
        assert_eq!(find(&edit, "edit.copy"), Some((false, false)), "copy stays");
        assert_eq!(find(&edit, "edit.paste"), Some((false, true)));
        // The document's file: nothing to act on while untitled, and locked
        // in Read-Only Mode.
        let file = |session: SessionState| items(FILE, &[], &[], session.into());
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
        let unlocked = items(FORMAT, &[], &[], SessionState::default().into());
        assert_eq!(find(&unlocked, "format.bold"), Some((false, false)));
    }

    #[test]
    fn table_and_code_commands_need_their_block() {
        let state = MenuState {
            table: true,
            ..MenuState::default()
        };
        assert!(!disabled("table.delete_row", state));
        assert!(disabled("code.copy", state));
        assert!(!disabled("table.insert", MenuState::default()));
        assert!(disabled("table.delete_row", MenuState::default()));
        assert!(disabled("edit.copy_image", MenuState::default()));
        let locked = MenuState {
            session: SessionState {
                read_only: true,
                ..SessionState::default()
            },
            ..state
        };
        assert!(disabled("table.insert", locked));
        assert!(!disabled("table.copy", locked), "copying stays");
        assert!(!disabled("edit.copy_html", locked));
        assert!(disabled("edit.paste_plain", locked));
    }

    #[test]
    fn line_endings_are_checked() {
        let state = MenuState {
            line_ending: Some(LineEnding::Lf),
            final_newline: true,
            ..MenuState::default()
        };
        assert!(checked("edit.line_ending_lf", state));
        assert!(!checked("edit.line_ending_crlf", state));
        assert!(checked("edit.final_newline", state));
    }

    #[test]
    fn every_implemented_command_has_an_id_and_label() {
        for id in implemented() {
            assert!(action_for(id).is_some(), "{id}");
            if id == "edit.redo_alt" {
                continue; // a second shortcut without a menu entry
            }
            for locale in ["en-US", "zh-CN"] {
                let key = format!("cmd.{id}");
                let text = t!(key.clone(), locale = locale);
                assert!(!text.contains("cmd."), "{locale} {key}");
            }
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
