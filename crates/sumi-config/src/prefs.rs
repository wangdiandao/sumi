//! Global preferences with product defaults
//! (`docs/design/product.md#default-state`, `docs/design/settings.md#settings-each-group-interface-order`).

use serde::{Deserialize, Serialize};

/// "On launch" behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Startup {
    /// Open a new file (default).
    #[default]
    NewFile,
    /// Restore the last closed folder.
    RestoreFolder,
    /// Restore the last closed files and folder.
    RestoreAll,
    /// Open a specific folder.
    OpenFolder,
}

/// Action when a folder is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DropAction {
    /// Open (folder as workspace, Markdown file as document).
    #[default]
    Open,
    /// Import through Pandoc.
    Import,
    /// Insert a link.
    InsertLink,
}

/// File tree / library display mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FileFilterMode {
    /// Markdown and plain text (default).
    #[default]
    Supported,
    /// Custom glob rules.
    Custom,
    /// All files (file tree only).
    All,
}

/// "File" group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilePrefs {
    /// On launch.
    pub startup: Startup,
    /// Folder for [`Startup::OpenFolder`].
    pub startup_folder: Option<String>,
    /// Collapsible outline in the sidebar (default off = flat).
    pub collapsible_outline: bool,
    /// New file extension (`.md`).
    pub default_extension: String,
    /// Auto save (default off).
    pub auto_save: bool,
    /// Save without asking when switching files in the sidebar.
    pub save_on_switch: bool,
    /// Record recent files and folders.
    pub record_recent: bool,
    /// Dropping a folder.
    pub drop_folder: DropAction,
    /// Dropping a Markdown file.
    pub drop_markdown: DropAction,
    /// Dropping an importable file.
    pub drop_importable: DropAction,
    /// Show hidden files/folders.
    pub show_hidden_files: bool,
    /// File tree mode.
    pub file_tree_mode: FileFilterMode,
    /// File library (article list) mode.
    pub file_library_mode: FileFilterMode,
    /// Custom glob rules (`!` prefix excludes).
    pub custom_globs: Vec<String>,
}

impl Default for FilePrefs {
    fn default() -> Self {
        Self {
            startup: Startup::NewFile,
            startup_folder: None,
            collapsible_outline: false,
            default_extension: ".md".into(),
            auto_save: false,
            save_on_switch: false,
            record_recent: true,
            drop_folder: DropAction::Open,
            drop_markdown: DropAction::Open,
            drop_importable: DropAction::Import,
            show_hidden_files: false,
            file_tree_mode: FileFilterMode::Supported,
            file_library_mode: FileFilterMode::Supported,
            custom_globs: Vec::new(),
        }
    }
}

impl FilePrefs {
    /// Auto save forces "save on switch" on.
    #[must_use]
    pub fn effective_save_on_switch(&self) -> bool {
        self.auto_save || self.save_on_switch
    }
}

/// List indentation used when saving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SaveIndent {
    /// Automatic (usually 2).
    #[default]
    Auto,
    /// 2 spaces.
    Two,
    /// 3 spaces.
    Three,
    /// 4 spaces.
    Four,
    /// 5 spaces.
    Five,
    /// Tab.
    Tab,
}

/// Line-ending preference for new files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LineEndingPref {
    /// `\r\n`
    Crlf,
    /// `\n`
    Lf,
}

impl LineEndingPref {
    /// CRLF on Windows, LF elsewhere.
    #[must_use]
    pub fn platform_default() -> Self {
        if cfg!(windows) { Self::Crlf } else { Self::Lf }
    }
}

/// "Editor" group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EditorPrefs {
    /// Indent size on save.
    pub save_indent: SaveIndent,
    /// Prettify indentation.
    pub pretty_indent: bool,
    /// Auto-pair brackets and quotes.
    pub auto_pair_brackets: bool,
    /// Auto-pair common Markdown syntax.
    pub auto_pair_markdown: bool,
    /// Emoji autocomplete.
    pub emoji_autocomplete: bool,
    /// Live render: show source of simple blocks when focused.
    pub show_simple_block_source: bool,
    /// Copy Markdown source as plain text.
    pub copy_markdown_as_plain: bool,
    /// Copy/cut whole line without selection.
    pub copy_line_without_selection: bool,
    /// Default line ending for new files.
    pub default_line_ending: LineEndingPref,
    /// Spell check: `auto`, `disabled` or a language tag.
    pub spell_check: String,
    /// Typewriter mode keeps the caret centered.
    pub typewriter_keep_center: bool,
    /// Show the button that exits typewriter/focus mode.
    pub show_mode_exit_button: bool,
}

