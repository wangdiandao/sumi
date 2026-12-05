//! Diagram rendering tests (`docs/design/rendering.md#diagram-design`) and
//! the diagram vectors of `docs/design/acceptance.md`.

use std::time::Duration;

use pretty_assertions::assert_eq;
use sumi_render::diagram::{
    DiagramBudget, DiagramCancel, DiagramError, DiagramLanguage, DiagramOptions, RenderedDiagram,
    flow, render_diagram, sanitize_svg, sequence,
};

fn render(language: DiagramLanguage, source: &str) -> Result<RenderedDiagram, DiagramError> {
    render_with(language, source, &DiagramOptions::default())
}

fn render_with(
    language: DiagramLanguage,
    source: &str,
    options: &DiagramOptions,
) -> Result<RenderedDiagram, DiagramError> {
    render_diagram(
        language,
        source,
        options,
        &DiagramBudget::default(),
        &DiagramCancel::new(),
    )
}

fn ok(language: DiagramLanguage, source: &str) -> RenderedDiagram {
    render(language, source).unwrap_or_else(|e| panic!("{source:?}: {e:?}"))
}

/// Opening tags of `name` elements whose markup contains `needle`.
fn tags<'a>(svg: &'a str, name: &str, needle: &str) -> Vec<&'a str> {
    let open = format!("<{name} ");
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(i) = rest.find(&open) {
        let tail = &rest[i..];
        let end = tail.find('>').map_or(tail.len(), |e| e + 1);
        let tag = &tail[..end];
        if tag.contains(needle) {
            out.push(tag);
        }
        rest = &tail[end..];
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    Some(tag[i..i + tag[i..].find('"')?].to_owned())
}

fn translate_x(tag: &str) -> f64 {
    let t = attr(tag, "transform").unwrap_or_default();
    let inner = t
        .trim_start_matches("translate(")
        .trim_end_matches(')')
        .to_owned();
    inner
        .split([',', ' '])
        .next()
        .and_then(|x| x.parse().ok())
        .unwrap_or(f64::NAN)
}

fn assert_safe(svg: &str) {
    let lower = svg.to_ascii_lowercase();
    for bad in [
        "<script",
        " onclick",
        " onload",
        "javascript:",
        "<foreignobject",
        "file:",
    ] {
        assert!(!lower.contains(bad), "`{bad}` in output");
    }
}

#[test]
fn fence_languages_are_case_insensitive() {
    assert_eq!(
        DiagramLanguage::from_fence_info("Mermaid"),
        Some(DiagramLanguage::Mermaid)
    );
    assert_eq!(
        DiagramLanguage::from_fence_info("FLOW"),
        Some(DiagramLanguage::Flow)
    );
    assert_eq!(
        DiagramLanguage::from_fence_info("sequence title=x"),
        Some(DiagramLanguage::Sequence)
    );
    assert_eq!(DiagramLanguage::from_fence_info("rust"), None);
    assert_eq!(DiagramLanguage::from_fence_info(""), None);
}

#[test]
fn v43_flowchart_two_nodes_one_edge_left_to_right() {
    let d = ok(
        DiagramLanguage::Mermaid,
        "flowchart LR\nA[Start] --> B[End]",
    );
    let nodes = tags(&d.svg, "g", "class=\"node ");
    assert_eq!(nodes.len(), 2, "{}", d.svg);
    let edges = tags(&d.svg, "path", "flowchart-link");
    assert_eq!(edges.len(), 1);
    assert!(edges[0].contains("marker-end="), "edge is directed");
    let a = nodes
        .iter()
        .find(|t| t.contains("data-id=\"A\""))
        .expect("node A");
    let b = nodes
        .iter()
        .find(|t| t.contains("data-id=\"B\""))
        .expect("node B");
    assert!(translate_x(a) < translate_x(b), "A left of B");
    assert!(d.svg.contains("Start") && d.svg.contains("End"));
    assert!(d.width > 0.0 && d.height > 0.0);
    assert_safe(&d.svg);
}

