//! A text field whose setter may normalize or reject what is typed. Unlike
//! the gpui-component input field it leaves the text alone while it is being
//! edited, and shows the stored value again afterwards.

use super::pages::Item;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::setting::{SettingField, SettingItem};
use gpui_kit::{
    App, AppContext as _, Entity, Focusable as _, IntoElement as _, SharedString, Styled as _,
    Subscription, Window,
};
use std::rc::Rc;

/// Reads the stored value.
pub(crate) type Getter = Rc<dyn Fn(&App) -> String>;
/// Stores an edited value.
pub(crate) type Setter = Rc<dyn Fn(&str, &mut App)>;

struct State {
    input: Entity<InputState>,
    _subscription: Subscription,
}

/// A text item. `id` identifies the edited value: a different value (another
/// export profile) needs another one.
pub(crate) fn text_item(key: &'static str, id: String, get: Getter, set: Setter) -> Item {
    let field = SettingField::render(move |options, window: &mut Window, cx: &mut App| {
        let value: SharedString = get(cx).into();
        let set = set.clone();
        let initial = value.clone();
        let state = window.use_keyed_state(
            SharedString::from(format!("prefs-text-{id}")),
            cx,
            move |window, cx| {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
                let subscription = cx.subscribe(&input, move |_, input, ev: &InputEvent, cx| {
                    match ev {
                        InputEvent::Change => {
                            let text = input.read(cx).value();
                            set(&text, cx);
                        }
                        // Draws again with the stored value.
                        InputEvent::Blur => cx.notify(),
                        _ => {}
                    }
                });
                State {
                    input,
                    _subscription: subscription,
                }
            },
        );
        let input = state.read(cx).input.clone();
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        if !focused && input.read(cx).value() != value {
            input.update(cx, |i, cx| i.set_value(value, window, cx));
        }
        Input::new(&input)
            .aria_label(super::pages::label(key))
            .disabled(options.is_disabled())
            .small()
            .w_64()
            .into_any_element()
    });
    Item {
        key,
        item: SettingItem::new(super::pages::label(key), field),
        set_bool: None,
    }
}
