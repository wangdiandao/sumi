//! The Preferences groups and fields, in interface order
//! (`docs/design/settings.md#settings-each-group-interface-order`).

use crate::shell::state::AppState;
use gpui_kit::component::button::Button;
use gpui_kit::component::setting::{
    NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage,
};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{App, Axis, BorrowAppContext as _, IntoElement, SharedString, Window};
use rust_i18n::t;
use std::rc::Rc;
use sumi_config::Preferences;
use sumi_config::prefs::{
    DropAction, FileFilterMode, HeadingStylePref, ImageInsertAction, LineEndingPref, MathNumbering,
    OrderedPref, SaveIndent, Startup, WindowStyle,
};

/// The setter of a switch field.
pub(crate) type BoolSetter = Rc<dyn Fn(bool, &mut App)>;

/// One page of the navigation.
pub(crate) struct Page {
    /// Locale key below `prefs.`.
    pub key: &'static str,
    /// Shows "Some options take effect after restart" at the top.
    pub restart_note: bool,
    /// Groups in interface order.
    pub groups: Vec<Group>,
}

/// One titled group of a page.
pub(crate) struct Group {
    /// Locale key below `prefs.`.
    pub key: &'static str,
    /// Fields in interface order.
    pub items: Vec<Item>,
}

/// One field.
pub(crate) struct Item {
    /// Locale key below `prefs.`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub key: &'static str,
    /// The gpui-component setting item.
    pub item: SettingItem,
    /// The setter of a switch (the same closure the switch calls).
    #[cfg_attr(not(test), allow(dead_code))]
    pub set_bool: Option<BoolSetter>,
}

impl Page {
    /// Converts to the gpui-component page.
    pub fn into_setting_page(self) -> SettingPage {
        let mut page = SettingPage::new(label(self.key)).resettable(true);
        if self.restart_note {
            page = page.description(t!("prefs.restart_note").to_string());
        }
        page.groups(self.groups.into_iter().map(|g| {
            SettingGroup::new()
                .title(label(g.key))
                .items(g.items.into_iter().map(|i| i.item))
        }))
    }
}

impl Item {
    pub(super) fn disabled(mut self, disabled: bool) -> Self {
        self.item = self.item.disabled(disabled);
        self
    }

    pub(super) fn description(mut self, text: impl Into<SharedString>) -> Self {
        self.item = self.item.description(text.into());
        self
    }

    /// Annotates a field that takes effect after a restart.
    fn restart(self) -> Self {
        self.description(t!("prefs.restart_required").to_string())
    }

    fn keywords(mut self, words: Vec<SharedString>) -> Self {
        self.item = self.item.keywords(words);
        self
    }

    fn layout(mut self, vertical: bool) -> Self {
        if vertical {
            self.item = self.item.layout(Axis::Vertical);
        }
        self
    }
}

pub(super) fn label(key: &str) -> SharedString {
    t!(format!("prefs.{key}")).to_string().into()
}

fn prefs(cx: &App) -> &Preferences {
    &AppState::get(cx).prefs
}

fn switch(
    key: &'static str,
    get: fn(&Preferences) -> bool,
    set: fn(&mut Preferences, bool),
) -> Item {
    let setter: BoolSetter = Rc::new(move |v, cx| super::update(cx, |p| set(p, v)));
    let call = setter.clone();
    let field = SettingField::switch(move |cx| get(prefs(cx)), move |v, cx| call(v, cx))
        .default_value(get(&Preferences::default()));
    Item {
        key,
        item: SettingItem::new(label(key), field),
        set_bool: Some(setter),
    }
}

/// A single choice among enumerated values; option labels are
/// `prefs.<key>.<id>`.
fn choice<T: Copy + PartialEq + 'static>(
    key: &'static str,
    options: &'static [(T, &'static str)],
    get: fn(&Preferences) -> T,
    set: fn(&mut Preferences, T),
) -> Item {
    let id_of = move |v: T| -> SharedString {
        options
            .iter()
            .find(|(o, _)| *o == v)
            .map_or("", |(_, id)| *id)
            .into()
    };
    let labels: Vec<(SharedString, SharedString)> = options
        .iter()
        .map(|(_, id)| (SharedString::from(*id), label(&format!("{key}.{id}"))))
        .collect();
    let keywords = labels.iter().map(|(_, l)| l.clone()).collect();
    let field = SettingField::dropdown(
        labels,
        move |cx| id_of(get(prefs(cx))),
        move |id, cx| {
            if let Some((v, _)) = options.iter().find(|(_, o)| *o == id.as_ref()) {
                let v = *v;
                super::update(cx, |p| set(p, v));
            }
        },
    )
    .default_value(id_of(get(&Preferences::default())));
    Item {
        key,
        item: SettingItem::new(label(key), field),
        set_bool: None,
    }
    .keywords(keywords)
}