impl Default for EditorPrefs {
    fn default() -> Self {
        Self {
            save_indent: SaveIndent::Auto,
            pretty_indent: false,
            auto_pair_brackets: true,
            auto_pair_markdown: false,
            emoji_autocomplete: true,
            show_simple_block_source: false,
            copy_markdown_as_plain: true,
            copy_line_without_selection: false,
            default_line_ending: LineEndingPref::platform_default(),
            spell_check: "auto".into(),
            typewriter_keep_center: true,
            show_mode_exit_button: true,
        }
    }
}

/// "When inserting images…".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ImageInsertAction {
    /// No special action (keep the original path).
    #[default]
    None,
    /// Copy to the current folder.
    CopyToCurrentFolder,
    /// Copy to `./assets`.
    CopyToAssets,
    /// Copy to `./${filename}.assets`.
    CopyToFilenameAssets,
    /// Copy to a custom folder template.
    CopyToCustomFolder,
    /// Upload with the configured service.
    Upload,
}

/// "Image" group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImagePrefs {
    /// Insert action.
    pub insert_action: ImageInsertAction,
    /// Folder template for [`ImageInsertAction::CopyToCustomFolder`].
    pub custom_folder: String,
    /// Apply to local images.
    pub apply_to_local: bool,
    /// Apply to network images.
    pub apply_to_network: bool,
    /// Prefer relative paths.
    pub prefer_relative: bool,
    /// Add `./` to relative paths.
    pub add_dot_slash: bool,
    /// Escape image URLs on insert.
    pub escape_url: bool,
    /// Upload service: `none` or `custom`.
    pub upload_service: String,
    /// Custom upload command (user-configured only).
    pub upload_command: String,
    /// Allow automatic upload driven by YAML.
    pub allow_yaml_upload: bool,
}

impl Default for ImagePrefs {
    fn default() -> Self {
        Self {
            insert_action: ImageInsertAction::None,
            custom_folder: "./${filename}.assets".into(),
            apply_to_local: true,
            apply_to_network: false,
            prefer_relative: false,
            add_dot_slash: false,
            escape_url: false,
            upload_service: "none".into(),
            upload_command: String::new(),
            allow_yaml_upload: false,
        }
    }
}

/// Heading style for new headings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HeadingStylePref {
    /// `# Title`
    #[default]
    Atx,
    /// `# Title #`
    AtxClosed,
    /// Underlined.
    Setext,
    /// Underline of variable width.
    SetextVariable,
}

/// Ordered list numbering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum OrderedPref {
    /// `1. 2. 3.`
    #[default]
    Increment,
    /// `1. 1. 1.`
    Repeat,
}

/// Math equation numbering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MathNumbering {
    /// No automatic numbering (default).
    #[default]
    None,
    /// AMS environments only.
    Ams,
    /// All display math.
    All,
}

