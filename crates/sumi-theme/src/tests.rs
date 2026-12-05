use super::*;
use pretty_assertions::assert_eq;
use sumi_config::prefs::AppearancePrefs;

type Key = (String, String, DiagnosticKind);

/// Diagnostics as sorted tuples (map key order is not part of the contract).
fn kinds(d: &[Diagnostic]) -> Vec<Key> {
    let mut v: Vec<Key> = d
        .iter()
        .map(|d| (d.source.clone(), d.key.clone(), d.kind))
        .collect();
    v.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    v
}

fn sorted<const N: usize>(v: [Key; N]) -> Vec<Key> {
    let mut v = v.to_vec();
    v.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    v
}

fn diag(source: &str, key: &str, kind: DiagnosticKind) -> Key {
    (source.to_owned(), key.to_owned(), kind)
}

fn clean() -> Theme {
    ThemeRegistry::builtin().get(DEFAULT_THEME).unwrap().clone()
}

#[test]
fn bundled_themes_are_complete_and_valid() {
    let registry = ThemeRegistry::builtin();
    let ids: Vec<_> = registry
        .list()
        .map(|t| (t.id.as_str(), t.mode, t.builtin))
        .collect();
    assert_eq!(
        ids,
        [
            ("qingjian", Mode::Light, true),
            ("moye", Mode::Dark, true),
            ("zhiye", Mode::Light, true),
            ("shujuan", Mode::Light, true),
            ("qingkan", Mode::Light, true),
        ]
    );
    let bundled: Vec<&str> = BUNDLED_THEMES.iter().map(|(id, _)| *id).collect();
    assert_eq!(bundled, BUILTIN_THEMES);
    for (id, text) in BUNDLED_THEMES {
        assert!(BUILTIN_THEMES.contains(id));
        // Every token is present and valid: strict parse, no defaults involved.
        let value = sumi_config::parse_jsonc(text).unwrap();
        let theme: Theme = serde_json::from_value(value).unwrap();
        assert!(theme.is_valid(), "{id}");
        // Applying the file as a layer onto itself reports nothing.
        let r = registry.resolve(id, Some(text), None);
        assert_eq!(kinds(&r.diagnostics).len(), 2, "{id}: name and mode only");
        assert_eq!(&r.theme, registry.get(id).unwrap());
    }
}

#[test]
fn clean_defaults() {
    let t = clean();
    assert_eq!(t.name, "Clean");
    assert!(!t.is_dark());
    assert_eq!(t.colors.background, Color::rgb(255, 255, 255));
    assert_eq!(t.colors.link, Color::rgb(0x41, 0x83, 0xc4));
    assert_eq!(t.fonts.body[0], "Open Sans");
    assert_eq!(
        t.fonts.body,
        ["Open Sans", "Clear Sans", "Helvetica Neue", "Arial"]
    );
    assert_eq!(t.heading_fonts(), t.fonts.body.as_slice());
    assert_eq!(t.typography.root_font_size, 16.0);
    assert_eq!(t.typography.line_height, 1.6);
    for (level, h) in t.headings().iter().enumerate() {
        assert_eq!(h.weight, 700);
        assert_eq!(h.align, HeadingAlign::Left);
        let divider = if level < 2 {
            HeadingDivider::Full
        } else {
            HeadingDivider::None
        };
        assert_eq!(h.divider, divider, "h{}", level + 1);
    }
    assert_eq!(t.heading(0), None);
    assert_eq!(t.heading(7), None);
    assert_eq!(t.heading(1).map(|h| h.size), Some(2.25));
    assert_eq!(t.blur_text(), Color::rgb(0xc8, 0xc8, 0xc8));
    assert_eq!(t.diagram.mermaid_theme, MermaidTheme::Default);
    assert_eq!(t.diagram.sequence_theme, SequenceTheme::Simple);
}

#[test]
fn midnight_defaults() {
    let registry = ThemeRegistry::builtin();
    let t = registry.get("moye").unwrap();
    assert_eq!(t.name, "Midnight");
    assert!(t.is_dark());
    // Inverted light/dark relationship.
    let luma = |c: Color| u32::from(c.r) + u32::from(c.g) + u32::from(c.b);
    assert!(luma(t.colors.background) < luma(t.colors.foreground));
    let clean = clean();
    assert!(luma(clean.colors.background) > luma(clean.colors.foreground));
    assert_eq!(t.fonts.body, ["Helvetica Neue", "Helvetica", "Arial"]);
    assert_eq!(&t.heading_fonts()[..2], ["Lucida Grande", "Corbel"]);
    let weights: Vec<u16> = t.headings().iter().map(|h| h.weight).collect();
    assert!(weights.contains(&700) && weights.iter().any(|&w| w < 700));
    assert!(t.headings().iter().all(|h| h.align == HeadingAlign::Left));
    assert_eq!(t.diagram.mermaid_theme, MermaidTheme::Dark);
}

