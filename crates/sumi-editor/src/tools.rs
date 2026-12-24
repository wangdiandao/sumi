//! Editor operations behind menu commands that work on either surface.

use crate::derived::RemoteImage;
use crate::editor::{
    Copy, Cut, Delete, Editor, EditorEvent, Mode, MoveDocEnd, MoveDocStart, MoveLineEnd,
    MoveLineStart, Paste, Redo, SelectAll, SelectDocEnd, SelectDocStart, SelectLineEnd,
    SelectLineStart, Undo,
};
use gpui_kit::component::input;
use gpui_kit::*;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use sumi_document::Selection;
use sumi_render::image::Resolved;
use sumi_text::LineEnding;

/// Key context of Source Code Mode.
pub const SOURCE_CONTEXT: &str = "SumiSource";

/// Where the content of an image comes from.
#[derive(Debug, Clone)]
pub enum ImageContent {
    /// A local file.
    File(PathBuf),
    /// A remote image the editor already downloaded.
    Loaded(Arc<Image>),
}

impl Editor {
    /// The selected range of the current surface.
    #[must_use]
    pub fn selected_range(&self, cx: &App) -> Range<usize> {
        match self.source_state() {
            Some(state) => {
                let state = state.read(cx);
                let (range, text) = (state.selected_range(), state.value().to_string());
                sumi_text::byte_to_scalar(&text, range.start.min(text.len()))
                    ..sumi_text::byte_to_scalar(&text, range.end.min(text.len()))
            }
            None => self.document().selection().ordered(),
        }
    }

    /// Scrolls the selection into view (Jump to Selection).
    pub fn jump_to_selection(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(state) = self.source_state().cloned() {
            state.update(cx, |s, cx| {
                let (range, reversed) = (s.selected_range(), s.is_selection_reversed());
                s.set_selected_range_with_direction(range, reversed, cx);
            });
            return;
        }
        self.reveal_selection(cx);
    }

    /// Renders every formula again (Refresh All Math).
    pub fn refresh_math(&mut self, cx: &mut Context<'_, Self>) {
        self.derived.refresh_math();
        cx.notify();
    }

    /// The content behind an image reference, if it is available.
    #[must_use]
    pub fn image_content(&self, reference: &str) -> Option<ImageContent> {
        match self.derived.base().resolve(reference) {
            Resolved::Local(path) => Some(ImageContent::File(path)),
            Resolved::Remote(url) => match self.derived.remote_images().read().ok()?.get(&url)? {
                RemoteImage::Ready(image) => Some(ImageContent::Loaded(image.clone())),
                RemoteImage::Loading | RemoteImage::Failed => None,
            },
            _ => None,
        }
    }

    /// Changes the line endings written on save.
    pub fn set_line_ending(&mut self, ending: LineEnding, cx: &mut Context<'_, Self>) {
        self.change_format(cx, |doc| doc.set_line_ending(ending));
    }

    /// Changes whether saving ends the file with a line break.
    pub fn set_insert_final_newline(&mut self, on: bool, cx: &mut Context<'_, Self>) {
        self.change_format(cx, |doc| doc.set_insert_final_newline(on));
    }

    /// File-format changes affect the unsaved state, not the text or its
    /// undo history.
    fn change_format(
        &mut self,
        cx: &mut Context<'_, Self>,
        change: impl FnOnce(&mut sumi_document::Document),
    ) {
        if self.is_read_only() {
            return;
        }
        change(self.document_mut());
        cx.emit(EditorEvent::Edited);
        cx.notify();
    }

    /// A right click keeps a selection it lands in and moves the caret
    /// otherwise.
    pub(crate) fn on_right_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.mode() != Mode::Live {
            return;
        }
        self.focus(window, cx);
        self.end_composition(cx);
        self.close_completion(cx);
        if let Some(at) = self.hit(ev.position) {
            let sel = self.document().selection().ordered();
            if sel.is_empty() || !(sel.start..=sel.end).contains(&at) {
                self.select_quietly(Selection::caret(at), cx);
            }
        }
    }
}

/// Routes the editor's menu actions to the code editor of Source Code Mode.
pub(crate) fn source_actions(el: Stateful<Div>) -> Stateful<Div> {
    macro_rules! forward {
        ($el:expr, $($from:ident => $to:expr),* $(,)?) => {
            $el$(.on_action(|_: &$from, window: &mut Window, cx: &mut App| {
                window.dispatch_action(Box::new($to), cx);
            }))*
        };
    }
    forward!(el,
        Undo => input::Undo,
        Redo => input::Redo,
        Cut => input::Cut,
        Copy => input::Copy,
        Paste => input::Paste,
        Delete => input::Delete,
        SelectAll => input::SelectAll,
        MoveDocStart => input::MoveToStart,
        MoveDocEnd => input::MoveToEnd,
        MoveLineStart => input::MoveHome,
        MoveLineEnd => input::MoveEnd,
        SelectDocStart => input::SelectToStart,
        SelectDocEnd => input::SelectToEnd,
        SelectLineStart => input::SelectToStartOfLine,
        SelectLineEnd => input::SelectToEndOfLine,
    )
}