#[test]
fn v44_sequence_two_lifelines_ping_before_pong_return_styled_differently() {
    let d = ok(
        DiagramLanguage::Mermaid,
        "sequenceDiagram\nA->>B: ping\nB-->>A: pong",
    );
    assert_eq!(tags(&d.svg, "line", "actor-line").len(), 2);
    let messages = tags(&d.svg, "line", "data-et=\"message\"");
    assert_eq!(messages.len(), 2);
    let y = |t: &str| attr(t, "y1").and_then(|v| v.parse::<f64>().ok());
    assert!(y(messages[0]) < y(messages[1]), "ping above pong");
    assert_eq!(attr(messages[0], "data-from").as_deref(), Some("A"));
    assert_eq!(attr(messages[1], "data-from").as_deref(), Some("B"));
    assert_ne!(attr(messages[0], "class"), attr(messages[1], "class"));
    assert!(attr(messages[1], "style").is_some_and(|s| s.contains("dasharray")));
    let ping = d.svg.find(">ping<").expect("ping label");
    let pong = d.svg.find(">pong<").expect("pong label");
    assert!(ping < pong);
    assert_safe(&d.svg);
}

#[test]
fn rendering_is_deterministic() {
    let cases = [
        (
            DiagramLanguage::Mermaid,
            "flowchart TD\nA --> B\nB --> C\nA --> C",
        ),
        (
            DiagramLanguage::Mermaid,
            "gantt\ndateFormat YYYY-MM-DD\nsection S\nTask :a1, 2026-01-01, 3d",
        ),
        (
            DiagramLanguage::Flow,
            "st=>start: Start\nc=>condition: OK?\ne=>end: End\nst->c\nc(yes)->e\nc(no)->st",
        ),
        (
            DiagramLanguage::Sequence,
            "Title: T\nA->B: hi\nB-->>A: yo\nNote over A,B: n",
        ),
    ];
    for (language, source) in cases {
        let a = ok(language, source);
        let b = ok(language, source);
        assert_eq!(a, b, "{language} {source:?}");
    }
    let mut hand = DiagramOptions::default();
    hand.tokens.sequence_theme = sumi_theme::SequenceTheme::Hand;
    let a = render_with(DiagramLanguage::Sequence, "A->B: x", &hand);
    let b = render_with(DiagramLanguage::Sequence, "A->B: x", &hand);
    assert_eq!(a, b);
}

#[test]
fn every_specified_mermaid_type_renders() {
    let sources = [
        "flowchart TD\nA-->B",
        "graph LR\nA-->B",
        "---\nconfig:\n  layout: elk\n---\nflowchart TD\nA-->B",
        "sequenceDiagram\nA->>B: hi",
        "classDiagram\nclass A",
        "stateDiagram-v2\n[*] --> A",
        "stateDiagram\n[*] --> A",
        "erDiagram\nA ||--o{ B : has",
        "gantt\ndateFormat YYYY-MM-DD\nsection S\nT :a, 2026-01-01, 1d",
        "pie\n\"a\" : 1\n\"b\" : 2",
        "journey\ntitle J\nsection S\nTask: 5: Me",
        "gitGraph\ncommit\nbranch b\ncommit",
        "requirementDiagram\nrequirement r {\nid: 1\ntext: t\n}",
        "C4Context\nPerson(a, \"A\")",
        "mindmap\nroot\n  a\n  b",
        "timeline\ntitle T\n2026 : a",
        "sankey-beta\na,b,1\n",
        "quadrantChart\nx-axis a --> b\ny-axis c --> d\np: [0.3, 0.4]",
        "xychart-beta\nx-axis [a, b]\nbar [1, 2]",
        "block-beta\na b",
        "packet-beta\n0-7: \"A\"",
        "kanban\ntodo[Todo]\n  t1[Task]",
        "architecture-beta\nservice a(server)[A]",
        "radar-beta\naxis a, b, c\ncurve x{1, 2, 3}",
        "treemap-beta\n\"A\"\n  \"B\": 1",
    ];
    for source in sources {
        let d = ok(DiagramLanguage::Mermaid, source);
        assert!(d.width > 0.0 && d.height > 0.0, "{source:?}");
        assert_safe(&d.svg);
    }
}

