//! File Settings window (`docs/design/settings.md#file-settings-window`, A15).
//!
//! Writes the file-level settings of one document into its YAML front
//! matter (`docs/design/document.md#file-level-extension-metadata-keys`):
//! Document (title, author), Editor (default code language, line ending),
//! Image (image root path, image copy target), PDF (paper, margins, header,
//! footer) and PDF/HTML (content appended to head/body). Applying is one
//! undoable document transaction; other front matter lines stay unchanged.
//! No field enables upload, runs a command or widens file access.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::form::{Field, v_form};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::ops::Range;
use sumi_config::front_matter::{FILE_SETTING_KEYS, scalar_fields, set_field};
use sumi_document::{Document, EditRequest, Origin, Selection, TextEdit};
use sumi_editor::{Editor, Mode};
use sumi_syntax::BlockKind;

/// Sections of the window and their keys (entries of [`FILE_SETTING_KEYS`]).
const SECTIONS: &[(&str, &[&str])] = &[
    ("document", &["title", "author"]),
    ("editor", &["-default-code-language", "-line-ending"]),
    ("image", &["-root-url", "-copy-images-to"]),
    (
        "pdf",
        &[
            "-export-paper",
            "-export-margin",
            "-export-margin-top",
            "-export-margin-bottom",
            "-export-margin-left",
            "-export-margin-right",
            "-export-header",
            "-export-footer",
        ],
    ),
    ("html", &["-export-append-head", "-export-append-body"]),
];

const LINE_ENDING: &str = "-line-ending";

/// The open File Settings windows, by document editor.
#[derive(Default)]
struct OpenFileSettings(Vec<(EntityId, AnyWindowHandle)>);

impl Global for OpenFileSettings {}

/// "File → Properties…": opens the File Settings window of the document in
/// `window`, or activates it when it is already open.
pub fn open(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let id = editor.entity_id();
    let existing = cx
        .try_global::<OpenFileSettings>()
        .and_then(|g| g.0.iter().find(|(e, _)| *e == id).map(|(_, h)| *h));
    if let Some(handle) = existing
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let source = window.window_handle();
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("file_settings.title").to_string().into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(560.), px(640.)),
            cx,
        ))),
        window_min_size: Some(size(px(400.), px(320.))),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| FileSettingsWindow::new(editor, source, window, cx))
    });
    if let Ok((handle, _)) = opened {
        let mut open = cx
            .try_global::<OpenFileSettings>()
            .map_or_else(Vec::new, |g| g.0.clone());
        open.retain(|(e, h)| *e != id && h.update(cx, |_, _, _| ()).is_ok());
        open.push((id, handle));
        cx.set_global(OpenFileSettings(open));
    }
}

/// The full YAML key of a [`FILE_SETTING_KEYS`] entry.
fn full_key(key: &str) -> String {
    if key.starts_with('-') {
        format!("{}{key}", sumi_config::app_key_prefix())
    } else {
        key.to_owned()
    }
}

fn label(key: &str) -> String {
    t!(format!(
        "file_settings.field.{}",
        key.trim_start_matches('-')
    ))
    .to_string()
}

/// The scalar range of the front matter block and its body text.
fn front_matter(doc: &Document) -> Option<(Range<usize>, String)> {
    let tree = doc.tree();
    let root = *tree.roots().first()?;
    let block = tree.block(root);
    if !matches!(block.kind, BlockKind::FrontMatter) {
        return None;
    }
    let text: String = doc
        .text()
        .chars()
        .skip(block.range.start)
        .take(block.range.len())
        .collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let body = if lines.len() >= 2 {
        lines[1..lines.len() - 1].join("\n")
    } else {
        String::new()
    };
    Some((block.range.clone(), body))
}

