//! The Export page: global export options, the profile list and the fields of
//! the selected profile (`docs/design/export.md#formats-export-profiles`,
//! `#profile-fields`). The model and its rules are `sumi-export`'s
//! [`ExportSettings`], stored in the `export` group of the Preferences.

use super::pages::{Group, Item, Page, group, label};
use super::text_field::text_item;
use crate::features::export::{export_settings, profile_name};
use crate::shell::state::AppState;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::setting::{SettingField, SettingItem};
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
use gpui_kit::{App, Global, IntoElement as _, ParentElement as _, SharedString, Styled as _};
use rust_i18n::t;
use std::path::PathBuf;
use std::rc::Rc;
use sumi_config::Preferences;
use sumi_export::profile::{
    BUILTIN_IDS, DefaultDir, EolOption, ExportProfile, ExportSettings, FootnotePosition,
    HeadingStyleOption, HtmlOptions, HtmlPlainOptions, IMAGE_FONT_SIZE_RANGE, IMAGE_WIDTH_RANGE,
    ImageFontSize, ImageOptions, ImageQuality, Margins, MarkdownDialect, MarkdownOptions,
    PAPER_SIDE_RANGE_MM, PandocTarget, Paper, PdfOptions, ProfileFormat, ProfileTemplate,
    SaveDialog,
};

/// The profile whose fields are shown.
struct Selected(String);

impl Global for Selected {}

fn select(id: String, cx: &mut App) {
    cx.set_global(Selected(id));
    cx.refresh_windows();
}

/// The single write path of the export settings.
fn change(cx: &mut App, f: impl FnOnce(&mut ExportSettings)) {
    super::update(cx, |p| {
        let mut settings = export_settings(p);
        f(&mut settings);
        p.export = settings.to_value();
    });
}

fn change_profile(id: &str, cx: &mut App, f: impl FnOnce(&mut ExportProfile)) {
    change(cx, |s| {
        if let Some(p) = s.profiles.iter_mut().find(|p| p.id == id) {
            f(p);
        }
    });
}

fn settings(cx: &App) -> ExportSettings {
    export_settings(&AppState::get(cx).prefs)
}

// ----- field builders ---------------------------------------------------------

/// Fields of one profile. Getters fall back to a neutral value when the
/// profile has another format; its fields are then not shown.
struct Fields {
    id: String,
    items: Vec<Item>,
}

type Options = Vec<(SharedString, SharedString)>;

impl Fields {
    fn read<T>(id: &str, cx: &App, get: impl Fn(&ExportProfile) -> T, none: T) -> T {
        settings(cx).profile(id).map_or(none, get)
    }

    fn toggle(
        &mut self,
        key: &'static str,
        get: fn(&ExportProfile) -> bool,
        set: fn(&mut ExportProfile, bool),
    ) {
        let (id, write) = (self.id.clone(), self.id.clone());
        let setter: super::pages::BoolSetter =
            Rc::new(move |v, cx| change_profile(&write, cx, |p| set(p, v)));
        let call = setter.clone();
        let field = SettingField::switch(
            move |cx| Self::read(&id, cx, get, false),
            move |v, cx| call(v, cx),
        );
        self.items.push(Item {
            key,
            item: SettingItem::new(label(key), field),
            set_bool: Some(setter),
        });
    }

    /// `set` ignores text that is not a valid value.
    fn text(
        &mut self,
        key: &'static str,
        get: fn(&ExportProfile) -> String,
        set: fn(&mut ExportProfile, &str),
    ) {
        let (id, write) = (self.id.clone(), self.id.clone());
        self.items.push(text_item(
            key,
            format!("{id}-{key}"),
            Rc::new(move |cx| Self::read(&id, cx, get, String::new())),
            Rc::new(move |v, cx| change_profile(&write, cx, |p| set(p, v))),
        ));
    }

    fn pick(
        &mut self,
        key: &'static str,
        options: Options,
        get: fn(&ExportProfile) -> String,
        set: fn(&mut ExportProfile, &str),
    ) {
        let (id, write) = (self.id.clone(), self.id.clone());
        let field = SettingField::dropdown(
            options,
            move |cx| Self::read(&id, cx, get, String::new()).into(),
            move |v: SharedString, cx| change_profile(&write, cx, |p| set(p, &v)),
        );
        self.items.push(Item {
            key,
            item: SettingItem::new(label(key), field),
            set_bool: None,
        });
    }