#[test]
fn body_max_width_breakpoints() {
    let registry = ThemeRegistry::builtin();
    let clean = registry.get("qingjian").unwrap();
    let midnight = registry.get("moye").unwrap();
    for (w, c, m) in [
        (800.0, 860.0, 914.0),
        (1280.0, 860.0, 914.0),
        (1399.0, 860.0, 914.0),
        (1400.0, 1024.0, 1024.0),
        (1799.0, 1024.0, 1024.0),
        (1800.0, 1200.0, 1200.0),
        (2560.0, 1200.0, 1200.0),
    ] {
        assert_eq!(clean.body_max_width(w), c, "Clean W={w}");
        assert_eq!(midnight.body_max_width(w), m, "Midnight W={w}");
    }
    // docs/design/interface.md#five-built-themes.
    let paper = registry.get("zhiye").unwrap();
    let folio = registry.get("shujuan").unwrap();
    let journal = registry.get("qingkan").unwrap();
    for (w, p, f, j) in [
        (800.0, 640.0, 960.0, 914.0),
        (1399.0, 640.0, 960.0, 914.0),
        (1400.0, 914.0, 1100.0, 1100.0),
        (1699.0, 914.0, 1100.0, 1100.0),
        (1700.0, 914.0, 1100.0, 1200.0),
        (2560.0, 914.0, 1100.0, 1200.0),
    ] {
        assert_eq!(paper.body_max_width(w), p, "Paper W={w}");
        assert_eq!(folio.body_max_width(w), f, "Folio W={w}");
        assert_eq!(journal.body_max_width(w), j, "Journal W={w}");
    }
    // The content box never exceeds the available width.
    assert_eq!(clean.content_width(1280.0, 1010.0), 860.0);
    assert_eq!(clean.content_width(900.0, 600.0), 600.0);
    assert_eq!(clean.content_width(900.0, -5.0), 0.0);
}

#[test]
fn paper_folio_journal() {
    let registry = ThemeRegistry::builtin();
    let paper = registry.get("zhiye").unwrap();
    let folio = registry.get("shujuan").unwrap();
    let journal = registry.get("qingkan").unwrap();
    let clean = clean();
    // Font roles (docs/design/interface.md#font-roles).
    assert_eq!(paper.fonts.body, ["PT Serif", "serif"]);
    assert_eq!(paper.heading_fonts(), paper.fonts.body.as_slice());
    assert_eq!(&folio.fonts.body[0], "Vollkorn");
    assert!(folio.fonts.body.iter().any(|f| f == "Palatino"));
    assert!(folio.fonts.body.iter().any(|f| f == "Times"));
    assert_eq!(folio.heading_fonts(), folio.fonts.body.as_slice());
    assert_eq!(&journal.fonts.body[0], "Merriweather");
    assert_eq!(&journal.heading_fonts()[0], "Lato");
    for t in [paper, folio, journal] {
        assert!(!t.is_dark(), "{}", t.name);
        for family in [&t.fonts.body[0], &t.heading_fonts()[0]] {
            assert!(is_bundled_family(family), "{family}");
        }
    }
    // Paper: beige background, dark text, regular H1 with a rule, italic
    // blockquotes with a left rule.
    let c = paper.colors.background;
    assert!(c.r > c.b && c.r < 255, "beige");
    let h1 = paper.heading(1).unwrap();
    assert_eq!((h1.weight, h1.divider), (400, HeadingDivider::Full));
    assert!(paper.blocks.blockquote_italic && paper.blocks.blockquote_rule_width > 0.0);
    // Folio: near-white, justified, larger root, H1–H3 centered regular, H3
    // italic, short rule under H2.
    assert_ne!(folio.colors.background, Color::rgb(255, 255, 255));
    assert_eq!(folio.typography.body_align, BodyAlign::Justify);
    assert!(folio.typography.root_font_size > clean.typography.root_font_size);
    for level in 1..=3 {
        let h = folio.heading(level).unwrap();
        assert_eq!(
            (h.align, h.weight, h.italic),
            (HeadingAlign::Center, 400, level == 3)
        );
    }
    assert_eq!(folio.heading(2).unwrap().divider, HeadingDivider::Short);
    // Journal: white, purple-toned links, smaller root, bold left headings,
    // sizes stepping up at 768 and 1024.
    assert_eq!(journal.colors.background, Color::rgb(255, 255, 255));
    let link = journal.colors.link;
    assert!(link.b > link.g && link.r > link.g, "purple");
    assert!(
        journal
            .headings()
            .iter()
            .all(|h| h.weight == 700 && h.align == HeadingAlign::Left)
    );
    for (w, root) in [
        (500.0, 13.0),
        (767.0, 13.0),
        (768.0, 14.0),
        (1023.0, 14.0),
        (1024.0, 15.0),
        (1920.0, 15.0),
    ] {
        assert_eq!(journal.root_font_size(w), root, "W={w}");
        assert_eq!(journal.body_font_size(None, w), root, "W={w}");
        assert!(root < clean.root_font_size(w));
    }
    // A custom size scales the body from the root size at that width.
    assert_eq!(journal.body_font_size(Some(18), 800.0), 18.0);
    assert_eq!(journal.body_scale(Some(28), 800.0), 24.0 / 14.0);
    // Themes without tiers keep their root size.
    assert_eq!(clean.root_font_size(2000.0), 16.0);
}

