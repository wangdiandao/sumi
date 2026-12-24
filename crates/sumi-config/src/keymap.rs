//! Default shortcuts and `keyBinding` overrides
//! (`docs/design/settings.md#menu-structure-windows-linux`, `#custom-shortcuts`).
//!
//! Accelerators are written with `Primary` standing for Ctrl on Windows/Linux
//! and Cmd on macOS; [`Accelerator::for_platform`] renders the platform form.

use std::collections::BTreeMap;

/// A default binding: stable command ID, English menu label, accelerator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultBinding {
    /// Stable command ID.
    pub command: &'static str,
    /// English menu label (the `keyBinding` key).
    pub label: &'static str,
    /// Accelerator with `Primary`, or "" for none.
    pub accelerator: &'static str,
}

const fn b(
    command: &'static str,
    label: &'static str,
    accelerator: &'static str,
) -> DefaultBinding {
    DefaultBinding {
        command,
        label,
        accelerator,
    }
}

/// Default bindings in menu order.
pub const DEFAULT_BINDINGS: &[DefaultBinding] = &[
    // File
    b("file.new", "New", "Primary+N"),
    b("file.new_window", "New Window", "Primary+Shift+N"),
    b("file.open", "Open...", "Primary+O"),
    b("file.open_folder", "Open Folder...", ""),
    b("file.quick_open", "Quick Open...", "Primary+P"),
    b(
        "file.reopen_closed",
        "Reopen Closed File",
        "Primary+Shift+T",
    ),
    b("file.reload", "Reload from Disk", ""),
    b("file.save", "Save", "Primary+S"),
    b("file.save_as", "Save As...", "Primary+Shift+S"),
    b("file.move_to", "Move To...", ""),
    b("file.save_all", "Save All...", ""),
    b("file.properties", "Properties...", ""),
    b("file.open_location", "Open File Location...", ""),
    b("file.reveal_in_sidebar", "Reveal in Sidebar", ""),
    b("file.delete", "Delete...", ""),
    b("file.import", "Import...", ""),
    b(
        "file.export_last",
        "Export with Previous",
        "Primary+Shift+E",
    ),
    b(
        "file.export_last_overwrite",
        "Export and Overwrite with Previous",
        "",
    ),
    b("file.export_settings", "Export Settings...", ""),
    b("file.print", "Print...", "Alt+Shift+P"),
    b("file.preferences", "Preferences...", "Primary+,"),
    b("file.close", "Close", "Primary+W"),
    // Edit
    b("edit.undo", "Undo", "Primary+Z"),
    b("edit.redo", "Redo", "Primary+Y"),
    b("edit.cut", "Cut", "Primary+X"),
    b("edit.copy", "Copy", "Primary+C"),
    b("edit.paste", "Paste", "Primary+V"),
    b("edit.copy_image", "Copy Image Content", ""),
    b("edit.copy_plain", "Copy as Plain Text", ""),
    b("edit.copy_markdown", "Copy as Markdown", "Primary+Shift+C"),
    b("edit.copy_html", "Copy as HTML Code", ""),
    b("edit.copy_without_style", "Copy without Theme Styling", ""),
    b("edit.paste_plain", "Paste as Plain Text", "Primary+Shift+V"),
    b("edit.select_all", "Select All", "Primary+A"),
    b(
        "edit.select_block",
        "Select Paragraph / Block",
        "Primary+Alt+P",
    ),
    b("edit.select_line", "Select Line / Sentence", "Primary+L"),
    b("edit.select_style", "Select Styled Scope", "Primary+E"),
    b("edit.select_word", "Select Word", "Primary+D"),
    b("edit.jump_top", "Jump to Top", "Primary+Home"),
    b("edit.jump_selection", "Jump to Selection", "Primary+J"),
    b("edit.jump_bottom", "Jump to Bottom", "Primary+End"),
    b("edit.jump_line_start", "Jump to Line Start", "Home"),
    b("edit.jump_line_end", "Jump to Line End", "End"),
    b(
        "edit.extend_top",
        "Extend Selection to Top",
        "Primary+Shift+Home",
    ),
    b(
        "edit.extend_bottom",
        "Extend Selection to Bottom",
        "Primary+Shift+End",
    ),
    b(
        "edit.extend_line_start",
        "Extend Selection to Line Start",
        "Shift+Home",
    ),
    b(
        "edit.extend_line_end",
        "Extend Selection to Line End",
        "Shift+End",
    ),
    b("edit.delete", "Delete", ""),
    b(
        "edit.delete_block",
        "Delete Paragraph / Block",
        "Primary+Alt+Shift+P",
    ),
    b(
        "edit.delete_line",
        "Delete Line / Sentence",
        "Primary+Alt+Shift+L",
    ),
    b(
        "edit.delete_style",
        "Delete Styled Scope",
        "Primary+Alt+Shift+E",
    ),
    b("edit.delete_word", "Delete Word", "Primary+Shift+D"),
    b("edit.refresh_math", "Refresh All Math Expressions", ""),
    b("edit.line_ending_crlf", "Windows Line Endings (CRLF)", ""),
    b("edit.line_ending_lf", "Unix Line Endings (LF)", ""),
    b("edit.final_newline", "Insert Final Newline on Save", ""),
    b("edit.spell_check", "Spell Check...", ""),
    b("edit.find", "Find", "Primary+F"),
    b("edit.find_next", "Find Next", "F3"),
    b("edit.find_previous", "Find Previous", "Shift+F3"),
    b("edit.replace", "Replace", "Primary+H"),
    b("edit.emoji", "Emoji & Symbols", ""),
    // Paragraph
    b("paragraph.heading1", "Heading 1", "Primary+1"),
    b("paragraph.heading2", "Heading 2", "Primary+2"),
    b("paragraph.heading3", "Heading 3", "Primary+3"),
    b("paragraph.heading4", "Heading 4", "Primary+4"),
    b("paragraph.heading5", "Heading 5", "Primary+5"),
    b("paragraph.heading6", "Heading 6", "Primary+6"),
    b("paragraph.paragraph", "Paragraph", "Primary+0"),
    b("paragraph.promote", "Increase Heading Level", "Primary+="),
    b("paragraph.demote", "Decrease Heading Level", "Primary+-"),
    b("table.insert", "Insert Table", "Primary+T"),
    b("table.row_above", "Insert Row Above", ""),
    b("table.row_below", "Insert Row Below", "Primary+Enter"),
    b("table.column_left", "Insert Column Before", ""),
    b("table.column_right", "Insert Column After", ""),
    b("table.move_row_up", "Move Row Up", "Alt+Up"),
    b("table.move_row_down", "Move Row Down", "Alt+Down"),
    b("table.move_column_left", "Move Column Left", "Alt+Left"),
    b("table.move_column_right", "Move Column Right", "Alt+Right"),
    b("table.delete_row", "Delete Row", "Primary+Shift+Backspace"),
    b("table.delete_column", "Delete Column", ""),
    b("table.copy", "Copy Table", ""),
    b("table.prettify", "Format Table Source", ""),
    b("table.delete", "Delete Table", ""),
    b("paragraph.math_block", "Math Block", "Primary+Shift+M"),
    b("paragraph.code_block", "Code Fences", "Primary+Shift+K"),
    b("code.copy", "Copy Code Content", ""),
    b("code.auto_indent_selected", "Auto Indent Selected Code", ""),
    b("code.auto_indent_all", "Auto Indent All Code", ""),
    b("paragraph.quote", "Quote", "Primary+Shift+Q"),
    b("paragraph.ordered_list", "Ordered List", "Primary+Shift+["),
    b(
        "paragraph.unordered_list",
        "Unordered List",
        "Primary+Shift+]",
    ),
    b("paragraph.task_list", "Task List", "Primary+Shift+X"),
    b("paragraph.indent", "Indent", "Primary+]"),
    b("paragraph.outdent", "Outdent", "Primary+["),
    b("paragraph.insert_above", "Insert Paragraph Before", ""),
    b("paragraph.insert_below", "Insert Paragraph After", ""),
    b("paragraph.link_reference", "Link Reference", ""),
    b("paragraph.footnote", "Footnotes", ""),
    b("paragraph.horizontal_rule", "Horizontal Line", ""),
    b("paragraph.toc", "Table of Contents", ""),
    b("paragraph.front_matter", "YAML Front Matter", ""),
    // Format
    b("format.bold", "Strong", "Primary+B"),
    b("format.italic", "Emphasis", "Primary+I"),
    b("format.underline", "Underline", "Primary+U"),
    b("format.code", "Code", "Primary+Shift+`"),
    b("format.inline_math", "Inline Math", ""),
    b("format.strikethrough", "Strike", "Alt+Shift+5"),
    b("format.highlight", "Highlight", ""),
    b("format.superscript", "Superscript", ""),
    b("format.subscript", "Subscript", ""),
    b("format.comment", "Comment", ""),
    b("format.link", "Hyperlink", "Primary+K"),
    b("format.insert_image", "Insert Image", "Primary+Shift+I"),
    b("format.clear", "Clear Format", "Primary+\\"),
    // View
    b("view.toggle_sidebar", "Toggle Sidebar", "Primary+Shift+L"),
    b("view.outline", "Outline", "Primary+Shift+1"),
    b("view.articles", "Articles", "Primary+Shift+2"),
    b("view.file_tree", "File Tree", "Primary+Shift+3"),
    b("view.search", "Search", "Primary+Shift+F"),
    b("view.source_mode", "Source Code Mode", "Primary+/"),
    b("view.read_only", "Read-only Mode", ""),
    b("view.focus_mode", "Focus Mode", "F8"),
    b("view.typewriter_mode", "Typewriter Mode", "F9"),
    b("view.status_bar", "Show Status Bar", ""),
    b("view.toolbar", "Show Toolbar", ""),
    b("view.word_count", "Toggle Word Count Popover", ""),
    b("view.fullscreen", "Toggle Fullscreen", "F11"),
    b("view.always_on_top", "Always on Top", ""),
    b("view.actual_size", "Actual Size", "Primary+Shift+0"),
    b("view.zoom_in", "Zoom In", "Primary+Shift+="),
    b("view.zoom_out", "Zoom Out", "Primary+Shift+-"),
    b(
        "view.switch_documents",
        "Switch Between Opened Documents",
        "Primary+Tab",
    ),
    b("view.dev_tools", "Toggle DevTools", "Shift+F12"),
    // Help
    b("help.whats_new", "What's New...", ""),
    b("help.quick_start", "Quick Start", ""),
    b("help.markdown_reference", "Markdown Reference", ""),
    b("help.pandoc", "Install and Use Pandoc", ""),
    b("help.custom_themes", "Custom Themes", ""),
    b("help.images", "Use Images in Sumi", ""),
    b("help.recovery", "Data Recovery and Version Control", ""),
    b("help.more_themes", "More Themes...", ""),
    b("help.credits", "Credits", ""),
    b("help.changelog", "Change Log", ""),
    b("help.website", "Website", ""),
    b("help.repository", "Repository", ""),
    b("help.feedback", "Feedback", ""),
    b("help.check_updates", "Check for Updates...", ""),
    b("help.welcome", "Welcome...", ""),
    b("help.about", "About", ""),
    // Non-menu actions that can be rebound by name.
    b("edit.redo_alt", "Redo (Alternative)", "Primary+Shift+Z"),
];

