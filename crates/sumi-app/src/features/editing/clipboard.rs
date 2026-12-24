//! Explicit copy and paste commands (`docs/design/editing.md#clipboard-drag-drop-format-conversion`).
//! Plain text and images go through the GPUI clipboard, the HTML flavor
//! through `arboard` (stack adaptation A10).

use crate::features::export::job::fragment_html;
use crate::shell::state::AppState;
use gpui_kit::*;
use std::ops::Range;
use sumi_document::{Command, Document, caret_context, code_source_at, plain_text};
use sumi_editor::{Editor, ImageContent, Mode};
use sumi_export::ExportSnapshot;
use sumi_syntax::BlockKind;

/// The current selection, `None` when nothing is selected.
fn selection(editor: &Entity<Editor>, cx: &App) -> Option<Range<usize>> {
    let range = editor.read(cx).selected_range(cx);
    (!range.is_empty()).then_some(range)
}

fn write_text(text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

pub(super) fn copy_plain(editor: &Entity<Editor>, cx: &mut App) {
    if let Some(range) = selection(editor, cx) {
        let text = plain_text(editor.read(cx).document(), &range);
        write_text(text, cx);
    }
}

pub(super) fn copy_markdown(editor: &Entity<Editor>, cx: &mut App) {
    if let Some(range) = selection(editor, cx) {
        let text = editor.read(cx).document().indexed().slice(range).to_owned();
        write_text(text, cx);
    }
}

pub(super) fn copy_code(editor: &Entity<Editor>, cx: &mut App) {
    if let Some(code) = code_source_at(editor.read(cx).document()) {
        write_text(code.text, cx);
    }
}

pub(super) fn copy_link(editor: &Entity<Editor>, cx: &mut App) {
    if let Some(link) = caret_context(editor.read(cx).document()).link {
        write_text(link, cx);
    }
}

pub(super) fn copy_emoji(editor: &Entity<Editor>, cx: &mut App) {
    if let Some(glyph) = caret_context(editor.read(cx).document()).emoji {
        write_text(glyph.to_owned(), cx);
    }
}

/// Copies the selection as HTML without styles: the code as text (Copy as
/// HTML Code), or as rich text (Copy without Theme Styling).
pub(super) fn copy_html(editor: &Entity<Editor>, rich: bool, cx: &mut App) {
    let Some(range) = selection(editor, cx) else {
        return;
    };
    let doc = editor.read(cx).document();
    let markdown = with_definitions(doc, &range);
    let plain = rich.then(|| plain_text(doc, &range));
    write_html(editor, markdown, plain, cx);
}

/// Copies the table at the caret as its Markdown source and as an HTML
/// table.
pub(super) fn copy_table(editor: &Entity<Editor>, cx: &mut App) {
    let doc = editor.read(cx).document();
    let tree = doc.tree();
    let Some(table) = tree
        .path_at(doc.selection().focus)
        .into_iter()
        .map(|i| tree.block(i))
        .find(|b| matches!(b.kind, BlockKind::Table { .. }))
    else {
        return;
    };
    // Following lines still carry the prefixes of quotes and lists.
    let markdown = doc
        .indexed()
        .slice(table.range.clone())
        .split('\n')
        .map(|l| l.trim_start_matches(['>', ' ', '\t']))
        .collect::<Vec<_>>()
        .join("\n");
    write_html(editor, markdown.clone(), Some(markdown), cx);
}

/// The Markdown of `range` followed by the link and footnote definitions it
/// refers to.
fn with_definitions(doc: &Document, range: &Range<usize>) -> String {
    let text = doc.indexed();
    let mut out = text.slice(range.clone()).to_owned();
    let mut extra = String::new();
    for b in doc.tree().blocks() {
        let covered = range.start <= b.range.start && b.range.end <= range.end;
        let source = text.slice(b.range.clone());
        let needed = match b.kind {
            BlockKind::LinkRefDef => true,
            BlockKind::FootnoteDef => source
                .split_once("]:")
                .is_some_and(|(label, _)| out.contains(&format!("{label}]"))),
            _ => false,
        };
        if needed && !covered {
            extra.push_str("\n\n");
            extra.push_str(source);
        }
    }
    out.push_str(&extra);
    out
}

/// Renders `markdown` in the background and writes it: as text, or as the
/// HTML flavor next to `plain`.
fn write_html(editor: &Entity<Editor>, markdown: String, plain: Option<String>, cx: &mut App) {
    let doc = editor.read(cx).document();
    let snapshot =
        ExportSnapshot::parse(&markdown, doc.path().cloned(), doc.settings().parse.clone());
    let theme = AppState::get(cx).theme.clone();
    let env = crate::features::export::job_env(&theme, None, cx);
    let html = cx
        .background_executor()
        .spawn(async move { fragment_html(&snapshot, &env) });
    cx.spawn(async move |cx| {
        let html = html.await;
        cx.update(|cx| match plain {
            None => write_text(html, cx),
            Some(plain) => write_rich(html, plain, cx),
        });
    })
    .detach();
}

/// Test stand-in for the HTML flavor of the system clipboard.
#[cfg(test)]
pub(super) struct TestHtml(pub(super) String);
#[cfg(test)]
impl Global for TestHtml {}

#[cfg(test)]
fn write_rich(html: String, plain: String, cx: &mut App) {
    cx.set_global(TestHtml(html));
    write_text(plain, cx);
}

#[cfg(not(test))]
fn write_rich(html: String, plain: String, cx: &mut App) {
    if !write_system_html(html, &plain) {
        write_text(plain, cx);
    }
}

/// Puts both flavors on the system clipboard; `false` when that failed.
#[cfg_attr(test, allow(dead_code))]
fn write_system_html(html: String, plain: &str) -> bool {
    use std::cell::RefCell;
    thread_local! {
        // On Linux the content is served only while the owner lives.
        static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
    }
    CLIPBOARD.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = arboard::Clipboard::new().ok();
        }
        slot.as_mut()
            .is_some_and(|c| c.set_html(html, Some(plain.to_owned())).is_ok())
    })
}