/// A single choice among strings with given labels.
fn str_choice(
    key: &'static str,
    options: Vec<(String, String)>,
    get: fn(&Preferences) -> String,
    set: fn(&mut Preferences, String),
) -> Item {
    let keywords = options.iter().map(|(_, l)| l.clone().into()).collect();
    let options = options
        .into_iter()
        .map(|(v, l)| (v.into(), l.into()))
        .collect();
    let field = SettingField::dropdown(
        options,
        move |cx| get(prefs(cx)).into(),
        move |v: SharedString, cx| super::update(cx, |p| set(p, v.to_string())),
    )
    .default_value(get(&Preferences::default()));
    Item {
        key,
        item: SettingItem::new(label(key), field),
        set_bool: None,
    }
    .keywords(keywords)
}

fn input(
    key: &'static str,
    get: fn(&Preferences) -> String,
    set: fn(&mut Preferences, String),
) -> Item {
    let field = SettingField::input(
        move |cx| get(prefs(cx)).into(),
        move |v: SharedString, cx| super::update(cx, |p| set(p, v.to_string())),
    )
    .default_value(get(&Preferences::default()));
    Item {
        key,
        item: SettingItem::new(label(key), field),
        set_bool: None,
    }
}

fn number(
    key: &'static str,
    range: (f64, f64),
    get: fn(&Preferences) -> f64,
    set: fn(&mut Preferences, f64),
) -> Item {
    let options = NumberFieldOptions {
        min: range.0,
        max: range.1,
        step: 1.0,
    };
    let field = SettingField::number_input(
        options,
        move |cx| get(prefs(cx)),
        move |v, cx| super::update(cx, |p| set(p, v)),
    )
    .default_value(get(&Preferences::default()));
    Item {
        key,
        item: SettingItem::new(label(key), field),
        set_bool: None,
    }
}

/// A field whose control is a button; its text is `prefs.<key>.button`.
fn button(key: &'static str, action: fn(&mut Window, &mut App)) -> Item {
    let text = label(&format!("{key}.button"));
    let keywords = vec![text.clone()];
    let field = SettingField::render(move |options, _, _| {
        Button::new(key)
            .label(text.clone())
            .outline()
            .small()
            .disabled(options.is_disabled())
            .on_click(move |_, window, cx| action(window, cx))
            .into_any_element()
    });
    Item {
        key,
        item: SettingItem::new(label(key), field),
        set_bool: None,
    }
    .keywords(keywords)
}

pub(super) fn group(key: &'static str, items: Vec<Item>) -> Group {
    Group { key, items }
}

// ----- option tables ---------------------------------------------------------

const STARTUP: &[(Startup, &str)] = &[
    (Startup::NewFile, "newFile"),
    (Startup::RestoreFolder, "restoreFolder"),
    (Startup::RestoreAll, "restoreAll"),
    (Startup::OpenFolder, "openFolder"),
];
const DROP_FOLDER: &[(DropAction, &str)] = &[
    (DropAction::Open, "open"),
    (DropAction::InsertLink, "insertLink"),
];
const DROP_IMPORTABLE: &[(DropAction, &str)] = &[
    (DropAction::Import, "import"),
    (DropAction::InsertLink, "insertLink"),
];
const TREE_MODE: &[(FileFilterMode, &str)] = &[
    (FileFilterMode::Supported, "supported"),
    (FileFilterMode::Custom, "custom"),
    (FileFilterMode::All, "all"),
];
const LIBRARY_MODE: &[(FileFilterMode, &str)] = &[
    (FileFilterMode::Supported, "supported"),
    (FileFilterMode::Custom, "custom"),
];
const SAVE_INDENT: &[(SaveIndent, &str)] = &[
    (SaveIndent::Auto, "auto"),
    (SaveIndent::Two, "two"),
    (SaveIndent::Three, "three"),
    (SaveIndent::Four, "four"),
    (SaveIndent::Five, "five"),
    (SaveIndent::Tab, "tab"),
];
const LINE_ENDING: &[(LineEndingPref, &str)] =
    &[(LineEndingPref::Crlf, "crlf"), (LineEndingPref::Lf, "lf")];