#[test]
fn unknown_mermaid_types_are_errors_not_other_diagrams() {
    for source in [
        "nonsense\nA-->B",
        "zenuml\nA.b()",
        "info",
        "venn-beta\n",
        "",
    ] {
        assert!(
            matches!(
                render(DiagramLanguage::Mermaid, source),
                Err(DiagramError::UnknownType { .. })
            ),
            "{source:?}"
        );
    }
}

#[test]
fn syntax_errors_carry_locations() {
    let source = "flowchart LR\nA[Start] --> B[End\n";
    match render(DiagramLanguage::Mermaid, source) {
        Err(DiagramError::Syntax {
            location: Some(l),
            message,
        }) => {
            assert_eq!(l.line, 2, "{message}");
            assert!(l.start <= l.end && l.end <= source.chars().count());
        }
        other => panic!("{other:?}"),
    }
    match render(DiagramLanguage::Flow, "st=>start: S\nst->nowhere") {
        Err(DiagramError::Syntax {
            location: Some(l), ..
        }) => assert_eq!((l.line, l.column), (2, 1)),
        other => panic!("{other:?}"),
    }
    match render(DiagramLanguage::Sequence, "A->B: ok\n  A ~ B") {
        Err(DiagramError::Syntax {
            location: Some(l), ..
        }) => assert_eq!((l.line, l.column, l.start), (2, 3, 11)),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        render(DiagramLanguage::Flow, "\n"),
        Err(DiagramError::Syntax { .. })
    ));
    assert!(matches!(
        render(DiagramLanguage::Sequence, "# only a comment"),
        Err(DiagramError::Syntax { .. })
    ));
}

#[test]
fn errors_disappear_after_correction() {
    let broken = "sequenceDiagram\nA->>B ping";
    assert!(render(DiagramLanguage::Mermaid, broken).is_err());
    assert!(render(DiagramLanguage::Mermaid, "sequenceDiagram\nA->>B: ping").is_ok());
}

#[test]
fn r09_over_limit_and_timeout_are_explicit_errors() {
    let budget = DiagramBudget {
        max_source_chars: 10,
        ..DiagramBudget::default()
    };
    for language in DiagramLanguage::ALL {
        let err = render_diagram(
            language,
            "flowchart LR\nA-->B",
            &DiagramOptions::default(),
            &budget,
            &DiagramCancel::new(),
        )
        .unwrap_err();
        assert_eq!(
            err,
            DiagramError::TooLarge {
                limit: "max_source_chars",
                actual: 18,
                maximum: 10
            }
        );
    }
    let budget = DiagramBudget {
        max_elements: 3,
        ..DiagramBudget::default()
    };
    let source = "A->B: 1\nB->C: 2\nC->D: 3";
    assert!(matches!(
        render_diagram(
            DiagramLanguage::Sequence,
            source,
            &DiagramOptions::default(),
            &budget,
            &DiagramCancel::new()
        ),
        Err(DiagramError::TooLarge {
            limit: "max_elements",
            ..
        })
    ));
    let flow_source = "a=>start: a\nb=>end: b\nc=>end: c\nd=>end: d";
    assert!(matches!(
        flow::parse(flow_source, &budget),
        Err(DiagramError::TooLarge { .. })
    ));
    let budget = DiagramBudget {
        timeout: Duration::ZERO,
        ..DiagramBudget::default()
    };
    for (language, source) in [
        (DiagramLanguage::Mermaid, "flowchart LR\nA-->B"),
        (DiagramLanguage::Flow, "a=>start: a"),
        (DiagramLanguage::Sequence, "A->B: x"),
    ] {
        assert_eq!(
            render_diagram(
                language,
                source,
                &DiagramOptions::default(),
                &budget,
                &DiagramCancel::new()
            ),
            Err(DiagramError::Timeout),
            "{language}"
        );
    }
}