#[test]
fn em_lengths_resolve_against_root_font_size() {
    let registry = ThemeRegistry::builtin();
    let over = r#"{
        "typography": { "rootFontSize": 18 },
        "layout": {
            "bodyMaxWidth": "40em",
            "bodyMaxWidthBreakpoints": [{ "minWindowWidth": 1400, "maxWidth": "914px" }]
        }
    }"#;
    let r = registry.resolve("qingjian", Some(over), None);
    assert_eq!(r.diagnostics, []);
    assert_eq!(r.theme.body_max_width(1000.0), 720.0);
    assert_eq!(r.theme.body_max_width(1800.0), 914.0);
    // em resolves against the root size of the current width tier.
    let over = r#"{ "typography": { "rootFontSizeBreakpoints": [{ "minWindowWidth": 1200, "rootFontSize": 20 }] },
        "layout": { "bodyMaxWidth": "40em", "bodyMaxWidthBreakpoints": [] } }"#;
    let r = registry.resolve("qingjian", Some(over), None);
    assert_eq!(r.diagnostics, []);
    assert_eq!(r.theme.body_max_width(1000.0), 640.0);
    assert_eq!(r.theme.body_max_width(1200.0), 800.0);
    // Tiers must ascend and stay in range.
    let bad = r#"{ "typography": { "rootFontSizeBreakpoints": [
        { "minWindowWidth": 1024, "rootFontSize": 16 }, { "minWindowWidth": 768, "rootFontSize": 15 }] } }"#;
    let r = registry.resolve("qingkan", None, Some(bad));
    assert_eq!(
        kinds(&r.diagnostics),
        [diag(
            "qingkan.user.json",
            "typography.rootFontSizeBreakpoints",
            DiagnosticKind::InvalidValue
        )]
    );
    assert_eq!(r.theme.root_font_size(800.0), 14.0);
}

#[test]
fn sidebar_and_font_size() {
    let t = clean();
    assert_eq!(t.default_sidebar_width(1001.0), 270.0);
    assert_eq!(t.default_sidebar_width(1000.0), 240.0);
    assert_eq!(t.body_font_size(None, 1280.0), 16.0);
    assert_eq!(t.body_font_size(Some(20), 1280.0), 20.0);
    assert_eq!(t.body_font_size(Some(30), 1280.0), 24.0);
    assert_eq!(t.body_font_size(Some(2), 1280.0), 9.0);
    assert_eq!(t.body_scale(Some(20), 1280.0), 1.25);
    assert_eq!(t.body_scale(None, 1280.0), 1.0);
}