const INSERT_ACTION: &[(ImageInsertAction, &str)] = &[
    (ImageInsertAction::None, "none"),
    (ImageInsertAction::CopyToCurrentFolder, "currentFolder"),
    (ImageInsertAction::CopyToAssets, "assets"),
    (ImageInsertAction::CopyToFilenameAssets, "filenameAssets"),
    (ImageInsertAction::Upload, "upload"),
    (ImageInsertAction::CopyToCustomFolder, "customFolder"),
];
const HEADING_STYLE: &[(HeadingStylePref, &str)] = &[
    (HeadingStylePref::Atx, "atx"),
    (HeadingStylePref::AtxClosed, "atxClosed"),
    (HeadingStylePref::Setext, "setext"),
    (HeadingStylePref::SetextVariable, "setextVariable"),
];
const ORDERED: &[(OrderedPref, &str)] = &[
    (OrderedPref::Increment, "increment"),
    (OrderedPref::Repeat, "repeat"),
];
const MATH_NUMBERING: &[(MathNumbering, &str)] = &[
    (MathNumbering::None, "none"),
    (MathNumbering::Ams, "ams"),
    (MathNumbering::All, "all"),
];
const WINDOW_STYLE: &[(WindowStyle, &str)] = &[
    (WindowStyle::Classic, "classic"),
    (WindowStyle::Unibody, "unibody"),
];

fn localized(key: &str, ids: &[&str]) -> Vec<(String, String)> {
    ids.iter()
        .map(|id| ((*id).to_owned(), label(&format!("{key}.{id}")).to_string()))
        .collect()
}

// ----- button actions --------------------------------------------------------

/// "Recover Unsaved Drafts": opens the drafts folder in the file manager
/// (`docs/design/workspace.md#draft-recovery`).
fn open_drafts(_: &mut Window, cx: &mut App) {
    if let Some(dir) = AppState::get(cx)
        .dirs
        .as_ref()
        .map(sumi_config::AppDirs::drafts)
    {
        let _ = std::fs::create_dir_all(&dir);
        cx.open_with_system(&dir);
    }
}

fn clear_recent(_: &mut Window, cx: &mut App) {
    cx.update_global::<AppState, _>(|s, _| {
        s.recent.clear();
        s.save_recent();
    });
    crate::bootstrap::refresh_menus(cx);
}

fn open_theme_folder(_: &mut Window, cx: &mut App) {
    if let Some(dir) = AppState::get(cx)
        .dirs
        .as_ref()
        .map(sumi_config::AppDirs::themes)
    {
        let _ = std::fs::create_dir_all(&dir);
        cx.open_with_system(&dir);
    }
}

fn check_updates(window: &mut Window, cx: &mut App) {
    crate::features::help::run("help.check_updates", window, cx);
}

fn reset_dialogs(_: &mut Window, cx: &mut App) {
    super::update(cx, |p| p.general.dismissed_dialogs.clear());
}

/// Opens `conf/conf.user.json`, creating it from the default template.
fn open_advanced(_: &mut Window, cx: &mut App) {
    if let Some(path) = AppState::get(cx)
        .dirs
        .as_ref()
        .map(sumi_config::AppDirs::conf_user)
    {
        if !path.exists() {
            write_advanced_template(&path);
        }
        cx.open_with_system(&path);
    }
}

/// Restores `conf/conf.user.json` to the default template.
fn reset_advanced(_: &mut Window, cx: &mut App) {
    if let Some(path) = AppState::get(cx)
        .dirs
        .as_ref()
        .map(sumi_config::AppDirs::conf_user)
    {
        write_advanced_template(&path);
    }
}

fn write_advanced_template(path: &std::path::Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, sumi_config::CONF_DEFAULT_JSON);
}

// ----- pages -----------------------------------------------------------------