/// The edit that writes `values` (key, value or `None` to remove) into the
/// front matter of a document whose front matter block is `block` with
/// `body`; `None` when nothing changes.
fn front_matter_edit(
    block: Option<(Range<usize>, String)>,
    values: &[(&str, Option<String>)],
) -> Option<TextEdit> {
    let (range, body) = match block {
        Some((range, body)) => (Some(range), body),
        None => (None, String::new()),
    };
    let new_body = values.iter().fold(body.clone(), |yaml, (key, value)| {
        set_field(&yaml, key, value.as_deref())
    });
    if new_body == body {
        return None;
    }
    let block_text = |body: &str| {
        if body.is_empty() {
            "---\n---".to_owned()
        } else {
            format!("---\n{body}\n---")
        }
    };
    Some(match range {
        Some(range) => TextEdit::new(range, block_text(&new_body)),
        None => TextEdit::insert(0, format!("{}\n", block_text(&new_body))),
    })
}

/// Maps a position through one edit.
fn map_through(pos: usize, edit: &TextEdit) -> usize {
    let new_len = edit.text.chars().count();
    if pos >= edit.range.end {
        pos - edit.range.len() + new_len
    } else if pos >= edit.range.start {
        edit.range.start + new_len
    } else {
        pos
    }
}

/// The File Settings window view.
pub struct FileSettingsWindow {
    editor: Entity<Editor>,
    source: AnyWindowHandle,
    inputs: Vec<(&'static str, Entity<InputState>)>,
    line_ending: Option<String>,
    error: Option<String>,
}

impl FileSettingsWindow {
    /// Creates the view with the current values of the document.
    pub fn new(
        editor: Entity<Editor>,
        source: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let fields = front_matter(editor.read(cx).document())
            .map(|(_, body)| scalar_fields(&body))
            .unwrap_or_default();
        let value = |key: &str| {
            let full = full_key(key);
            fields
                .iter()
                .find(|(k, _)| *k == full)
                .map(|(_, v)| v.clone())
        };
        let line_ending = value(LINE_ENDING)
            .map(|v| v.to_ascii_lowercase())
            .filter(|v| v == "crlf" || v == "lf");
        let inputs = FILE_SETTING_KEYS
            .iter()
            .filter(|k| **k != LINE_ENDING)
            .map(|key| {
                let initial = value(key).unwrap_or_default();
                let state = cx.new(|cx| InputState::new(window, cx).default_value(initial));
                (*key, state)
            })
            .collect();
        Self {
            editor,
            source,
            inputs,
            line_ending,
            error: None,
        }
    }

    fn values(&self, cx: &App) -> Vec<(&'static str, Option<String>)> {
        FILE_SETTING_KEYS
            .iter()
            .map(|key| {
                let value = if *key == LINE_ENDING {
                    self.line_ending.clone()
                } else {
                    self.inputs
                        .iter()
                        .find(|(k, _)| k == key)
                        .map(|(_, s)| s.read(cx).value().trim().to_owned())
                        .filter(|v| !v.is_empty())
                };
                (*key, value)
            })
            .collect()
    }

    /// Writes the values into the front matter as one undoable step and
    /// applies the line ending; closes the window on success.
    fn apply(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let values = self.values(cx);
        let editor = self.editor.clone();
        let line_ending = self.line_ending.clone();
        let applied = self.source.update(cx, |_, source_window, cx| {
            editor.update(cx, |e, cx| {
                let doc = e.document();
                if doc.is_read_only() {
                    return false;
                }
                let Some(edit) = front_matter_edit(front_matter(doc), &values) else {
                    return true;
                };
                let ok = if e.mode() == Mode::Source {
                    e.replace_ranges(vec![edit], source_window, cx)
                } else {
                    let sel = doc.selection();
                    let req = EditRequest {
                        base_revision: doc.revision(),
                        selection_after: Selection::range(
                            map_through(sel.anchor, &edit),
                            map_through(sel.focus, &edit),
                        ),
                        edits: vec![edit],
                        origin: Origin::Command,
                        merge: None,
                        replaces_document: false,
                    };
                    e.apply(req, cx).is_ok()
                };
                if ok && let Some(ending) = line_ending.as_deref() {
                    let ending = if ending == "crlf" {
                        sumi_text::LineEnding::Crlf
                    } else {
                        sumi_text::LineEnding::Lf
                    };
                    e.document_mut().set_line_ending(ending);
                }
                ok
            })
        });
        match applied {
            Ok(true) => window.remove_window(),
            Ok(false) => {
                self.error = Some(t!("file_settings.apply_failed").to_string());
                cx.notify();
            }
            // The document window is gone.
            Err(_) => window.remove_window(),
        }
    }