#[test]
fn override_precedence() {
    let registry = ThemeRegistry::builtin();
    let base = r##"{
        // Global override.
        "colors": { "link": "#111111", "focus.blurText": "#222222" },
        "layout": { "sidebar.width": 300 },
        "fonts": { "body": ["Inter"] }
    }"##;
    let own = r##"{ "colors": { "link": "#333333" }, "fonts": { "monospace": ["Fira Code"] } }"##;
    let r = registry.resolve("qingjian", Some(base), Some(own));
    assert_eq!(r.id, "qingjian");
    assert_eq!(r.diagnostics, []);
    assert_eq!(r.theme.colors.link, Color::rgb(0x33, 0x33, 0x33));
    assert_eq!(r.theme.blur_text(), Color::rgb(0x22, 0x22, 0x22));
    assert_eq!(r.theme.layout.sidebar_width, 300.0);
    assert_eq!(r.theme.fonts.body, ["Inter"]);
    assert_eq!(r.theme.fonts.monospace, ["Fira Code"]);
    // Untouched tokens keep the theme value.
    assert_eq!(r.theme.colors.background, clean().colors.background);
    // Only the base layer.
    let r = registry.resolve("qingjian", Some(base), None);
    assert_eq!(r.theme.colors.link, Color::rgb(0x11, 0x11, 0x11));
    // Unsetting focus.blurText falls back to light gray.
    let r = registry.resolve(
        "moye",
        None,
        Some(r#"{"colors": {"focus.blurText": null}}"#),
    );
    assert_eq!(r.theme.blur_text(), DEFAULT_BLUR_TEXT);
}

#[test]
fn invalid_values_are_ignored_and_reported() {
    let registry = ThemeRegistry::builtin();
    let over = r##"{
        "$schema": "https://example.invalid/theme.json",
        "name": "Mine",
        "mode": "dark",
        "colors": { "background": "red", "link": "#123456", "bogus": "#000" },
        "typography": {
            "rootFontSize": 400,
            "lineHeight": 1.8,
            "headings": { "h2": { "weight": 650 }, "h3": { "weight": 300 } }
        },
        "layout": {
            "bodyMaxWidth": -1,
            "bodyMaxWidthBreakpoints": [
                { "minWindowWidth": 1800, "maxWidth": 1200 },
                { "minWindowWidth": 1400, "maxWidth": 1024 }
            ]
        },
        "fonts": { "body": [], "heading": ["Georgia"] },
        "diagram": {
            "mermaidFlowchartCurve": "wobbly",
            "mermaidGantt": { "leftPadding": 75, "barGap": -1 },
            "sequenceTheme": "hand"
        },
        "fileOperations": { "delete": true }
    }"##;
    let r = registry.resolve("qingjian", Some(over), Some("{ not json"));
    use DiagnosticKind::*;
    let f = BASE_USER_FILE;
    assert_eq!(
        kinds(&r.diagnostics),
        sorted([
            diag(f, "name", NotOverridable),
            diag(f, "mode", NotOverridable),
            diag(f, "colors.background", InvalidValue),
            diag(f, "colors.bogus", UnknownKey),
            diag(f, "typography.rootFontSize", InvalidValue),
            diag(f, "typography.headings.h2.weight", InvalidValue),
            diag(f, "layout.bodyMaxWidth", InvalidValue),
            diag(f, "layout.bodyMaxWidthBreakpoints", InvalidValue),
            diag(f, "fonts.body", InvalidValue),
            diag(f, "diagram.mermaidFlowchartCurve", InvalidValue),
            diag(f, "diagram.mermaidGantt.barGap", InvalidValue),
            diag(f, "fileOperations", UnknownKey),
            diag("qingjian.user.json", "", Unparseable),
        ])
    );
    let t = &r.theme;
    let clean = clean();
    assert_eq!(t.name, "Clean");
    assert!(!t.is_dark());
    assert_eq!(t.colors.background, clean.colors.background);
    assert_eq!(t.colors.link, Color::rgb(0x12, 0x34, 0x56));
    assert_eq!(t.typography.root_font_size, 16.0);
    assert_eq!(t.typography.line_height, 1.8);
    assert_eq!(t.typography.headings.h2.weight, 700);
    assert_eq!(t.typography.headings.h3.weight, 300);
    assert_eq!(t.layout, clean.layout);
    assert_eq!(t.fonts.body, clean.fonts.body);
    assert_eq!(t.heading_fonts(), ["Georgia"]);
    assert_eq!(t.diagram.mermaid_flowchart_curve, "basis");
    assert_eq!(t.diagram.mermaid_gantt.get("leftPadding"), Some(&75.0));
    assert_eq!(t.diagram.mermaid_gantt.get("barGap"), None);
    assert_eq!(t.diagram.sequence_theme, SequenceTheme::Hand);
    // A non-object file is rejected as a whole.
    let r = registry.resolve("qingjian", Some("[1, 2]"), None);
    assert_eq!(kinds(&r.diagnostics), [diag(f, "", Unparseable)]);
    assert_eq!(r.theme, clean);
}