/// Normalizes a menu label for matching: removes `&` mnemonics and trailing
/// ellipsis, case-insensitive.
#[must_use]
pub fn normalize_label(label: &str) -> String {
    label
        .replace('&', "")
        .trim_end_matches("...")
        .trim_end_matches('…')
        .trim()
        .to_lowercase()
}

/// Resolved command → accelerator map after applying `keyBinding` overrides.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Keymap {
    bindings: BTreeMap<&'static str, String>,
}

impl Keymap {
    /// Defaults plus overrides keyed by English menu label.
    #[must_use]
    pub fn new(overrides: &BTreeMap<String, String>) -> Self {
        let mut bindings: BTreeMap<&'static str, String> = DEFAULT_BINDINGS
            .iter()
            .map(|d| (d.command, d.accelerator.to_owned()))
            .collect();
        for (label, accel) in overrides {
            // Exact label first ("Delete..." vs "Delete"), then mnemonic/ellipsis-insensitive.
            let key = normalize_label(label);
            let exact = label.replace('&', "");
            let found = DEFAULT_BINDINGS
                .iter()
                .find(|d| d.label == exact)
                .or_else(|| {
                    DEFAULT_BINDINGS
                        .iter()
                        .find(|d| normalize_label(d.label) == key)
                });
            if let Some(d) = found {
                let accel = accel.trim().to_owned();
                // The new accelerator moves away from any command that had it.
                if !accel.is_empty() {
                    for v in bindings.values_mut() {
                        if v.eq_ignore_ascii_case(&accel) {
                            v.clear();
                        }
                    }
                }
                bindings.insert(d.command, accel);
            }
        }
        Self { bindings }
    }

