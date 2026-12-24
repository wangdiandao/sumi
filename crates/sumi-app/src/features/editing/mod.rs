//! Editing commands that need more than the document layer: copy and paste
//! variants, code tools, the Insert Table dialog, document format switches
//! (`docs/design/editing.md#clipboard-drag-drop-format-conversion`, `#code-editing-surface`,
//! `#table-editing`) and the context menu of the editing area.
//!
//! Menus, shortcuts and the context menu dispatch the same command ids; the
//! window hands them to [`EditTools::run`].

mod clipboard;
pub mod context_menu;
mod table_dialog;
#[cfg(test)]
mod tests;

use crate::commands::MenuState;
use crate::shell::state::AppState;
use gpui_kit::*;
use sumi_config::SessionState;
use sumi_document::{Command, TableCommand, caret_context, code_source_at};
use sumi_editor::{Editor, Mode};
use sumi_text::LineEnding;
use table_dialog::{TableDialog, TableDialogEvent};

/// Editing tools of one window.
pub struct EditTools {
    editor: Entity<Editor>,
    table_dialog: Option<(Entity<TableDialog>, Subscription)>,
}

impl EditTools {
    /// The editor the tools act on.
    pub fn editor(&self) -> &Entity<Editor> {
        &self.editor
    }

    /// Tools for a window showing `editor`.
    pub fn new(editor: Entity<Editor>, cx: &mut Context<'_, Self>) -> Self {
        let this = Self {
            editor,
            table_dialog: None,
        };
        this.apply_preferences(cx);
        this
    }

    /// The window shows another document.
    pub fn set_editor(&mut self, editor: Entity<Editor>, cx: &mut Context<'_, Self>) {
        self.editor = editor;
        self.table_dialog = None;
        self.apply_preferences(cx);
        cx.notify();
    }

    /// Applies the preferences the editor does not read itself.
    pub fn apply_preferences(&self, cx: &mut Context<'_, Self>) {
        let on = AppState::get(cx).prefs.editor.emoji_autocomplete;
        self.editor.update(cx, |e, _| e.set_emoji_autocomplete(on));
    }

    /// What the menus depend on besides the session modes.
    pub fn menu_state(&self, session: SessionState, cx: &App) -> MenuState {
        let editor = self.editor.read(cx);
        let doc = editor.document();
        let endings = &doc.format().line_endings;
        let context = if editor.mode() == Mode::Live {
            caret_context(doc)
        } else {
            sumi_document::CaretContext::default()
        };
        MenuState {
            session,
            line_ending: (!endings.is_mixed()).then(|| endings.dominant()),
            final_newline: doc.insert_final_newline(),
            table: context.table,
            code: context.code,
            image: context.image.is_some(),
        }
    }

    /// Runs one of the editing tools; `false` when `id` is not one. Commands
    /// whose condition does not hold do nothing.
    pub fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        match id {
            "table.insert" => self.open_table_dialog(window, cx),
            "table.copy" => clipboard::copy_table(&self.editor, cx),
            "code.copy" => clipboard::copy_code(&self.editor, cx),
            "code.auto_indent_selected" => self.auto_indent(false, cx),
            "code.auto_indent_all" => self.auto_indent(true, cx),
            "edit.copy_plain" => clipboard::copy_plain(&self.editor, cx),
            "edit.copy_markdown" => clipboard::copy_markdown(&self.editor, cx),
            "edit.copy_html" => clipboard::copy_html(&self.editor, false, cx),
            "edit.copy_without_style" => clipboard::copy_html(&self.editor, true, cx),
            "edit.copy_image" => clipboard::copy_image(&self.editor, cx),
            "edit.copy_link" => clipboard::copy_link(&self.editor, cx),
            "edit.copy_emoji" => clipboard::copy_emoji(&self.editor, cx),
            "edit.paste_plain" => clipboard::paste_plain(&self.editor, window, cx),
            "edit.jump_selection" => self.editor.update(cx, Editor::jump_to_selection),
            "edit.refresh_math" => self.editor.update(cx, Editor::refresh_math),
            "edit.line_ending_crlf" => self.set_line_ending(LineEnding::Crlf, cx),
            "edit.line_ending_lf" => self.set_line_ending(LineEnding::Lf, cx),
            "edit.final_newline" => self.editor.update(cx, |e, cx| {
                let on = !e.document().insert_final_newline();
                e.set_insert_final_newline(on, cx);
            }),
            // Only reachable on macOS, see `commands::available`.
            "edit.emoji" => window.show_character_palette(),
            _ => return false,
        }
        true
    }

    fn set_line_ending(&mut self, ending: LineEnding, cx: &mut Context<'_, Self>) {
        self.editor
            .update(cx, |e, cx| e.set_line_ending(ending, cx));
    }

    /// Auto Indent (All / Selected) Code: one transaction over the changed
    /// lines of the code block at the caret.
    fn auto_indent(&mut self, all: bool, cx: &mut Context<'_, Self>) {
        self.editor.update(cx, |e, cx| {
            if e.mode() != Mode::Live {
                return;
            }
            let Some(code) = code_source_at(e.document()) else {
                return;
            };
            let lines = if all {
                0..code.text.split('\n').count()
            } else {
                code.selected
            };
            let language = sumi_render::code::info_language(&code.info)
                .and_then(sumi_render::code::find_language);
            let size = e.document().settings().code_indent;
            let edits = sumi_render::code::auto_indent(language, &code.text, lines, size);
            if !edits.is_empty() {
                e.run(&Command::IndentCode(edits), cx);
            }
        });
    }

    fn open_table_dialog(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let editor = self.editor.read(cx);
        if editor.is_read_only() || editor.mode() != Mode::Live {
            return;
        }
        let dialog = cx.new(|cx| TableDialog::new(window, cx));
        let sub = cx.subscribe_in(
            &dialog,
            window,
            |this, _, ev: &TableDialogEvent, window, cx| {
                this.table_dialog = None;
                this.editor.update(cx, |e, cx| {
                    e.focus(window, cx);
                    if let TableDialogEvent::Insert { cols, rows } = *ev {
                        e.run(&Command::Table(TableCommand::Insert { cols, rows }), cx);
                    }
                });
                cx.notify();
            },
        );
        self.table_dialog = Some((dialog, sub));
        cx.notify();
    }
}

impl Render for EditTools {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        let Some((dialog, _)) = &self.table_dialog else {
            return div().into_any_element();
        };
        div()
            .id("editing-dialog-layer")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .child(dialog.clone())
            .into_any_element()
    }
}