    fn line_ending_field(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let current = self.line_ending.clone();
        let text = |v: Option<&str>| match v {
            Some("crlf") => "CRLF".to_owned(),
            Some("lf") => "LF".to_owned(),
            _ => t!("file_settings.line_ending_default").to_string(),
        };
        let view = cx.entity().downgrade();
        Button::new("file-settings-line-ending")
            .label(text(current.as_deref()))
            .outline()
            .small()
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                [None, Some("crlf"), Some("lf")]
                    .into_iter()
                    .fold(menu, |menu, option| {
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::new(text(option))
                                .checked(current.as_deref() == option)
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.line_ending = option.map(str::to_owned);
                                        cx.notify();
                                    });
                                }),
                        )
                    })
            })
            .into_any_element()
    }
}

impl Render for FileSettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let read_only = self.editor.read(cx).document().is_read_only();
        let mut sections = v_flex().gap_4();
        for (section, keys) in SECTIONS {
            let mut form = v_form();
            for key in *keys {
                let control = if *key == LINE_ENDING {
                    self.line_ending_field(cx)
                } else {
                    let Some((_, state)) = self.inputs.iter().find(|(k, _)| k == key) else {
                        continue;
                    };
                    Input::new(state)
                        .aria_label(label(key))
                        .small()
                        .disabled(read_only)
                        .into_any_element()
                };
                form = form.child(Field::new().label(label(key)).child(control));
            }
            sections = sections.child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t!(format!("file_settings.section.{section}")).to_string()),
                    )
                    .child(form),
            );
        }
        let footer = h_flex()
            .gap_2()
            .justify_end()
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    div()
                        .flex_1()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error),
                )
            })
            .child(
                Button::new("file-settings-cancel")
                    .label(t!("dialog.cancel").to_string())
                    .on_click(|_, window, _| window.remove_window()),
            )
            .child(
                Button::new("file-settings-apply")
                    .primary()
                    .label(t!("dialog.ok").to_string())
                    .disabled(read_only)
                    .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
            );
        v_flex()
            .id("file-settings")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .id("file-settings-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .mb_3()
                            .child(t!("file_settings.storage_note").to_string()),
                    )
                    .child(sections),
            )
            .child(
                div()
                    .flex_none()
                    .p_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(footer),
            )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{front_matter_edit, map_through};
    use sumi_document::TextEdit;

    fn apply(text: &str, edit: &TextEdit) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out: String = chars[..edit.range.start].iter().collect();
        out.push_str(&edit.text);
        out.extend(&chars[edit.range.end..]);
        out
    }

    #[test]
    fn writes_a_new_front_matter_block() {
        let text = "# Title\n";
        let edit =
            front_matter_edit(None, &[("title", Some("Notes".into())), ("author", None)]).unwrap();
        assert_eq!(apply(text, &edit), "---\ntitle: Notes\n---\n# Title\n");
        // Nothing to write: no edit.
        assert_eq!(front_matter_edit(None, &[("title", None)]), None);
    }

    #[test]
    fn updates_only_the_written_keys() {
        let text = "---\ntitle: A\ncustom: keep\n---\nbody";
        let block = Some((
            0.."---\ntitle: A\ncustom: keep\n---".len(),
            "title: A\ncustom: keep".into(),
        ));
        let edit = front_matter_edit(
            block,
            &[
                ("title", None),
                ("-line-ending", Some("lf".into())),
                ("-export-paper", Some("A4".into())),
            ],
        )
        .unwrap();
        assert_eq!(
            apply(text, &edit),
            "---\ncustom: keep\ntypora-line-ending: lf\ntypora-export-paper: A4\n---\nbody"
        );
        assert_eq!(map_through(text.len(), &edit), apply(text, &edit).len());
        assert_eq!(map_through(0, &TextEdit::insert(5, "xx")), 0);
    }
}