    fn theme(&mut self, themes: &[(String, String)]) {
        let mut options = vec![(SharedString::default(), label("export.theme.current"))];
        options.extend(
            themes
                .iter()
                .map(|(id, n)| (id.clone().into(), n.clone().into())),
        );
        self.pick(
            "export.theme",
            options,
            |p| theme_slot(&p.format).cloned().unwrap_or_default(),
            |p, v| {
                let theme = (!v.is_empty()).then(|| v.to_owned());
                match &mut p.format {
                    ProfileFormat::Pdf(o) => o.theme = theme,
                    ProfileFormat::Html(o) => o.theme = theme,
                    ProfileFormat::Image(o) => o.theme = theme,
                    _ => {}
                }
            },
        );
    }
}

fn theme_slot(format: &ProfileFormat) -> Option<&String> {
    match format {
        ProfileFormat::Pdf(o) => o.theme.as_ref(),
        ProfileFormat::Html(o) => o.theme.as_ref(),
        ProfileFormat::Image(o) => o.theme.as_ref(),
        _ => None,
    }
}

/// Options labelled `prefs.<key>.<id>`.
fn options(key: &str, ids: &[&'static str]) -> Options {
    ids.iter()
        .map(|id| (SharedString::from(*id), label(&format!("{key}.{id}"))))
        .collect()
}

fn id_of<T: PartialEq>(table: &[(T, &str)], v: &T) -> String {
    table
        .iter()
        .find(|(o, _)| o == v)
        .map_or_else(String::new, |(_, id)| (*id).to_owned())
}

fn from_id<T: Copy>(table: &[(T, &str)], id: &str) -> Option<T> {
    table.iter().find(|(_, o)| *o == id).map(|(v, _)| *v)
}

fn ids<T>(table: &[(T, &'static str)]) -> Vec<&'static str> {
    table.iter().map(|(_, id)| *id).collect()
}

/// Generates the accessors of one format's fields.
macro_rules! accessors {
    ($get:ident, $set:ident, $pattern:pat => $value:ident: $ty:ty) => {
        fn $get<T>(p: &ExportProfile, f: impl FnOnce(&$ty) -> T, none: T) -> T {
            match &p.format {
                $pattern => f($value),
                _ => none,
            }
        }
        fn $set(p: &mut ExportProfile, f: impl FnOnce(&mut $ty)) {
            if let $pattern = &mut p.format {
                f($value);
            }
        }
    };
}

accessors!(pdf, set_pdf, ProfileFormat::Pdf(o) => o: PdfOptions);
accessors!(html, set_html, ProfileFormat::Html(o) => o: HtmlOptions);
accessors!(plain, set_plain, ProfileFormat::HtmlPlain(o) => o: HtmlPlainOptions);
accessors!(image, set_image, ProfileFormat::Image(o) => o: ImageOptions);
accessors!(pandoc, set_pandoc, ProfileFormat::Pandoc(o) => o: sumi_export::profile::PandocOptions);
accessors!(custom, set_custom, ProfileFormat::Custom(o) => o: sumi_export::profile::CustomOptions);

fn markdown<T: Default>(p: &ExportProfile, f: impl FnOnce(&MarkdownOptions) -> T) -> T {
    pandoc(
        p,
        |o| match &o.target {
            PandocTarget::Markdown(m) => f(m),
            _ => T::default(),
        },
        T::default(),
    )
}

fn set_markdown(p: &mut ExportProfile, f: impl FnOnce(&mut MarkdownOptions)) {
    set_pandoc(p, |o| {
        if let PandocTarget::Markdown(m) = &mut o.target {
            f(m);
        }
    });
}

/// One text field of a Pandoc target.
macro_rules! target_text {
    ($fields:expr, $key:literal, $variant:ident, $name:ident) => {
        $fields.text(
            $key,
            |p| {
                pandoc(
                    p,
                    |o| match &o.target {
                        PandocTarget::$variant { $name, .. } => $name.clone(),
                        _ => String::new(),
                    },
                    String::new(),
                )
            },
            |p, v| {
                set_pandoc(p, |o| {
                    if let PandocTarget::$variant { $name, .. } = &mut o.target {
                        *$name = v.trim().to_owned();
                    }
                });
            },
        )
    };
}

const PAPER: &[(Paper, &str)] = &[
    (Paper::A5, "a5"),
    (Paper::A4, "a4"),
    (Paper::A3, "a3"),
    (Paper::Letter, "letter"),
    (Paper::Legal, "legal"),
    (Paper::Tabloid, "tabloid"),
];
const QUALITY: &[(ImageQuality, &str)] = &[
    (ImageQuality::Automatic, "automatic"),
    (ImageQuality::Medium, "medium"),
    (ImageQuality::High, "high"),
    (ImageQuality::Best, "best"),
];
const EOL: &[(EolOption, &str)] = &[
    (EolOption::Native, "native"),
    (EolOption::Lf, "lf"),
    (EolOption::Crlf, "crlf"),
];
const FOOTNOTES: &[(FootnotePosition, &str)] = &[
    (FootnotePosition::Document, "document"),
    (FootnotePosition::Section, "section"),
    (FootnotePosition::Block, "block"),
];
const HEADINGS: &[(HeadingStyleOption, &str)] = &[
    (HeadingStyleOption::Atx, "atx"),
    (HeadingStyleOption::Setext, "setext"),
];
const DIALOGS: &[(SaveDialog, &str)] = &[
    (SaveDialog::None, "none"),
    (SaveDialog::File, "file"),
    (SaveDialog::Folder, "folder"),
];

fn mm(v: &str) -> Option<f32> {
    v.trim()
        .parse::<f32>()
        .ok()
        .filter(|x| x.is_finite() && *x >= 0.)
}

// ----- profile fields ---------------------------------------------------------

fn pdf_fields(f: &mut Fields, o: &PdfOptions, themes: &[(String, String)]) {
    let mut papers = ids(PAPER);
    papers.push("custom");
    f.pick(
        "export.paper",
        options("export.paper", &papers),
        |p| {
            pdf(
                p,
                |o| match o.paper {
                    Paper::Custom { .. } => "custom".to_owned(),
                    paper => id_of(PAPER, &paper),
                },
                String::new(),
            )
        },
        |p, v| {
            set_pdf(p, |o| {
                // "Custom" starts from the size in use.
                let (width, height) = o.paper.size_mm();
                o.paper = from_id(PAPER, v).unwrap_or(Paper::Custom { width, height });
            });
        },
    );
    if matches!(o.paper, Paper::Custom { .. }) {
        f.text(
            "export.paper_width",
            |p| pdf(p, |o| o.paper.size_mm().0.to_string(), String::new()),
            |p, v| {
                if let Some(width) = mm(v).filter(|x| PAPER_SIDE_RANGE_MM.contains(x)) {
                    set_pdf(p, |o| {
                        let height = o.paper.size_mm().1;
                        o.paper = Paper::Custom { width, height };
                    });
                }
            },
        );
        f.text(
            "export.paper_height",
            |p| pdf(p, |o| o.paper.size_mm().1.to_string(), String::new()),
            |p, v| {
                if let Some(height) = mm(v).filter(|x| PAPER_SIDE_RANGE_MM.contains(x)) {
                    set_pdf(p, |o| {
                        let width = o.paper.size_mm().0;
                        o.paper = Paper::Custom { width, height };
                    });
                }
            },
        );
    }
    f.pick(
        "export.margins",
        options("export.margins", &["default", "custom"]),
        |p| {
            pdf(
                p,
                |o| match o.margins {
                    Margins::Default => "default".to_owned(),
                    Margins::Custom { .. } => "custom".to_owned(),
                },
                String::new(),
            )
        },
        |p, v| {
            set_pdf(p, |o| {
                let (top, bottom, left, right) = o.margins.mm();
                o.margins = if v == "custom" {
                    Margins::Custom {
                        top,
                        bottom,
                        left,
                        right,
                    }
                } else {
                    Margins::Default
                };
            });
        },
    );
    if matches!(o.margins, Margins::Custom { .. }) {
        macro_rules! margin {
            ($key:literal, $side:ident) => {
                f.text(
                    $key,
                    |p| {
                        pdf(
                            p,
                            |o| match o.margins {
                                Margins::Custom { $side, .. } => $side.to_string(),
                                Margins::Default => String::new(),
                            },
                            String::new(),
                        )
                    },
                    |p, v| {
                        set_pdf(p, |o| {
                            if let (Margins::Custom { $side, .. }, Some(x)) =
                                (&mut o.margins, mm(v))
                            {
                                *$side = x;
                            }
                        });
                    },
                )
            };
        }
        margin!("export.margin_top", top);
        margin!("export.margin_bottom", bottom);
        margin!("export.margin_left", left);
        margin!("export.margin_right", right);
    }
    f.theme(themes);
    f.toggle(
        "export.page_break",
        |p| pdf(p, |o| o.page_break_top_level, false),
        |p, v| set_pdf(p, |o| o.page_break_top_level = v),
    );
    f.text(
        "export.header",
        |p| pdf(p, |o| o.header.clone(), String::new()),
        |p, v| set_pdf(p, |o| v.clone_into(&mut o.header)),
    );
    f.text(
        "export.footer",
        |p| pdf(p, |o| o.footer.clone(), String::new()),
        |p, v| set_pdf(p, |o| v.clone_into(&mut o.footer)),
    );
    f.text(
        "export.author",
        |p| pdf(p, |o| o.author.clone(), String::new()),
        |p, v| set_pdf(p, |o| v.clone_into(&mut o.author)),
    );
    f.text(
        "export.append_html",
        |p| pdf(p, |o| o.append_html.clone(), String::new()),
        |p, v| set_pdf(p, |o| v.clone_into(&mut o.append_html)),
    );
}

fn html_fields(f: &mut Fields, themes: &[(String, String)]) {
    f.toggle(
        "export.outline_sidebar",
        |p| html(p, |o| o.outline_sidebar, false),
        |p, v| set_html(p, |o| o.outline_sidebar = v),
    );
    f.theme(themes);
    f.text(
        "export.append_head",
        |p| html(p, |o| o.append_head.clone(), String::new()),
        |p, v| set_html(p, |o| v.clone_into(&mut o.append_head)),
    );
    f.text(
        "export.append_body",
        |p| html(p, |o| o.append_body.clone(), String::new()),
        |p, v| set_html(p, |o| v.clone_into(&mut o.append_body)),
    );
}

fn html_plain_fields(f: &mut Fields) {
    f.text(
        "export.append_head",
        |p| plain(p, |o| o.append_head.clone(), String::new()),
        |p, v| set_plain(p, |o| v.clone_into(&mut o.append_head)),
    );
    f.text(
        "export.append_body",
        |p| plain(p, |o| o.append_body.clone(), String::new()),
        |p, v| set_plain(p, |o| v.clone_into(&mut o.append_body)),
    );
}

fn image_fields(f: &mut Fields, o: &ImageOptions, themes: &[(String, String)]) {
    f.text(
        "export.image_width",
        |p| image(p, |o| o.width.to_string(), String::new()),
        |p, v| {
            if let Some(w) = v
                .trim()
                .parse()
                .ok()
                .filter(|w| IMAGE_WIDTH_RANGE.contains(w))
            {
                set_image(p, |o| o.width = w);
            }
        },
    );
    f.pick(
        "export.quality",
        options("export.quality", &ids(QUALITY)),
        |p| image(p, |o| id_of(QUALITY, &o.quality), String::new()),
        |p, v| {
            if let Some(q) = from_id(QUALITY, v) {
                set_image(p, |o| o.quality = q);
            }
        },
    );
    f.pick(
        "export.font_size",
        options("export.font_size", &["custom", "theme"]),
        |p| {
            image(
                p,
                |o| match o.font_size {
                    ImageFontSize::Custom(_) => "custom".to_owned(),
                    ImageFontSize::Theme => "theme".to_owned(),
                },
                String::new(),
            )
        },
        |p, v| {
            set_image(p, |o| {
                if v == "theme" {
                    o.font_size = ImageFontSize::Theme;
                } else if o.font_size == ImageFontSize::Theme {
                    o.font_size = ImageFontSize::default();
                }
            });
        },
    );
    if let ImageFontSize::Custom(_) = o.font_size {
        f.text(
            "export.font_size_px",
            |p| {
                image(
                    p,
                    |o| match o.font_size {
                        ImageFontSize::Custom(n) => n.to_string(),
                        ImageFontSize::Theme => String::new(),
                    },
                    String::new(),
                )
            },
            |p, v| {
                if let Some(n) = mm(v).filter(|n| IMAGE_FONT_SIZE_RANGE.contains(n)) {
                    set_image(p, |o| o.font_size = ImageFontSize::Custom(n));
                }
            },
        );
    }
    f.theme(themes);
}

fn pandoc_fields(f: &mut Fields, target: &PandocTarget) {
    match target {
        PandocTarget::Docx { .. } => {
            target_text!(f, "export.reference_doc", Docx, reference_doc);
        }
        PandocTarget::Odt { .. } => target_text!(f, "export.template", Odt, template),
        PandocTarget::Epub { .. } => {
            target_text!(f, "export.css", Epub, css);
            f.pick(
                "export.chapter_level",
                (1..=6)
                    .map(|n: u8| (n.to_string().into(), n.to_string().into()))
                    .collect(),
                |p| {
                    pandoc(
                        p,
                        |o| match &o.target {
                            PandocTarget::Epub { chapter_level, .. } => chapter_level.to_string(),
                            _ => String::new(),
                        },
                        String::new(),
                    )
                },
                |p, v| {
                    set_pandoc(p, |o| {
                        if let (PandocTarget::Epub { chapter_level, .. }, Ok(n)) =
                            (&mut o.target, v.parse())
                        {
                            *chapter_level = n;
                        }
                    });
                },
            );
        }
        PandocTarget::PdfLatex { .. } => {
            target_text!(f, "export.engine", PdfLatex, engine);
            target_text!(f, "export.template", PdfLatex, template);
            target_text!(f, "export.author", PdfLatex, author);
        }
        PandocTarget::Markdown(m) => markdown_fields(f, m),
        PandocTarget::Generic { .. } => {
            target_text!(f, "export.writer", Generic, writer);
            target_text!(f, "export.extension", Generic, extension);
        }
        PandocTarget::Rtf
        | PandocTarget::Latex
        | PandocTarget::MediaWiki
        | PandocTarget::Rst
        | PandocTarget::Textile
        | PandocTarget::Opml
        | PandocTarget::Native => {}
    }
    f.text(
        "export.extra_args",
        |p| pandoc(p, |o| o.extra_args.clone(), String::new()),
        |p, v| set_pandoc(p, |o| v.clone_into(&mut o.extra_args)),
    );
}

fn markdown_fields(f: &mut Fields, m: &MarkdownOptions) {
    f.pick(
        "export.dialect",
        MarkdownDialect::ALL
            .iter()
            .map(|d| (d.pandoc_name().into(), d.label().into()))
            .collect(),
        |p| markdown(p, |m| m.dialect.pandoc_name().to_owned()),
        |p, v| {
            if let Some(d) = MarkdownDialect::ALL.iter().find(|d| d.pandoc_name() == v) {
                set_markdown(p, |m| m.dialect = *d);
            }
        },
    );
    f.toggle(
        "export.hard_wrap",
        |p| markdown(p, |m| m.hard_wrap),
        |p, v| set_markdown(p, |m| m.hard_wrap = v),
    );
    if m.hard_wrap {
        f.text(
            "export.columns",
            |p| markdown(p, |m| m.columns.to_string()),
            |p, v| {
                if let Some(n) = v.trim().parse().ok().filter(|n| *n > 0) {
                    set_markdown(p, |m| m.columns = n);
                }
            },
        );
    }
    f.pick(
        "export.line_ending",
        options("export.line_ending", &ids(EOL)),
        |p| markdown(p, |m| id_of(EOL, &m.line_ending)),
        |p, v| {
            if let Some(e) = from_id(EOL, v) {
                set_markdown(p, |m| m.line_ending = e);
            }
        },
    );
    f.pick(
        "export.indentation",
        (1..=8)
            .map(|n: u8| (n.to_string().into(), n.to_string().into()))
            .collect(),
        |p| markdown(p, |m| m.indentation.to_string()),
        |p, v| {
            if let Ok(n) = v.parse() {
                set_markdown(p, |m| m.indentation = n);
            }
        },
    );
    f.toggle(
        "export.ascii_only",
        |p| markdown(p, |m| m.ascii_only),
        |p, v| set_markdown(p, |m| m.ascii_only = v),
    );
    f.toggle(
        "export.reference_links",
        |p| markdown(p, |m| m.reference_links),
        |p, v| set_markdown(p, |m| m.reference_links = v),
    );
    f.pick(
        "export.footnotes",
        options("export.footnotes", &ids(FOOTNOTES)),
        |p| markdown(p, |m| id_of(FOOTNOTES, &m.footnote_position)),
        |p, v| {
            if let Some(n) = from_id(FOOTNOTES, v) {
                set_markdown(p, |m| m.footnote_position = n);
            }
        },
    );
    f.pick(
        "export.heading_style",
        options("export.heading_style", &ids(HEADINGS)),
        |p| markdown(p, |m| id_of(HEADINGS, &m.heading_style)),
        |p, v| {
            if let Some(h) = from_id(HEADINGS, v) {
                set_markdown(p, |m| m.heading_style = h);
            }
        },
    );
    f.toggle(
        "export.webtex",
        |p| markdown(p, |m| m.webtex),
        |p, v| set_markdown(p, |m| m.webtex = v),
    );
}

fn custom_fields(f: &mut Fields, dialog: SaveDialog) {
    f.text(
        "export.command",
        |p| custom(p, |o| o.command.clone(), String::new()),
        |p, v| set_custom(p, |o| v.clone_into(&mut o.command)),
    );
    f.pick(
        "export.dialog",
        options("export.dialog", &ids(DIALOGS)),
        |p| custom(p, |o| id_of(DIALOGS, &o.dialog), String::new()),
        |p, v| {
            if let Some(d) = from_id(DIALOGS, v) {
                set_custom(p, |o| o.dialog = d);
            }
        },
    );
    if dialog == SaveDialog::File {
        f.text(
            "export.extension",
            |p| custom(p, |o| o.extension.clone(), String::new()),
            |p, v| set_custom(p, |o| v.trim().clone_into(&mut o.extension)),
        );
    }
}

fn after_fields(f: &mut Fields) {
    f.pick(
        "export.after.open_location",
        options("export.after.open_location", &["inherit", "on", "off"]),
        |p| {
            match p.after.open_location {
                None => "inherit",
                Some(true) => "on",
                Some(false) => "off",
            }
            .to_owned()
        },
        |p, v| {
            p.after.open_location = match v {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            };
        },
    );
    f.toggle(
        "export.after.open_file",
        |p| p.after.open_file,
        |p, v| p.after.open_file = v,
    );
    f.text(
        "export.after.run_command",
        |p| p.after.run_command.clone(),
        |p, v| v.clone_into(&mut p.after.run_command),
    );
    f.toggle(
        "export.after.show_output",
        |p| p.after.show_command_output,
        |p, v| p.after.show_command_output = v,
    );
}

// ----- page -------------------------------------------------------------------

fn global_group(s: &ExportSettings) -> Group {
    let bool_item = |key: &'static str,
                     get: fn(&ExportSettings) -> bool,
                     set: fn(&mut ExportSettings, bool)| {
        let setter: super::pages::BoolSetter = Rc::new(move |v, cx| change(cx, |s| set(s, v)));
        let call = setter.clone();
        let field = SettingField::switch(move |cx| get(&settings(cx)), move |v, cx| call(v, cx));
        Item {
            key,
            item: SettingItem::new(label(key), field),
            set_bool: Some(setter),
        }
    };
    let dir = SettingField::dropdown(
        options(
            "export.default_dir",
            &["automatic", "sameAsSource", "custom"],
        ),
        |cx| {
            match settings(cx).default_dir {
                DefaultDir::Automatic => "automatic",
                DefaultDir::SameAsSource => "sameAsSource",
                DefaultDir::Custom(_) => "custom",
            }
            .into()
        },
        |v: SharedString, cx| {
            change(cx, |s| {
                s.default_dir = match (v.as_ref(), &s.default_dir) {
                    ("custom", DefaultDir::Custom(p)) => DefaultDir::Custom(p.clone()),
                    ("custom", _) => DefaultDir::Custom(PathBuf::new()),
                    ("sameAsSource", _) => DefaultDir::SameAsSource,
                    _ => DefaultDir::Automatic,
                };
            });
        },
    );
    group(
        "export.global",
        vec![
            Item {
                key: "export.default_dir",
                item: SettingItem::new(label("export.default_dir"), dir),
                set_bool: None,
            },
            text_item(
                "export.custom_dir",
                "export-dir".to_owned(),
                Rc::new(|cx| match settings(cx).default_dir {
                    DefaultDir::Custom(p) => p.display().to_string(),
                    _ => String::new(),
                }),
                Rc::new(|v, cx| {
                    change(cx, |s| {
                        if let DefaultDir::Custom(p) = &mut s.default_dir {
                            *p = PathBuf::from(v.trim());
                        }
                    });
                }),
            )
            .disabled(!matches!(s.default_dir, DefaultDir::Custom(_))),
            text_item(
                "export.pandoc_path",
                "export-pandoc".to_owned(),
                Rc::new(|cx| {
                    settings(cx)
                        .pandoc_path
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
                }),
                Rc::new(|v, cx| {
                    let path = v.trim();
                    change(cx, |s| {
                        s.pandoc_path = (!path.is_empty()).then(|| path.into());
                    });
                }),
            )
            .description(t!("prefs.export.pandoc_path.hint").to_string()),
            bool_item(
                "export.open_location",
                |s| s.open_location_after_export,
                |s, v| s.open_location_after_export = v,
            ),
            bool_item(
                "export.read_yaml",
                |s| s.read_yaml_overrides,
                |s, v| s.read_yaml_overrides = v,
            ),
        ],
    )
}

/// Adds a profile from a template and selects it.
fn add(template: ProfileTemplate, cx: &mut App) {
    let mut id = String::new();
    change(cx, |s| id = s.add_profile(template));
    select(id, cx);
}

/// Removes a user profile and selects its neighbor.
fn remove(id: &str, cx: &mut App) {
    let list = settings(cx).profiles;
    let at = list.iter().position(|p| p.id == id).unwrap_or_default();
    change(cx, |s| {
        let _ = s.remove_profile(id);
    });
    let list = settings(cx).profiles;
    if let Some(p) = list.get(at.min(list.len().saturating_sub(1))) {
        select(p.id.clone(), cx);
    }
}

fn list_group(s: &ExportSettings, current: &ExportProfile) -> Group {
    let options: Options = s
        .profiles
        .iter()
        .map(|p| (p.id.clone().into(), profile_name(p).into()))
        .collect();
    let id: SharedString = current.id.clone().into();
    let builtin = current.is_builtin();
    let index = s.profiles.iter().position(|p| p.id == current.id);
    let position = index.and_then(|i| i.checked_sub(BUILTIN_IDS.len()));
    let count = s.profiles.len() - BUILTIN_IDS.len();
    let shown = id.clone();
    let picker = SettingField::dropdown(
        options,
        move |_| shown.clone(),
        |v: SharedString, cx| select(v.to_string(), cx),
    );
    let actions = SettingField::render(move |_, _, _| {
        let button = |name: &'static str, enabled: bool| {
            Button::new(name)
                .outline()
                .small()
                .label(label(name))
                .disabled(!enabled)
        };
        let (up, down, gone) = (id.clone(), id.clone(), id.clone());
        let at = position.unwrap_or_default();
        h_flex()
            .gap_1()
            .child(
                button("export.add", true)
                    .dropdown_caret(true)
                    .dropdown_menu(|menu, _, _| {
                        ProfileTemplate::all().into_iter().fold(
                            menu.scrollable(true),
                            |menu, template| {
                                menu.item(
                                    PopupMenuItem::new(template.name())
                                        .on_click(move |_, _, cx| add(template, cx)),
                                )
                            },
                        )
                    }),
            )
            .child(button("export.remove", !builtin).on_click(move |_, _, cx| remove(&gone, cx)))
            .child(
                button("export.move_up", !builtin && at > 0).on_click(move |_, _, cx| {
                    change(cx, |s| {
                        let _ = s.move_profile(&up, at.saturating_sub(1));
                    });
                }),
            )
            .child(
                button("export.move_down", !builtin && at + 1 < count).on_click(move |_, _, cx| {
                    change(cx, |s| {
                        let _ = s.move_profile(&down, at + 1);
                    });
                }),
            )
            .into_any_element()
    });
    let (name, rename) = (current.id.clone(), current.id.clone());
    group(
        "export.profiles",
        vec![
            Item {
                key: "export.profile",
                item: SettingItem::new(label("export.profile"), picker),
                set_bool: None,
            },
            Item {
                key: "export.list",
                item: SettingItem::new(label("export.list"), actions),
                set_bool: None,
            },
            text_item(
                "export.name",
                format!("{name}-name"),
                Rc::new(move |cx| {
                    settings(cx)
                        .profile(&name)
                        .map(profile_name)
                        .unwrap_or_default()
                }),
                Rc::new(move |v, cx| {
                    change(cx, |s| {
                        let _ = s.rename_profile(&rename, v);
                    });
                }),
            )
            .disabled(builtin),
        ],
    )
}

/// The Export page.
pub(super) fn page(prefs: &Preferences, themes: &[(String, String)], cx: &App) -> Page {
    let s = export_settings(prefs);
    let selected = cx.try_global::<Selected>().map(|g| g.0.as_str());
    let Some(current) = selected
        .and_then(|id| s.profile(id))
        .or_else(|| s.profiles.first())
    else {
        return Page {
            key: "export",
            restart_note: false,
            groups: vec![global_group(&s)],
        };
    };
    let fields = || Fields {
        id: current.id.clone(),
        items: Vec::new(),
    };
    let mut format = fields();
    match &current.format {
        ProfileFormat::Pdf(o) => pdf_fields(&mut format, o, themes),
        ProfileFormat::Html(_) => html_fields(&mut format, themes),
        ProfileFormat::HtmlPlain(_) => html_plain_fields(&mut format),
        ProfileFormat::Image(o) => image_fields(&mut format, o, themes),
        ProfileFormat::Pandoc(o) => pandoc_fields(&mut format, &o.target),
        ProfileFormat::Custom(o) => custom_fields(&mut format, o.dialog),
    }
    let mut after = fields();
    after_fields(&mut after);
    Page {
        key: "export",
        restart_note: false,
        groups: vec![
            global_group(&s),
            list_group(&s, current),
            group("export.fields", format.items),
            group("export.after", after.items),
        ],
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::super::{PreferencesWindow, open_export};
    use super::{Item, add, change, page, remove, select, settings};
    use crate::shell::state::AppState;
    use gpui_kit::{App, TestAppContext};
    use sumi_export::profile::{ExportProfile, ProfileFormat, ProfileTemplate};

    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(AppState::for_test(None));
        });
    }

    fn items(cx: &App) -> Vec<Item> {
        let page = page(&AppState::get(cx).prefs, &[], cx);
        page.groups.into_iter().flat_map(|g| g.items).collect()
    }

    fn keys(cx: &App) -> Vec<&'static str> {
        items(cx).iter().map(|i| i.key).collect()
    }

    #[gpui_kit::test]
    fn every_template_has_fields_that_draw_and_save(cx: &mut TestAppContext) {
        init(cx);
        let (_, vcx) = cx.add_window_view(PreferencesWindow::new);
        vcx.update(|_, cx| open_export(cx));
        for template in ProfileTemplate::all() {
            vcx.update(|_, cx| add(template, cx));
            vcx.run_until_parked();
            vcx.update(|_, cx| {
                let added = settings(cx).profiles.last().cloned().unwrap();
                assert_eq!(added.format, template.format());
                assert!(keys(cx).contains(&"export.after.run_command"));
                assert!(
                    items(cx)
                        .iter()
                        .all(|i| { !super::label(i.key).starts_with("prefs.") })
                );
            });
        }
    }

    #[gpui_kit::test]
    fn switches_write_the_selected_profile(cx: &mut TestAppContext) {
        init(cx);
        cx.update(|cx| {
            select("pdf".into(), cx);
            let set = |key: &str, cx: &mut App| {
                let item = items(cx).into_iter().find(|i| i.key == key).unwrap();
                item.set_bool.unwrap()(true, cx);
            };
            set("export.page_break", cx);
            set("export.read_yaml", cx);
            set("export.after.open_file", cx);
            let s = settings(cx);
            assert!(s.read_yaml_overrides);
            let pdf = s.profile("pdf").unwrap();
            assert!(pdf.after.open_file);
            assert!(matches!(&pdf.format, ProfileFormat::Pdf(o) if o.page_break_top_level));
            assert!(!s.profile("html").unwrap().after.open_file);
            // Fields that depend on a choice appear with it.
            assert!(!keys(cx).contains(&"export.margin_top"));
            change(cx, |s| {
                let ExportProfile { format, .. } = &mut s.profiles[0];
                if let ProfileFormat::Pdf(o) = format {
                    o.margins = sumi_export::profile::Margins::Custom {
                        top: 1.,
                        bottom: 2.,
                        left: 3.,
                        right: 4.,
                    };
                }
            });
            assert!(keys(cx).contains(&"export.margin_top"));
        });
    }

    #[gpui_kit::test]
    fn removing_selects_a_neighbor_and_updates_the_menu(cx: &mut TestAppContext) {
        init(cx);
        cx.update(|cx| {
            let last = settings(cx).profiles.last().cloned().unwrap();
            select(last.id.clone(), cx);
            remove(&last.id, cx);
            let s = settings(cx);
            assert!(s.profile(&last.id).is_none());
            let now = &s.profiles.last().unwrap().id;
            assert_eq!(&cx.global::<super::Selected>().0, now);
            let menu = crate::features::export::menu_profiles(&AppState::get(cx).prefs);
            assert!(menu.iter().all(|(id, _)| *id != last.id));
        });
    }

    /// The long pages draw at every scroll position.
    #[gpui_kit::test]
    fn pages_scroll(cx: &mut TestAppContext) {
        init(cx);
        let (view, vcx) = cx.add_window_view(PreferencesWindow::new);
        for key in ["files", "markdown", "export"] {
            vcx.update(|window, cx| view.update(cx, |v, cx| v.show_page(key, window, cx)));
            vcx.run_until_parked();
            for dy in [-300., -300., -900., 5000.] {
                vcx.simulate_event(gpui_kit::ScrollEvent {
                    position: gpui_kit::point(gpui_kit::px(700.), gpui_kit::px(400.)),
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                        gpui_kit::px(0.),
                        gpui_kit::px(dy),
                    )),
                    ..Default::default()
                });
                vcx.run_until_parked();
            }
        }
    }
}