#[test]
fn unknown_theme_resolves_default() {
    let registry = ThemeRegistry::builtin();
    let r = registry.resolve("missing", None, None);
    assert_eq!(r.id, DEFAULT_THEME);
    assert_eq!(
        kinds(&r.diagnostics),
        [diag("missing", "", DiagnosticKind::ThemeNotFound)]
    );
    assert_eq!(r.theme, clean());
}

#[test]
fn dark_mode_selection() {
    let registry = ThemeRegistry::builtin();
    let mut a = AppearancePrefs::default();
    assert_eq!(registry.select(&a, false), "qingjian");
    assert_eq!(registry.select(&a, true), "qingjian");
    a.separate_dark_theme = true;
    assert_eq!(registry.select(&a, true), "moye");
    // Back to light mode restores the original theme.
    assert_eq!(registry.select(&a, false), "qingjian");
    // A dark theme that is not installed falls back to the selected theme.
    a.dark_theme = "missing".into();
    a.theme = "moye".into();
    assert_eq!(registry.select(&a, true), "moye");
    // Neither installed: the default theme.
    a.theme = "missing".into();
    assert_eq!(registry.select(&a, true), DEFAULT_THEME);
}

#[test]
fn user_theme_folder() {
    let dir = tempfile::tempdir().unwrap();
    let themes = dir.path();
    let write = |name: &str, text: &str| std::fs::write(themes.join(name), text).unwrap();
    write(
        "night-owl.json",
        r##"{ "name": "Night Owl", "mode": "dark", "colors": { "background": "#011627" }, "nope": 1 }"##,
    );
    write("Alpha.json", r#"{ "layout": { "bodyMaxWidth": 700 } }"#);
    write("qingjian.json", "{}");
    write("base.json", "{}");
    write("broken.json", "{");
    write(BASE_USER_FILE, r##"{ "colors": { "link": "#010203" } }"##);
    write(
        "night-owl.user.json",
        r#"{ "layout": { "sidebar.width": 250 } }"#,
    );
    write("notes.txt", "");

    let (registry, diagnostics) = ThemeRegistry::load_dir(themes);
    use DiagnosticKind::*;
    assert_eq!(
        kinds(&diagnostics),
        [
            diag("base.json", "", ReservedId),
            diag("broken.json", "", Unparseable),
            diag("night-owl.json", "nope", UnknownKey),
            diag("qingjian.json", "", ReservedId),
        ]
    );
    let listed: Vec<_> = registry
        .list()
        .map(|t| (t.id.as_str(), t.name.as_str(), t.mode, t.builtin))
        .collect();
    assert_eq!(
        listed,
        [
            ("qingjian", "Clean", Mode::Light, true),
            ("moye", "Midnight", Mode::Dark, true),
            ("zhiye", "Paper", Mode::Light, true),
            ("shujuan", "Folio", Mode::Light, true),
            ("qingkan", "Journal", Mode::Light, true),
            ("Alpha", "Alpha", Mode::Light, false),
            ("night-owl", "Night Owl", Mode::Dark, false),
        ]
    );
    // Partial user themes are layered onto the built-in theme of their mode.
    let alpha = registry.get("Alpha").unwrap();
    assert_eq!(alpha.body_max_width(1000.0), 700.0);
    assert_eq!(alpha.colors, clean().colors);
    let r = registry.load(themes, "night-owl");
    assert_eq!(r.diagnostics, []);
    assert_eq!(r.theme.colors.background, Color::rgb(0x01, 0x16, 0x27));
    assert_eq!(
        r.theme.colors.foreground,
        registry.get("moye").unwrap().colors.foreground
    );
    assert_eq!(r.theme.colors.link, Color::rgb(1, 2, 3));
    assert_eq!(r.theme.layout.sidebar_width, 250.0);
    // Override files of other themes do not apply.
    let r = registry.load(themes, "moye");
    assert_eq!(r.theme.layout.sidebar_width, 270.0);
    assert_eq!(r.theme.colors.link, Color::rgb(1, 2, 3));
    // A missing folder only yields the bundled themes.
    let (registry, diagnostics) = ThemeRegistry::load_dir(&themes.join("absent"));
    assert_eq!(diagnostics, []);
    assert_eq!(registry.list().count(), BUNDLED_THEMES.len());
    assert_eq!(
        registry.load(&themes.join("absent"), "moye").diagnostics,
        []
    );
}