/// Copy Image Content: the picture itself. SVG is rasterized, because few
/// programs accept it from the clipboard.
pub(super) fn copy_image(editor: &Entity<Editor>, cx: &mut App) {
    let e = editor.read(cx);
    if e.mode() != Mode::Live {
        return;
    }
    let Some(content) = caret_context(e.document())
        .image
        .and_then(|src| e.image_content(&src))
    else {
        return;
    };
    let image = cx
        .background_executor()
        .spawn(async move { load_image(content) });
    cx.spawn(async move |cx| {
        if let Some(image) = image.await {
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_image(&image)));
        }
    })
    .detach();
}

fn load_image(content: ImageContent) -> Option<Image> {
    let image = match content {
        ImageContent::Loaded(image) => (*image).clone(),
        ImageContent::File(path) => {
            let bytes = std::fs::read(path).ok()?;
            Image::from_bytes(sumi_editor::sniff_image(&bytes)?, bytes)
        }
    };
    if image.format != ImageFormat::Svg {
        return Some(image);
    }
    let svg = std::str::from_utf8(&image.bytes).ok()?;
    let png = sumi_export::raster::svg_to_png(svg).ok()?;
    Some(Image::from_bytes(ImageFormat::Png, png))
}

/// Paste as Plain Text: the text flavor, never converted.
pub(super) fn paste_plain(editor: &Entity<Editor>, window: &mut Window, cx: &mut App) {
    if editor.read(cx).mode() == Mode::Source {
        window.dispatch_action(Box::new(gpui_kit::component::input::Paste), cx);
        return;
    }
    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
        editor.update(cx, |e, cx| {
            e.run(&Command::PasteText(text), cx);
        });
    }
}