    /// Accelerator of `command` (with `Primary`), if bound.
    #[must_use]
    pub fn accelerator(&self, command: &str) -> Option<&str> {
        self.bindings
            .get(command)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    /// All bindings.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.bindings
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (*k, v.as_str()))
    }
}

/// Renders a `Primary`-style accelerator for the current platform
/// (`Primary` → `Ctrl` / `Cmd`, `Alt` → `Option` on macOS).
#[must_use]
pub fn platform_accelerator(accel: &str, macos: bool) -> String {
    accel
        .split('+')
        .map(|part| match (part, macos) {
            ("Primary", false) => "Ctrl",
            ("Primary", true) => "Cmd",
            ("Alt", true) => "Option",
            (p, _) => p,
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_overrides() {
        let km = Keymap::new(&BTreeMap::new());
        assert_eq!(km.accelerator("format.strikethrough"), Some("Alt+Shift+5"));
        assert_eq!(
            km.accelerator("paragraph.task_list"),
            Some("Primary+Shift+X")
        );
        assert_eq!(km.accelerator("file.print"), Some("Alt+Shift+P"));
        assert_eq!(km.accelerator("view.zoom_in"), Some("Primary+Shift+="));
        assert_eq!(km.accelerator("paragraph.promote"), Some("Primary+="));
        let mut o = BTreeMap::new();
        o.insert("Always on Top".to_owned(), "Primary+Shift+P".to_owned());
        o.insert("Open...".to_owned(), "Primary+Alt+O".to_owned());
        o.insert("&Save".to_owned(), "Primary+S".to_owned());
        let km = Keymap::new(&o);
        assert_eq!(
            km.accelerator("view.always_on_top"),
            Some("Primary+Shift+P")
        );
        assert_eq!(km.accelerator("file.open"), Some("Primary+Alt+O"));
        assert_eq!(platform_accelerator("Primary+Alt+O", true), "Cmd+Option+O");
        assert_eq!(platform_accelerator("Primary+Alt+O", false), "Ctrl+Alt+O");
    }

    #[test]
    fn command_ids_and_labels_are_unique() {
        let mut ids = std::collections::HashSet::new();
        let mut labels = std::collections::HashSet::new();
        for d in DEFAULT_BINDINGS {
            assert!(ids.insert(d.command), "duplicate id {}", d.command);
            assert!(labels.insert(d.label), "duplicate label {}", d.label);
        }
    }
}