#[test]
fn mermaid_deadline_inside_merman_reports_timeout() {
    // A large but valid diagram with a tiny budget: merman observes the
    // deadline at one of its checkpoints.
    let mut source = String::from("flowchart TD\n");
    for i in 0..300 {
        source.push_str(&format!("N{i} --> N{}\n", i + 1));
    }
    let budget = DiagramBudget {
        timeout: Duration::from_micros(1),
        ..DiagramBudget::default()
    };
    let result = render_diagram(
        DiagramLanguage::Mermaid,
        &source,
        &DiagramOptions::default(),
        &budget,
        &DiagramCancel::new(),
    );
    assert_eq!(result, Err(DiagramError::Timeout));
}

#[test]
fn cancellation_is_observed_and_idempotent() {
    let cancel = DiagramCancel::new();
    let clone = cancel.clone();
    clone.cancel();
    clone.cancel();
    assert!(cancel.is_cancelled());
    for language in DiagramLanguage::ALL {
        let source = match language {
            DiagramLanguage::Mermaid => "flowchart LR\nA-->B",
            DiagramLanguage::Flow => "a=>start: a",
            DiagramLanguage::Sequence => "A->B: x",
        };
        assert_eq!(
            render_diagram(
                language,
                source,
                &DiagramOptions::default(),
                &DiagramBudget::default(),
                &cancel
            ),
            Err(DiagramError::Cancelled)
        );
    }
}

#[test]
fn mermaid_runs_at_strict_security_level() {
    let source = "%%{init: {\"securityLevel\": \"loose\"}}%%\nflowchart LR\nA-->B\nclick A callback \"tip\"\nclick B \"javascript:alert(1)\"\nclick A href \"file:///etc/passwd\"\nC[\"<img src=x onerror=alert(1)>\"]\n";
    let d = ok(DiagramLanguage::Mermaid, source);
    assert_safe(&d.svg);
    assert!(!d.svg.contains("callback"));
    assert!(!d.svg.contains("onerror"));
}

#[test]
fn native_labels_are_escaped() {
    let d = ok(
        DiagramLanguage::Sequence,
        "A->B: <script>alert(1)</script> & \"x\"",
    );
    assert!(d.svg.contains("&lt;script&gt;"));
    assert_safe(&d.svg);
    let d = ok(
        DiagramLanguage::Flow,
        "a=>start: <b onclick=x>|past:>javascript:alert(1)",
    );
    assert!(d.svg.contains("&lt;b onclick=x&gt;"));
    assert!(!d.svg.contains("javascript"));
}

#[test]
fn theme_tokens_reach_mermaid() {
    let mut options = DiagramOptions::default();
    let source = "flowchart LR\nA-->B";
    let light = ok(DiagramLanguage::Mermaid, source);
    options.tokens.mermaid_theme = sumi_theme::MermaidTheme::Dark;
    let dark = render_with(DiagramLanguage::Mermaid, source, &options).expect("dark");
    assert_ne!(light.svg, dark.svg);

    let seq = "sequenceDiagram\nA->>B: ping";
    let plain = ok(DiagramLanguage::Mermaid, seq);
    let mut numbered = DiagramOptions::default();
    numbered.tokens.mermaid_sequence_numbers = true;
    let numbered = render_with(DiagramLanguage::Mermaid, seq, &numbered).expect("numbered");
    assert!(!plain.svg.contains("class=\"sequenceNumber\""));
    assert!(numbered.svg.contains("class=\"sequenceNumber\""));
}

#[test]
fn diagram_id_scopes_mermaid_and_native_output() {
    let options = DiagramOptions {
        diagram_id: Some("doc-7".into()),
        ..DiagramOptions::default()
    };
    let m = render_with(DiagramLanguage::Mermaid, "flowchart LR\nA-->B", &options).expect("m");
    assert!(m.svg.contains("id=\"doc-7\""));
    let s = render_with(DiagramLanguage::Sequence, "A->B: x", &options).expect("s");
    assert!(s.svg.contains("id=\"doc-7\"") && s.svg.contains("url(#doc-7-filled)"));
}

