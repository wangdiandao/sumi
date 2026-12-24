//! Context menu of the editing area
//! (`docs/design/settings.md#context-menus`), assembled from what is at the
//! caret. It dispatches the command ids of the main menu.

use super::EditTools;
use crate::commands::{self, MenuState};
use crate::features::display::DisplayModes;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
use gpui_kit::*;
use rust_i18n::t;
use sumi_document::caret_context;
use sumi_editor::Mode;

const COPY_AS: &[&str] = &[
    "edit.copy_markdown",
    "edit.copy_html",
    "edit.copy_without_style",
    "edit.copy_plain",
    "-",
    "edit.paste_plain",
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
];
const INSERT: &[&str] = &[
    "format.insert_image",
    "paragraph.footnote",
    "paragraph.link_reference",
    "paragraph.horizontal_rule",
    "table.insert",
    "paragraph.code_block",
    "paragraph.math_block",
    "paragraph.toc",
    "paragraph.front_matter",
    "-",
    "paragraph.insert_above",
    "paragraph.insert_below",
];

/// Fills `menu` for the caret position. The code editor of Source Code Mode
/// has its own menu.
pub fn build(
    tools: &Entity<EditTools>,
    display: &Entity<DisplayModes>,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<'_, PopupMenu>,
) -> PopupMenu {
    let state = tools.read(cx).menu_state(display.read(cx).session(cx), cx);
    let editor = tools.read(cx).editor.clone();
    if editor.read(cx).mode() != Mode::Live {
        return menu;
    }
    let at = caret_context(editor.read(cx).document());
    let focus = editor.read(cx).focus_handle(cx);

    let mut menu = menu.action_context(focus.clone()).item(row(
        &["edit.cut", "edit.copy", "edit.paste", "edit.delete"],
        state,
        &focus,
        cx,
    ));
    for (id, shown) in [
        ("edit.copy_link", at.link.is_some()),
        ("edit.copy_emoji", at.emoji.is_some()),
        ("edit.copy_image", at.image.is_some()),
    ] {
        if shown {
            menu = add(menu, id, state);
        }
    }
    menu = menu.separator();
    menu = submenu(menu, "menu.copy_as", COPY_AS, state, window, cx);
    if at.code {
        menu = submenu(
            menu,
            "menu.code_tools",
            commands::CODE_TOOLS,
            state,
            window,
            cx,
        );
    }
    menu = menu
        .separator()
        .item(row(
            &["format.bold", "format.italic", "format.code", "format.link"],
            state,
            &focus,
            cx,
        ))
        .item(row(
            &[
                "paragraph.quote",
                "paragraph.ordered_list",
                "paragraph.unordered_list",
                "paragraph.task_list",
            ],
            state,
            &focus,
            cx,
        ));
    menu = add(menu, "paragraph.outdent", state);
    menu = add(menu, "paragraph.indent", state).separator();
    if at.table {
        menu = submenu(menu, "menu.table", commands::TABLE, state, window, cx);
    }
    menu = submenu(menu, "menu.paragraph", PARAGRAPH, state, window, cx);
    menu = submenu(menu, "menu.insert", INSERT, state, window, cx).separator();
    menu.menu_with_disabled(
        t!("cmd.context.delete_block").to_string(),
        Box::new(commands::Run("edit.delete_block")),
        commands::disabled("edit.delete_block", state),
    )
}

fn add(menu: PopupMenu, id: &'static str, state: MenuState) -> PopupMenu {
    if id == "-" {
        return menu.separator();
    }
    let action = commands::editor_action(id).unwrap_or_else(|| Box::new(commands::Run(id)));
    menu.menu_with_disabled(commands::label(id), action, commands::disabled(id, state))
}

fn submenu(
    menu: PopupMenu,
    title: &str,
    ids: &'static [&'static str],
    state: MenuState,
    window: &mut Window,
    cx: &mut Context<'_, PopupMenu>,
) -> PopupMenu {
    menu.submenu(
        commands::plain(&t!(title)),
        window,
        cx,
        move |menu, _, _| ids.iter().fold(menu, |m, id| add(m, id, state)),
    )
}

/// A row of command buttons.
fn row(
    ids: &'static [&'static str],
    state: MenuState,
    focus: &FocusHandle,
    cx: &mut Context<'_, PopupMenu>,
) -> PopupMenuItem {
    let menu = cx.entity().downgrade();
    let focus = focus.clone();
    PopupMenuItem::element(move |_, _| {
        h_flex().gap_1().children(ids.iter().map(|&id| {
            let (menu, focus) = (menu.clone(), focus.clone());
            Button::new(id)
                .ghost()
                .xsmall()
                .label(commands::label(id))
                .disabled(commands::disabled(id, state))
                .on_click(move |_, window, cx| {
                    let _ = menu.update(cx, |_, cx| cx.emit(DismissEvent));
                    let focus = focus.clone();
                    window.defer(cx, move |window, cx| {
                        focus.focus(window, cx);
                        let action = commands::editor_action(id)
                            .unwrap_or_else(|| Box::new(commands::Run(id)));
                        window.dispatch_action(action, cx);
                    });
                })
        }))
    })
}
