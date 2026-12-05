//! Effective editing settings from Preferences
//! (`docs/design/product.md#setting-precedence`).

use sumi_config::Preferences;
use sumi_config::prefs::{HeadingStylePref, MathNumbering, OrderedPref};
use sumi_document::{EditSettings, HeadingStyle, OrderedNumbering};
use sumi_editor::RenderSettings;
use sumi_render::code::FenceOptions;
use sumi_render::math::{MathSettings, NumberingMode};
use sumi_syntax::ParseOptions;

/// Maps Preferences onto the editor's derived-rendering settings
/// (`docs/design/rendering.md`).
pub fn render_settings(prefs: &Preferences) -> RenderSettings {
    let m = &prefs.markdown;
    RenderSettings {
        fence: FenceOptions {
            diagrams: m.diagrams,
            code_math: m.code_block_math,
        },
        math: MathSettings {
            numbering: match m.math_numbering {
                MathNumbering::None => NumberingMode::None,
                MathNumbering::Ams => NumberingMode::Ams,
                MathNumbering::All => NumberingMode::All,
            },
            physics: m.physics,
        },
    }
}

/// Maps Preferences onto the document layer's editing settings.
pub fn edit_settings(prefs: &Preferences) -> EditSettings {
    let m = &prefs.markdown;
    let e = &prefs.editor;
    EditSettings {
        parse: ParseOptions {
            strict: m.strict,
            autolink: m.autolink,
            inline_math: m.inline_math,
            latex_delimiters: m.latex_delimiters,
            callouts: m.callouts,
            highlight: m.highlight,
            subscript: m.subscript,
            superscript: m.superscript,
            ..ParseOptions::default()
        },
        auto_pair_brackets: e.auto_pair_brackets,
        auto_pair_markdown: e.auto_pair_markdown,
        bullet: m.bullet.chars().next().unwrap_or('-'),
        ordered_numbering: match m.ordered_numbering {
            OrderedPref::Increment => OrderedNumbering::Increment,
            OrderedPref::Repeat => OrderedNumbering::Repeat,
        },
        heading_style: match m.heading_style {
            HeadingStylePref::Atx => HeadingStyle::Atx,
            HeadingStylePref::AtxClosed => HeadingStyle::AtxClosed,
            HeadingStylePref::Setext | HeadingStylePref::SetextVariable => HeadingStyle::Setext,
        },
        code_indent: usize::from(m.code_indent),
        smart_quotes: m.smart_quotes,
        smart_dashes: m.smart_dashes,
        copy_markdown_as_plain: e.copy_markdown_as_plain,
    }
}

/// UI locale: the Preferences language when set, else the system language;
/// languages without a pack fall back to English
/// (`docs/design/quality.md#internationalization`).
pub fn ui_locale(prefs: &Preferences) -> &'static str {
    let wanted = if matches!(prefs.general.language.as_str(), "" | "auto" | "system") {
        sys_locale::get_locale().unwrap_or_default()
    } else {
        prefs.general.language.clone()
    };
    if wanted.to_ascii_lowercase().starts_with("zh") {
        "zh-CN"
    } else {
        "en-US"
    }
}
