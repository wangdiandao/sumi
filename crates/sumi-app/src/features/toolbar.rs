//! The editor toolbar (`docs/design/interface.md#editor-toolbar`): a capsule
//! floating at the bottom of the content viewport. Every button dispatches a
//! command; buttons whose command this version does not have are left out.

use crate::commands::{self, Run};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, Sizable as _, h_flex};
use gpui_kit::*;
use rust_i18n::t;
use sumi_editor::Editor;

/// The buttons between "block style" and "more", left to right.
const BUTTONS: [Tool; 7] = [
    Tool::Bold,
    Tool::Italic,
    Tool::Code,
    Tool::Link,
    Tool::Image,
    Tool::Quote,
    Tool::List,
];

const LISTS: &[&str] = &[
    "paragraph.ordered_list",
    "paragraph.unordered_list",
    "paragraph.task_list",
];
const BLOCK_STYLES: &[&str] = &[
    "paragraph.paragraph",
    "paragraph.heading1",
    "paragraph.heading2",
    "paragraph.heading3",
    "paragraph.heading4",
    "paragraph.heading5",
    "paragraph.heading6",
];

/// Width of one button with its gap, and of the block-style button, the
/// "more" button and the capsule padding together, at 100 % zoom.
const BUTTON_WIDTH: f32 = 34.;
const FIXED_WIDTH: f32 = 120.;

/// A toolbar button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// Bold.
    Bold,
    /// Italic.
    Italic,
    /// Inline code.
    Code,
    /// Hyperlink.
    Link,
    /// Image.
    Image,
    /// Quote.
    Quote,
    /// List menu.
    List,
}

impl Tool {
    fn commands(self) -> &'static [&'static str] {
        match self {
            Self::Bold => &["format.bold"],
            Self::Italic => &["format.italic"],
            Self::Code => &["format.code"],
            Self::Link => &["format.link"],
            Self::Image => &["format.insert_image"],
            Self::Quote => &["paragraph.quote"],
            Self::List => LISTS,
        }
    }

    fn available(self) -> bool {
        self.commands()
            .iter()
            .all(|id| commands::is_implemented(id))
    }
}

/// Splits `tools` into the buttons that fit `width` (at 100 % zoom) and the
/// ones moved into "More", the rightmost first: list, quote, image, link,
/// code, italic, bold.
pub fn layout(tools: &[Tool], width: f32) -> (Vec<Tool>, Vec<Tool>) {
    let room = ((width - FIXED_WIDTH) / BUTTON_WIDTH).max(0.) as usize;
    let (shown, moved) = tools.split_at(room.min(tools.len()));
    (shown.to_vec(), moved.to_vec())
}

fn command_menu(menu: PopupMenu, ids: &[&'static str], editor: &Entity<Editor>) -> PopupMenu {
    ids.iter().fold(menu, |menu, &id| {
        let editor = editor.clone();
        menu.item(
            PopupMenuItem::new(commands::label(id))
                .on_click(move |_, window, cx| run(id, &editor, window, cx)),
        )
    })
}

/// Runs a command with the editor focused, so the body keeps its selection.
fn run(id: &'static str, editor: &Entity<Editor>, window: &mut Window, cx: &mut App) {
    let handle = editor.read(cx).focus_handle(cx);
    handle.focus(window, cx);
    window.dispatch_action(Box::new(Run(id)), cx);
}

/// The toolbar for `editor` in a content viewport `width` wide (at 100 %
/// zoom).
pub fn render(editor: &Entity<Editor>, width: f32, cx: &App) -> impl IntoElement {
    let read_only = editor.read(cx).is_read_only();
    let tools: Vec<Tool> = BUTTONS.into_iter().filter(|t| t.available()).collect();
    let (shown, moved) = layout(&tools, width);
    let theme = cx.theme();
    let button = |id: &'static str, tip: String| {
        Button::new(id)
            .ghost()
            .small()
            .disabled(read_only)
            .tooltip(tip)
    };
    let mut bar = h_flex()
        .id("editor-toolbar")
        .debug_selector(|| "editor-toolbar".to_owned())
        .occlude()
        .gap_0p5()
        .px_2()
        .py_1()
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(theme.border)
        .rounded_full()
        .shadow_md();
    let menu_editor = editor.clone();
    bar = bar.child(
        button("toolbar-block", t!("toolbar.block_style").to_string())
            .label("¶")
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                command_menu(menu, BLOCK_STYLES, &menu_editor)
            }),
    );
    for tool in shown {
        let id = tool.commands()[0];
        let glyph = match tool {
            Tool::Bold => div().font_weight(FontWeight::BOLD).child("B"),
            Tool::Italic => div().italic().child("I"),
            Tool::Code => div().child("<>"),
            Tool::Link => div().child("⌁"),
            Tool::Image => div().child("▣"),
            Tool::Quote => div().child("❝"),
            Tool::List => {
                let editor = editor.clone();
                bar = bar.child(
                    button("toolbar-list", t!("toolbar.list").to_string())
                        .label("☰")
                        .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                            command_menu(menu, LISTS, &editor)
                        }),
                );
                continue;
            }
        };
        let editor = editor.clone();
        bar = bar.child(
            button(id, commands::label(id))
                .child(glyph)
                .on_click(move |_, window, cx| run(id, &editor, window, cx)),
        );
    }
    let menu_editor = editor.clone();
    let mut more: Vec<&'static str> = moved
        .iter()
        .flat_map(|t| t.commands().iter().copied())
        .collect();
    more.extend([
        "format.underline",
        "format.strikethrough",
        "format.highlight",
        "format.clear",
    ]);
    bar.child(
        // "More" stays usable while reading: it also hides the toolbar.
        Button::new("toolbar-more")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .tooltip(t!("toolbar.more").to_string())
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                let menu = if read_only {
                    menu
                } else {
                    command_menu(menu, &more, &menu_editor).separator()
                };
                let editor = menu_editor.clone();
                menu.item(
                    PopupMenuItem::new(t!("toolbar.hide").to_string())
                        .on_click(move |_, window, cx| run("view.toolbar", &editor, window, cx)),
                )
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::{BUTTONS, Tool, layout};

    #[test]
    fn buttons_collapse_from_the_right() {
        let (shown, moved) = layout(&BUTTONS, 1000.);
        assert_eq!(shown, BUTTONS);
        assert!(moved.is_empty());
        let (shown, moved) = layout(&BUTTONS, 120. + 34. * 5.);
        assert_eq!(shown.last(), Some(&Tool::Image));
        assert_eq!(moved, [Tool::Quote, Tool::List]);
        assert!(layout(&BUTTONS, 60.).0.is_empty());
    }
}