/// "Markdown" group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[allow(clippy::struct_excessive_bools)]
pub struct MarkdownPrefs {
    /// Strict mode.
    pub strict: bool,
    /// Heading style.
    pub heading_style: HeadingStylePref,
    /// Bullet for new lists (`-`, `+`, `*`).
    pub bullet: String,
    /// Ordered numbering.
    pub ordered_numbering: OrderedPref,
    /// Autolinks.
    pub autolink: bool,
    /// Inline math.
    pub inline_math: bool,
    /// Subscript.
    pub subscript: bool,
    /// Superscript.
    pub superscript: bool,
    /// Highlight.
    pub highlight: bool,
    /// GitHub-style alerts.
    pub callouts: bool,
    /// Diagrams (sequence, flow, mermaid).
    pub diagrams: bool,
    /// Convert smart punctuation while typing (`input`) or when rendering (`render`).
    pub smart_punctuation_timing: String,
    /// Smart quotes.
    pub smart_quotes: bool,
    /// Double quote pair.
    pub double_quotes: String,
    /// Single quote pair.
    pub single_quotes: String,
    /// Smart dashes.
    pub smart_dashes: bool,
    /// `--`/`---` → en/em (`enEm`) or both em (`em`).
    pub dash_style: String,
    /// Remap Unicode punctuation when parsing.
    pub remap_unicode_punctuation: bool,
    /// Code line numbers.
    pub code_line_numbers: bool,
    /// Code soft wrap.
    pub code_wrap: bool,
    /// Shift+Tab auto-indents selected code.
    pub shift_tab_auto_indent: bool,
    /// Code indent size (2–5).
    pub code_indent: u8,
    /// Default code language (empty = none, `lastUsed`, or a language name).
    pub default_code_language: String,
    /// When to apply the default language: `typing`, `menu`, `both`.
    pub apply_default_language: String,
    /// `\(\)` / `\[\]` delimiters.
    pub latex_delimiters: bool,
    /// ```` ```math ```` blocks.
    pub code_block_math: bool,
    /// physics macro package.
    pub physics: bool,
    /// Legacy inline math rules.
    pub legacy_inline_math: bool,
    /// Equation numbering.
    pub math_numbering: MathNumbering,
    /// Math in copied/unstyled HTML: `svg` or `latex`.
    pub math_in_html: String,
    /// First-line paragraph indent.
    pub first_line_indent: bool,
    /// Visible `<br/>`.
    pub visible_br: bool,
    /// Keep consecutive whitespace and single newlines while editing.
    pub preserve_single_newline: bool,
    /// Keep single newlines in export/print.
    pub export_preserve_single_newline: bool,
}

impl Default for MarkdownPrefs {
    fn default() -> Self {
        Self {
            strict: true,
            heading_style: HeadingStylePref::Atx,
            bullet: "-".into(),
            ordered_numbering: OrderedPref::Increment,
            autolink: true,
            inline_math: false,
            subscript: false,
            superscript: false,
            highlight: false,
            callouts: false,
            diagrams: false,
            smart_punctuation_timing: "input".into(),
            smart_quotes: false,
            double_quotes: "“”".into(),
            single_quotes: "‘’".into(),
            smart_dashes: false,
            dash_style: "enEm".into(),
            remap_unicode_punctuation: false,
            code_line_numbers: false,
            code_wrap: true,
            shift_tab_auto_indent: false,
            code_indent: 4,
            default_code_language: String::new(),
            apply_default_language: "typing".into(),
            latex_delimiters: true,
            code_block_math: false,
            physics: false,
            legacy_inline_math: false,
            math_numbering: MathNumbering::None,
            math_in_html: "svg".into(),
            first_line_indent: false,
            visible_br: true,
            preserve_single_newline: true,
            export_preserve_single_newline: true,
        }
    }
}

impl MarkdownPrefs {
    /// Remapping is forced on when smart punctuation converts at input time.
    #[must_use]
    pub fn effective_remap_unicode_punctuation(&self) -> bool {
        self.remap_unicode_punctuation
            || ((self.smart_quotes || self.smart_dashes)
                && self.smart_punctuation_timing == "input")
    }
}

/// Window style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum WindowStyle {
    /// System title bar + menu bar (default on Windows/Linux).
    #[default]
    Classic,
    /// Self-drawn title area.
    Unibody,
}

/// "Appearance" group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppearancePrefs {
    /// Window style (restart required).
    pub window_style: WindowStyle,
    /// Body font size in px; `None` = automatic (theme).
    pub font_size: Option<u8>,
    /// Interface zoom (0.57–2.98).
    pub zoom: f32,
    /// Ctrl+wheel zoom.
    pub ctrl_wheel_zoom: bool,
    /// Show status bar.
    pub show_status_bar: bool,
    /// Reading speed (words/minute, 1–999).
    pub reading_speed: u16,
    /// Show editor toolbar.
    pub show_toolbar: bool,
    /// Theme ID.
    pub theme: String,
    /// Use a separate theme in dark mode.
    pub separate_dark_theme: bool,
    /// Dark-mode theme ID.
    pub dark_theme: String,
}

impl Default for AppearancePrefs {
    fn default() -> Self {
        Self {
            window_style: WindowStyle::Classic,
            font_size: None,
            zoom: 1.0,
            ctrl_wheel_zoom: false,
            show_status_bar: true,
            reading_speed: 382,
            show_toolbar: false,
            theme: crate::DEFAULT_THEME.into(),
            separate_dark_theme: false,
            dark_theme: "moye".into(),
        }
    }
}