/// Builds the pages for the current Preferences. `dictionaries` lists the
/// installed spelling dictionaries; `vertical` stacks labels above controls.
pub(crate) fn build_pages(
    dictionaries: &[(String, String)],
    vertical: bool,
    cx: &App,
) -> Vec<Page> {
    let state = AppState::get(cx);
    let p = &state.prefs;
    let has_dirs = state.dirs.is_some();
    let themes: Vec<(String, String)> = state
        .themes
        .list()
        .map(|info| {
            let name = if info.builtin {
                t!(format!("theme.{}", info.id)).to_string()
            } else {
                info.name.clone()
            };
            (info.id.clone(), name)
        })
        .collect();
    let mut spell = localized("editor.spell_check", &["auto", "disabled"]);
    spell.extend(dictionaries.iter().cloned());
    if !spell.iter().any(|(v, _)| *v == p.editor.spell_check) {
        let name = sumi_spell::LanguageTag::parse(&p.editor.spell_check).map_or_else(
            || p.editor.spell_check.clone(),
            |tag| crate::features::spelling::language_name(&tag),
        );
        spell.push((p.editor.spell_check.clone(), name));
    }
    let custom_globs = p.file.file_tree_mode == FileFilterMode::Custom
        || p.file.file_library_mode == FileFilterMode::Custom;
    let forced_remap =
        p.markdown.effective_remap_unicode_punctuation() && !p.markdown.remap_unicode_punctuation;

    let mut pages = vec![
        Page {
            key: "files",
            restart_note: false,
            groups: vec![
                group(
                    "files.startup",
                    vec![
                        choice(
                            "files.startup.mode",
                            STARTUP,
                            |p| p.file.startup,
                            |p, v| {
                                p.file.startup = v;
                            },
                        ),
                        input(
                            "files.startup_folder",
                            |p| p.file.startup_folder.clone().unwrap_or_default(),
                            |p, v| p.file.startup_folder = (!v.trim().is_empty()).then_some(v),
                        )
                        .disabled(p.file.startup != Startup::OpenFolder),
                    ],
                ),
                group(
                    "files.outline",
                    vec![switch(
                        "files.collapsible_outline",
                        |p| p.file.collapsible_outline,
                        |p, v| p.file.collapsible_outline = v,
                    )],
                ),
                group(
                    "files.new_file",
                    vec![input(
                        "files.default_extension",
                        |p| p.file.default_extension.clone(),
                        |p, v| {
                            if !v.trim().is_empty() {
                                p.file.default_extension = v.trim().to_owned();
                            }
                        },
                    )],
                ),
                group(
                    "files.save",
                    vec![
                        switch(
                            "files.auto_save",
                            |p| p.file.auto_save,
                            |p, v| {
                                p.file.auto_save = v;
                            },
                        ),
                        switch(
                            "files.save_on_switch",
                            |p| p.file.effective_save_on_switch(),
                            |p, v| p.file.save_on_switch = v,
                        )
                        .disabled(p.file.auto_save),
                        button("files.recover_drafts", open_drafts).disabled(!has_dirs),
                    ],
                ),
                group(
                    "files.recent",
                    vec![
                        switch(
                            "files.record_recent",
                            |p| p.file.record_recent,
                            |p, v| {
                                p.file.record_recent = v;
                            },
                        ),
                        button("files.clear_recent", clear_recent),
                    ],
                ),
                group(
                    "files.drop",
                    vec![
                        choice(
                            "files.drop_folder",
                            DROP_FOLDER,
                            |p| p.file.drop_folder,
                            |p, v| {
                                p.file.drop_folder = v;
                            },
                        ),
                        choice(
                            "files.drop_markdown",
                            DROP_FOLDER,
                            |p| p.file.drop_markdown,
                            |p, v| p.file.drop_markdown = v,
                        ),
                        choice(
                            "files.drop_importable",
                            DROP_IMPORTABLE,
                            |p| p.file.drop_importable,
                            |p, v| p.file.drop_importable = v,
                        ),
                    ],
                ),
                group(
                    "files.tree",
                    vec![
                        switch(
                            "files.show_hidden_files",
                            |p| p.file.show_hidden_files,
                            |p, v| p.file.show_hidden_files = v,
                        ),
                        choice(
                            "files.file_tree_mode",
                            TREE_MODE,
                            |p| p.file.file_tree_mode,
                            |p, v| p.file.file_tree_mode = v,
                        ),
                        choice(
                            "files.file_library_mode",
                            LIBRARY_MODE,
                            |p| p.file.file_library_mode,
                            |p, v| p.file.file_library_mode = v,
                        ),
                        // Splitting drops a trailing ";", so the text stays
                        // as typed while it is edited.
                        super::text_field::text_item(
                            "files.custom_globs",
                            "custom-globs".to_owned(),
                            Rc::new(|cx| prefs(cx).file.custom_globs.join("; ")),
                            Rc::new(|v, cx| {
                                super::update(cx, |p| {
                                    p.file.custom_globs = v
                                        .split(';')
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(str::to_owned)
                                        .collect();
                                });
                            }),
                        )
                        .description(t!("prefs.files.custom_globs.hint").to_string())
                        .disabled(!custom_globs),
                    ],
                ),
            ],
        },
        Page {
            key: "editor",
            restart_note: true,
            groups: vec![
                group(
                    "editor.indent",
                    vec![
                        choice(
                            "editor.save_indent",
                            SAVE_INDENT,
                            |p| p.editor.save_indent,
                            |p, v| p.editor.save_indent = v,
                        ),
                        switch(
                            "editor.pretty_indent",
                            |p| p.editor.pretty_indent,
                            |p, v| {
                                p.editor.pretty_indent = v;
                            },
                        ),
                    ],
                ),
                group(
                    "editor.pairing",
                    vec![
                        switch(
                            "editor.auto_pair_brackets",
                            |p| p.editor.auto_pair_brackets,
                            |p, v| p.editor.auto_pair_brackets = v,
                        ),
                        switch(
                            "editor.auto_pair_markdown",
                            |p| p.editor.auto_pair_markdown,
                            |p, v| p.editor.auto_pair_markdown = v,
                        ),
                        switch(
                            "editor.emoji_autocomplete",
                            |p| p.editor.emoji_autocomplete,
                            |p, v| p.editor.emoji_autocomplete = v,
                        ),
                    ],
                ),
                group(
                    "editor.live",
                    vec![switch(
                        "editor.show_simple_block_source",
                        |p| p.editor.show_simple_block_source,
                        |p, v| p.editor.show_simple_block_source = v,
                    )],
                ),
                group(
                    "editor.copy",
                    vec![
                        switch(
                            "editor.copy_markdown_as_plain",
                            |p| p.editor.copy_markdown_as_plain,
                            |p, v| p.editor.copy_markdown_as_plain = v,
                        ),
                        switch(
                            "editor.copy_line_without_selection",
                            |p| p.editor.copy_line_without_selection,
                            |p, v| p.editor.copy_line_without_selection = v,
                        ),
                    ],
                ),
                group(
                    "editor.line_ending",
                    vec![choice(
                        "editor.default_line_ending",
                        LINE_ENDING,
                        |p| p.editor.default_line_ending,
                        |p, v| p.editor.default_line_ending = v,
                    )],
                ),
                group(
                    "editor.spelling",
                    vec![
                        str_choice(
                            "editor.spell_check",
                            spell,
                            |p| p.editor.spell_check.clone(),
                            |p, v| p.editor.spell_check = v,
                        )
                        .description(t!("prefs.editor.spell_check.hint").to_string()),
                    ],
                ),
                group(
                    "editor.typewriter",
                    vec![
                        switch(
                            "editor.typewriter_keep_center",
                            |p| p.editor.typewriter_keep_center,
                            |p, v| p.editor.typewriter_keep_center = v,
                        ),
                        switch(
                            "editor.show_mode_exit_button",
                            |p| p.editor.show_mode_exit_button,
                            |p, v| p.editor.show_mode_exit_button = v,
                        ),
                    ],
                ),
            ],
        },
        Page {
            key: "image",
            restart_note: false,
            groups: vec![
                group(
                    "image.insert",
                    vec![
                        choice(
                            "image.insert_action",
                            INSERT_ACTION,
                            |p| p.image.insert_action,
                            |p, v| p.image.insert_action = v,
                        ),
                        input(
                            "image.custom_folder",
                            |p| p.image.custom_folder.clone(),
                            |p, v| p.image.custom_folder = v,
                        )
                        .disabled(p.image.insert_action != ImageInsertAction::CopyToCustomFolder),
                        switch(
                            "image.apply_to_local",
                            |p| p.image.apply_to_local,
                            |p, v| {
                                p.image.apply_to_local = v;
                            },
                        ),
                        switch(
                            "image.apply_to_network",
                            |p| p.image.apply_to_network,
                            |p, v| p.image.apply_to_network = v,
                        ),
                    ],
                ),
                group(
                    "image.syntax",
                    vec![
                        switch(
                            "image.prefer_relative",
                            |p| p.image.prefer_relative,
                            |p, v| p.image.prefer_relative = v,
                        ),
                        switch(
                            "image.add_dot_slash",
                            |p| p.image.add_dot_slash,
                            |p, v| {
                                p.image.add_dot_slash = v;
                            },
                        )
                        .disabled(!p.image.prefer_relative),
                        switch(
                            "image.escape_url",
                            |p| p.image.escape_url,
                            |p, v| {
                                p.image.escape_url = v;
                            },
                        ),
                    ],
                ),
                group(
                    "image.upload",
                    vec![
                        str_choice(
                            "image.upload_service",
                            localized("image.upload_service", &["none", "custom"]),
                            |p| p.image.upload_service.clone(),
                            |p, v| p.image.upload_service = v,
                        ),
                        input(
                            "image.upload_command",
                            |p| p.image.upload_command.clone(),
                            |p, v| p.image.upload_command = v,
                        )
                        .disabled(p.image.upload_service != "custom"),
                        switch(
                            "image.allow_yaml_upload",
                            |p| p.image.allow_yaml_upload,
                            |p, v| p.image.allow_yaml_upload = v,
                        ),
                    ],
                ),
            ],
        },
        Page {
            key: "markdown",
            restart_note: true,
            groups: vec![
                group(
                    "markdown.syntax_prefs",
                    vec![
                        switch(
                            "markdown.strict",
                            |p| p.markdown.strict,
                            |p, v| {
                                p.markdown.strict = v;
                            },
                        ),
                        choice(
                            "markdown.heading_style",
                            HEADING_STYLE,
                            |p| p.markdown.heading_style,
                            |p, v| p.markdown.heading_style = v,
                        ),
                        str_choice(
                            "markdown.bullet",
                            ["-", "+", "*"]
                                .iter()
                                .map(|b| ((*b).to_owned(), (*b).to_owned()))
                                .collect(),
                            |p| p.markdown.bullet.clone(),
                            |p, v| p.markdown.bullet = v,
                        ),
                        choice(
                            "markdown.ordered_numbering",
                            ORDERED,
                            |p| p.markdown.ordered_numbering,
                            |p, v| p.markdown.ordered_numbering = v,
                        ),
                    ],
                ),
                group(
                    "markdown.syntax_support",
                    vec![
                        switch(
                            "markdown.autolink",
                            |p| p.markdown.autolink,
                            |p, v| {
                                p.markdown.autolink = v;
                            },
                        ),
                        switch(
                            "markdown.inline_math",
                            |p| p.markdown.inline_math,
                            |p, v| {
                                p.markdown.inline_math = v;
                            },
                        ),
                        switch(
                            "markdown.subscript",
                            |p| p.markdown.subscript,
                            |p, v| {
                                p.markdown.subscript = v;
                            },
                        ),
                        switch(
                            "markdown.superscript",
                            |p| p.markdown.superscript,
                            |p, v| {
                                p.markdown.superscript = v;
                            },
                        ),
                        switch(
                            "markdown.highlight",
                            |p| p.markdown.highlight,
                            |p, v| {
                                p.markdown.highlight = v;
                            },
                        ),
                        switch(
                            "markdown.callouts",
                            |p| p.markdown.callouts,
                            |p, v| {
                                p.markdown.callouts = v;
                            },
                        ),
                        switch(
                            "markdown.diagrams",
                            |p| p.markdown.diagrams,
                            |p, v| {
                                p.markdown.diagrams = v;
                            },
                        ),
                    ],
                ),
                group(
                    "markdown.smart",
                    vec![
                        str_choice(
                            "markdown.smart_punctuation_timing",
                            localized("markdown.smart_punctuation_timing", &["input", "render"]),
                            |p| p.markdown.smart_punctuation_timing.clone(),
                            |p, v| p.markdown.smart_punctuation_timing = v,
                        ),
                        switch(
                            "markdown.smart_quotes",
                            |p| p.markdown.smart_quotes,
                            |p, v| {
                                p.markdown.smart_quotes = v;
                            },
                        ),
                        input(
                            "markdown.double_quotes",
                            |p| p.markdown.double_quotes.clone(),
                            |p, v| {
                                if v.chars().count() == 2 {
                                    p.markdown.double_quotes = v;
                                }
                            },
                        )
                        .disabled(!p.markdown.smart_quotes),
                        input(
                            "markdown.single_quotes",
                            |p| p.markdown.single_quotes.clone(),
                            |p, v| {
                                if v.chars().count() == 2 {
                                    p.markdown.single_quotes = v;
                                }
                            },
                        )
                        .disabled(!p.markdown.smart_quotes),
                        switch(
                            "markdown.smart_dashes",
                            |p| p.markdown.smart_dashes,
                            |p, v| {
                                p.markdown.smart_dashes = v;
                            },
                        ),
                        str_choice(
                            "markdown.dash_style",
                            localized("markdown.dash_style", &["enEm", "em"]),
                            |p| p.markdown.dash_style.clone(),
                            |p, v| p.markdown.dash_style = v,
                        )
                        .disabled(!p.markdown.smart_dashes),
                        // Converting while typing forces remapping on.
                        switch(
                            "markdown.remap_unicode_punctuation",
                            |p| p.markdown.effective_remap_unicode_punctuation(),
                            |p, v| p.markdown.remap_unicode_punctuation = v,
                        )
                        .disabled(forced_remap),
                    ],
                ),
                group(
                    "markdown.code",
                    vec![
                        switch(
                            "markdown.code_line_numbers",
                            |p| p.markdown.code_line_numbers,
                            |p, v| p.markdown.code_line_numbers = v,
                        ),
                        switch(
                            "markdown.code_wrap",
                            |p| p.markdown.code_wrap,
                            |p, v| {
                                p.markdown.code_wrap = v;
                            },
                        ),
                        switch(
                            "markdown.shift_tab_auto_indent",
                            |p| p.markdown.shift_tab_auto_indent,
                            |p, v| p.markdown.shift_tab_auto_indent = v,
                        ),
                        str_choice(
                            "markdown.code_indent",
                            (2..=5)
                                .map(|n: u8| (n.to_string(), n.to_string()))
                                .collect(),
                            |p| p.markdown.code_indent.to_string(),
                            |p, v| {
                                if let Ok(n) = v.parse() {
                                    p.markdown.code_indent = n;
                                }
                            },
                        ),
                        input(
                            "markdown.default_code_language",
                            |p| p.markdown.default_code_language.clone(),
                            |p, v| p.markdown.default_code_language = v.trim().to_owned(),
                        ),
                        str_choice(
                            "markdown.apply_default_language",
                            localized(
                                "markdown.apply_default_language",
                                &["typing", "menu", "both"],
                            ),
                            |p| p.markdown.apply_default_language.clone(),
                            |p, v| p.markdown.apply_default_language = v,
                        ),
                    ],
                ),
                group(
                    "markdown.math",
                    vec![
                        switch(
                            "markdown.latex_delimiters",
                            |p| p.markdown.latex_delimiters,
                            |p, v| p.markdown.latex_delimiters = v,
                        ),
                        switch(
                            "markdown.code_block_math",
                            |p| p.markdown.code_block_math,
                            |p, v| p.markdown.code_block_math = v,
                        ),
                        switch(
                            "markdown.physics",
                            |p| p.markdown.physics,
                            |p, v| {
                                p.markdown.physics = v;
                            },
                        ),
                        switch(
                            "markdown.legacy_inline_math",
                            |p| p.markdown.legacy_inline_math,
                            |p, v| p.markdown.legacy_inline_math = v,
                        ),
                        choice(
                            "markdown.math_numbering",
                            MATH_NUMBERING,
                            |p| p.markdown.math_numbering,
                            |p, v| p.markdown.math_numbering = v,
                        ),
                        str_choice(
                            "markdown.math_in_html",
                            localized("markdown.math_in_html", &["svg", "latex"]),
                            |p| p.markdown.math_in_html.clone(),
                            |p, v| p.markdown.math_in_html = v,
                        ),
                    ],
                ),
                group(
                    "markdown.whitespace",
                    vec![
                        switch(
                            "markdown.first_line_indent",
                            |p| p.markdown.first_line_indent,
                            |p, v| p.markdown.first_line_indent = v,
                        ),
                        switch(
                            "markdown.visible_br",
                            |p| p.markdown.visible_br,
                            |p, v| {
                                p.markdown.visible_br = v;
                            },
                        ),
                        switch(
                            "markdown.preserve_single_newline",
                            |p| p.markdown.preserve_single_newline,
                            |p, v| p.markdown.preserve_single_newline = v,
                        ),
                        switch(
                            "markdown.export_preserve_single_newline",
                            |p| p.markdown.export_preserve_single_newline,
                            |p, v| p.markdown.export_preserve_single_newline = v,
                        ),
                    ],
                ),
            ],
        },
        super::export::page(p, &themes, cx),
        Page {
            key: "appearance",
            restart_note: false,
            groups: vec![
                group(
                    "appearance.window",
                    vec![
                        choice(
                            "appearance.window_style",
                            WINDOW_STYLE,
                            |p| p.appearance.window_style,
                            |p, v| p.appearance.window_style = v,
                        )
                        .restart(),
                    ],
                ),
                group(
                    "appearance.font",
                    vec![
                        str_choice(
                            "appearance.font_size",
                            std::iter::once((
                                "auto".to_owned(),
                                label("appearance.font_size.auto").to_string(),
                            ))
                            .chain((9..=24).map(|n: u8| (n.to_string(), format!("{n} px"))))
                            .collect(),
                            |p| {
                                p.appearance
                                    .font_size
                                    .map_or_else(|| "auto".to_owned(), |n| n.to_string())
                            },
                            |p, v| p.appearance.font_size = v.parse().ok(),
                        ),
                        str_choice(
                            "appearance.zoom",
                            sumi_config::zoom::ZOOM_LEVELS
                                .iter()
                                .map(|n| (n.to_string(), format!("{n}%")))
                                .collect(),
                            |p| sumi_config::zoom::percent(p.appearance.zoom).to_string(),
                            |p, v| {
                                if let Ok(n) = v.parse() {
                                    p.appearance.zoom = sumi_config::zoom::ratio(n);
                                }
                            },
                        ),
                        switch(
                            "appearance.ctrl_wheel_zoom",
                            |p| p.appearance.ctrl_wheel_zoom,
                            |p, v| p.appearance.ctrl_wheel_zoom = v,
                        ),
                    ],
                ),
                group(
                    "appearance.status_bar",
                    vec![switch(
                        "appearance.show_status_bar",
                        |p| p.appearance.show_status_bar,
                        |p, v| p.appearance.show_status_bar = v,
                    )],
                ),
                group(
                    "appearance.word_count",
                    vec![number(
                        "appearance.reading_speed",
                        (1., 999.),
                        |p| f64::from(p.appearance.reading_speed),
                        |p, v| p.appearance.reading_speed = v.clamp(1., 999.) as u16,
                    )],
                ),
                group(
                    "appearance.toolbar",
                    vec![switch(
                        "appearance.show_toolbar",
                        |p| p.appearance.show_toolbar,
                        |p, v| p.appearance.show_toolbar = v,
                    )],
                ),
                group(
                    "appearance.theme",
                    vec![
                        theme_choice(&themes),
                        switch(
                            "appearance.separate_dark_theme",
                            |p| p.appearance.separate_dark_theme,
                            |p, v| p.appearance.separate_dark_theme = v,
                        ),
                        str_choice(
                            "appearance.dark_theme",
                            themes.clone(),
                            |p| p.appearance.dark_theme.clone(),
                            |p, v| p.appearance.dark_theme = v,
                        )
                        .disabled(!p.appearance.separate_dark_theme),
                        button("appearance.theme_folder", open_theme_folder).disabled(!has_dirs),
                    ],
                ),
            ],
        },
        Page {
            key: "general",
            restart_note: false,
            groups: vec![
                group(
                    "general.language",
                    vec![
                        str_choice(
                            "general.language.choice",
                            vec![
                                (
                                    "system".to_owned(),
                                    label("general.language.choice.system").to_string(),
                                ),
                                ("en-US".to_owned(), "English".to_owned()),
                                ("zh-CN".to_owned(), "简体中文".to_owned()),
                            ],
                            |p| p.general.language.clone(),
                            |p, v| p.general.language = v,
                        )
                        .restart(),
                    ],
                ),
                group(
                    "general.updates",
                    vec![
                        button("general.check_updates", check_updates),
                        switch(
                            "general.auto_check_updates",
                            |p| p.general.auto_check_updates,
                            |p, v| p.general.auto_check_updates = v,
                        ),
                        switch(
                            "general.include_prerelease",
                            |p| p.general.include_prerelease,
                            |p, v| p.general.include_prerelease = v,
                        ),
                    ],
                ),
                group(
                    "general.dialogs",
                    vec![
                        button("general.reset_dialogs", reset_dialogs)
                            .disabled(p.general.dismissed_dialogs.is_empty()),
                    ],
                ),
                group(
                    "general.advanced",
                    vec![
                        switch(
                            "general.debug",
                            |p| p.general.debug,
                            |p, v| {
                                p.general.debug = v;
                            },
                        ),
                        button("general.open_advanced", open_advanced)
                            .restart()
                            .disabled(!has_dirs),
                        button("general.reset_advanced", reset_advanced).disabled(!has_dirs),
                    ],
                ),
            ],
        },
    ];
    for page in &mut pages {
        for group in &mut page.groups {
            for item in std::mem::take(&mut group.items) {
                group.items.push(item.layout(vertical));
            }
        }
    }
    pages
}

/// The theme selection switches the theme at once, through the same entry
/// as the Themes menu.
fn theme_choice(themes: &[(String, String)]) -> Item {
    let key = "appearance.theme_choice";
    let keywords = themes.iter().map(|(_, n)| n.clone().into()).collect();
    let options = themes
        .iter()
        .map(|(id, name)| (id.clone().into(), name.clone().into()))
        .collect();
    let field = SettingField::dropdown(
        options,
        |cx| prefs(cx).appearance.theme.clone().into(),
        |id: SharedString, cx| super::update(cx, |p| p.appearance.theme = id.to_string()),
    )
    .default_value(SharedString::from(sumi_config::DEFAULT_THEME));
    Item {
        key,
        item: SettingItem::new(label(key), field),
        set_bool: None,
    }
    .keywords(keywords)
}