#[test]
fn sequence_port_draws_lifelines_and_styles() {
    let d = ok(DiagramLanguage::Sequence, "A->B: ping\nB-->>A: pong");
    assert_eq!(tags(&d.svg, "path", "class=\"lifeline\"").len(), 2);
    let messages = tags(&d.svg, "path", "class=\"message");
    assert_eq!(messages.len(), 2);
    assert!(!messages[0].contains("dasharray") && messages[0].contains("-filled)"));
    assert!(messages[1].contains("dasharray") && messages[1].contains("-open)"));
    assert!(d.svg.find(">ping<") < d.svg.find(">pong<"));
    let parsed =
        sequence::parse("A->B: ping\nB-->>A: pong", &DiagramBudget::default()).expect("parse");
    let layout = sequence::layout(&parsed, 14.0);
    assert!(layout.statements[0].y < layout.statements[1].y);
    assert!(layout.participants[0].lifeline_x < layout.participants[1].lifeline_x);
}

#[test]
fn sequence_hand_theme_changes_strokes_not_layout() {
    let source = "A->B: ping\nNote right of B: n";
    let plain = ok(DiagramLanguage::Sequence, source);
    let mut options = DiagramOptions::default();
    options.tokens.sequence_theme = sumi_theme::SequenceTheme::Hand;
    let hand = render_with(DiagramLanguage::Sequence, source, &options).expect("hand");
    assert_eq!((plain.width, plain.height), (hand.width, hand.height));
    assert!(hand.svg.contains("cursive"));
    // Hand-drawn strokes are cubic curves; plain strokes are straight lines.
    assert!(
        tags(&hand.svg, "path", "class=\"message")
            .iter()
            .all(|t| t.contains('C'))
    );
    assert!(
        tags(&plain.svg, "path", "class=\"message")
            .iter()
            .all(|t| !t.contains('C'))
    );
}

#[test]
fn flow_port_draws_every_symbol_and_connection() {
    let source = "st=>start: Start\nop=>operation: Work\ncond=>condition: OK?\nio=>inputoutput: Read\nsub=>subroutine: Sub\npara=>parallel: Par\ne=>end: End\nst->op->cond\ncond(yes)->io->e\ncond(no)->sub(left)->op\nio(right)->para\npara(path1, bottom)->e";
    let d = ok(DiagramLanguage::Flow, source);
    assert_eq!(tags(&d.svg, "g", "class=\"flow-symbol\"").len(), 7);
    assert_eq!(tags(&d.svg, "path", "class=\"flow-edge\"").len(), 7);
    for label in [
        "Start", "Work", "OK?", "Read", "Sub", "Par", "End", "yes", "no",
    ] {
        assert!(d.svg.contains(&format!(">{label}<")), "{label}");
    }
    let chart = flow::parse(source, &DiagramBudget::default()).expect("parse");
    let layout = flow::layout(&chart, 14.0);
    // Every shape lies inside the canvas and no two share a grid cell.
    let mut cells: Vec<_> = layout.symbols.iter().map(|s| (s.column, s.row)).collect();
    cells.sort_unstable();
    cells.dedup();
    assert_eq!(cells.len(), layout.symbols.len());
    for s in &layout.symbols {
        assert!(s.cx - s.width / 2.0 >= 0.0 && s.cx + s.width / 2.0 <= layout.width);
        assert!(s.cy - s.height / 2.0 >= 0.0 && s.cy + s.height / 2.0 <= layout.height);
    }
}

#[test]
fn dark_theme_switches_native_palette() {
    let options = DiagramOptions {
        dark: true,
        ..DiagramOptions::default()
    };
    let d = render_with(DiagramLanguage::Flow, "a=>start: a", &options).expect("dark");
    assert!(!d.svg.contains("#000000"));
}

#[test]
fn sanitizer_is_applied_to_any_svg() {
    let out = sanitize_svg(
        "<svg><script>x</script><a href=\"javascript:1\" onmouseover=\"x\">t</a></svg>",
    );
    assert_eq!(out, "<svg><a>t</a></svg>");
}