impl Eq for AppearancePrefs {}

impl AppearancePrefs {
    /// The theme ID for the system appearance (`docs/design/interface.md#dark-mode`):
    /// the dark-mode theme when "Use separate theme in dark mode" is on and
    /// the system is dark, otherwise the selected theme.
    #[must_use]
    pub fn theme_for(&self, system_dark: bool) -> &str {
        if system_dark && self.separate_dark_theme {
            &self.dark_theme
        } else {
            &self.theme
        }
    }
}

/// "General" group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeneralPrefs {
    /// UI language (`system` or a locale such as `zh-CN`).
    pub language: String,
    /// Automatically check for updates.
    pub auto_check_updates: bool,
    /// Include pre-releases.
    pub include_prerelease: bool,
    /// Debug mode (enables the UI inspector).
    pub debug: bool,
    /// Version to skip in update prompts.
    pub skipped_version: Option<String>,
    /// Dialog warnings the user dismissed.
    pub dismissed_dialogs: Vec<String>,
}

impl Default for GeneralPrefs {
    fn default() -> Self {
        Self {
            language: "system".into(),
            auto_check_updates: true,
            include_prerelease: false,
            debug: false,
            skipped_version: None,
            dismissed_dialogs: Vec::new(),
        }
    }
}

/// All global preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    /// Settings schema version (for migrations).
    pub version: u32,
    /// File group.
    pub file: FilePrefs,
    /// Editor group.
    pub editor: EditorPrefs,
    /// Image group.
    pub image: ImagePrefs,
    /// Markdown group.
    pub markdown: MarkdownPrefs,
    /// Export profiles (owned by `sumi-export`, stored verbatim).
    pub export: serde_json::Value,
    /// Appearance group.
    pub appearance: AppearancePrefs,
    /// General group.
    pub general: GeneralPrefs,
}

impl Preferences {
    /// Clamps numeric ranges and repairs invalid enumerated strings.
    pub fn normalize(&mut self, diagnostics: &mut Vec<String>) {
        let a = &mut self.appearance;
        if let Some(size) = a.font_size
            && !(9..=24).contains(&size)
        {
            diagnostics.push("appearance.fontSize".into());
            a.font_size = Some(size.clamp(9, 24));
        }
        if !a.zoom.is_finite() || !(0.57..=2.98).contains(&a.zoom) {
            diagnostics.push("appearance.zoom".into());
            a.zoom = if a.zoom.is_finite() {
                a.zoom.clamp(0.57, 2.98)
            } else {
                1.0
            };
        }
        if !(1..=999).contains(&a.reading_speed) {
            diagnostics.push("appearance.readingSpeed".into());
            a.reading_speed = a.reading_speed.clamp(1, 999);
        }
        let m = &mut self.markdown;
        if !(2..=5).contains(&m.code_indent) {
            diagnostics.push("markdown.codeIndent".into());
            m.code_indent = 4;
        }
        if !matches!(m.bullet.as_str(), "-" | "+" | "*") {
            diagnostics.push("markdown.bullet".into());
            m.bullet = "-".into();
        }
        for (key, value, allowed, fallback) in [
            (
                "markdown.smartPunctuationTiming",
                &mut m.smart_punctuation_timing,
                &["input", "render"][..],
                "input",
            ),
            (
                "markdown.dashStyle",
                &mut m.dash_style,
                &["enEm", "em"][..],
                "enEm",
            ),
            (
                "markdown.applyDefaultLanguage",
                &mut m.apply_default_language,
                &["typing", "menu", "both"][..],
                "typing",
            ),
            (
                "markdown.mathInHtml",
                &mut m.math_in_html,
                &["svg", "latex"][..],
                "svg",
            ),
        ] {
            if !allowed.contains(&value.as_str()) {
                diagnostics.push(key.into());
                *value = fallback.into();
            }
        }
        if m.double_quotes.chars().count() != 2 {
            m.double_quotes = "“”".into();
        }
        if m.single_quotes.chars().count() != 2 {
            m.single_quotes = "‘’".into();
        }
        if !self.file.default_extension.starts_with('.') {
            self.file.default_extension = format!(".{}", self.file.default_extension);
        }
        if self.export.is_null() {
            self.export = serde_json::Value::Object(serde_json::Map::new());
        }
    }
}
