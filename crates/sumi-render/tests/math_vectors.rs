//! Math specification vectors (`docs/design/acceptance.md#math-diagram-export-vectors`)
//! and math acceptance rows R04 / R08.

use pretty_assertions::assert_eq;
use std::time::Duration;
use sumi_document::DocumentId;
use sumi_render::math::{
    DisplayItem, MathErrorCode, MathPlan, MathRenderOptions, MathSettings, MathSource,
    NumberingMode, prepare_document, render_formula, render_task, warning,
};
use sumi_render::{
    CacheWeight, Completion, Epoch, NodeRevision, PresentationCache, Priority, RendererKind,
    Scheduler, TaskIdentity, TaskRequest, TaskState, ThemeRevision,
};
use sumi_syntax::NodeId;

fn src(node: u64, tex: &str, display: bool) -> MathSource {
    MathSource {
        node: NodeId(node),
        tex: tex.to_owned(),
        display,
    }
}

fn plan(sources: &[MathSource], numbering: NumberingMode) -> MathPlan {
    prepare_document(
        sources,
        &MathSettings {
            numbering,
            physics: false,
        },
    )
}

fn numbers(plan: &MathPlan, node: u64) -> Vec<String> {
    plan.get(NodeId(node))
        .map(|f| f.numbers.iter().map(|t| t.display_text()).collect())
        .unwrap_or_default()
}

fn opts() -> MathRenderOptions {
    MathRenderOptions::default()
}

#[test]
fn v37_inline_math_single_object_on_baseline_without_number() {
    let p = plan(&[src(1, "x^2+1", false)], NumberingMode::All);
    let f = p.get(NodeId(1)).unwrap();
    assert!(f.tag.is_none() && f.numbers.is_empty());
    let r = render_formula(f, &opts()).unwrap();
    assert!(!r.display);
    assert!(r.tag.is_none());
    // Baseline at y = height; the superscript sits above it.
    let b = &r.formula;
    assert!(b.height() > 0.0 && b.width() > 0.0);
    let glyph_ys: Vec<f64> = b
        .list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::GlyphPath { y, char_code, .. } if *char_code == u32::from('2') => Some(*y),
            _ => None,
        })
        .collect();
    assert_eq!(glyph_ys.len(), 1);
    assert!(
        glyph_ys[0] < b.height(),
        "superscript is raised above the baseline"
    );
    assert!(b.svg.starts_with("<svg"));
}

#[test]
fn v38_block_fraction_is_vertical_and_source_unchanged() {
    let tex = "\\frac{1}{2}";
    let p = plan(&[src(1, tex, true)], NumberingMode::None);
    let f = p.get(NodeId(1)).unwrap();
    assert_eq!(&*f.source, tex);
    let r = render_formula(f, &opts()).unwrap();
    let mut one = None;
    let mut two = None;
    let mut bar = false;
    for item in &r.formula.list.items {
        match item {
            DisplayItem::GlyphPath { y, char_code, .. } if *char_code == u32::from('1') => {
                one = Some(*y);
            }
            DisplayItem::GlyphPath { y, char_code, .. } if *char_code == u32::from('2') => {
                two = Some(*y);
            }
            DisplayItem::GlyphPath { char_code, .. } if *char_code == u32::from('/') => {
                panic!("fraction shown as literal 1/2")
            }
            DisplayItem::Line { .. } => bar = true,
            _ => {}
        }
    }
    assert!(bar, "fraction bar");
    assert!(one.unwrap() < two.unwrap(), "numerator above denominator");
}

fn v39_sources(y_extra: &str) -> Vec<MathSource> {
    vec![
        src(1, "x", true),
        src(
            2,
            &format!("\\begin{{equation}}y{y_extra}\\end{{equation}}"),
            true,
        ),
        src(3, "\\begin{equation*}z\\end{equation*}", true),
        src(4, "\\begin{equation}w\\end{equation}", true),
    ]
}

#[test]
fn v39_ams_numbering() {
    let p = plan(&v39_sources(""), NumberingMode::Ams);
    assert_eq!(numbers(&p, 1), Vec::<String>::new());
    assert_eq!(numbers(&p, 2), ["(1)"]);
    assert_eq!(numbers(&p, 3), Vec::<String>::new());
    assert_eq!(numbers(&p, 4), ["(2)"]);
    // Separately placed tags, rendered.
    let r = render_formula(p.get(NodeId(4)).unwrap(), &opts()).unwrap();
    assert_eq!(r.tag.as_ref().unwrap().0.display_text(), "(2)");
    assert!(
        render_formula(p.get(NodeId(1)).unwrap(), &opts())
            .unwrap()
            .tag
            .is_none()
    );
}

#[test]
fn v40_explicit_tag_label_and_eqref() {
    let mut s = v39_sources("\\tag{A}\\label{eq:a}");
    s.push(src(5, "\\eqref{eq:a}", false));
    let p = plan(&s, NumberingMode::Ams);
    assert_eq!(numbers(&p, 2), ["(A)"]);
    assert_eq!(numbers(&p, 4), ["(1)"]);
    let target = p.label("eq:a").unwrap();
    assert_eq!(target.text.as_deref(), Some("A"));
    assert_eq!(target.node, NodeId(2));
    let reference = p.get(NodeId(5)).unwrap();
    assert!(reference.render_body().contains("\\text{(A)}"));
    assert!(render_formula(reference, &opts()).is_ok());
    // The tag and label are not left for RaTeX.
    let y = p.get(NodeId(2)).unwrap();
    assert!(!y.render_body().contains("\\label") && !y.render_body().contains("\\tag"));
    render_formula(y, &opts()).unwrap();
}

#[test]
fn v41_document_macro_is_expanded_locally() {
    let p = plan(
        &[src(1, "\\newcommand{\\sq}[1]{#1^2}\\sq{x}", true)],
        NumberingMode::None,
    );
    let r = render_formula(p.get(NodeId(1)).unwrap(), &opts()).unwrap();
    let chars: Vec<u32> = r
        .formula
        .list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::GlyphPath { char_code, .. } => Some(*char_code),
            _ => None,
        })
        .collect();
    assert_eq!(chars, [u32::from('x'), u32::from('2')]);
}

#[test]
fn v41_macros_carry_to_later_formulas_and_redefine() {
    let p = plan(
        &[
            src(1, "\\newcommand{\\sq}[1]{#1^2}", true),
            src(2, "\\sq{y}", false),
            src(3, "\\newcommand{\\sq}[1]{#1^3}\\sq{z}", true),
            src(4, "\\DeclareMathOperator{\\Tr}{Tr}\\Tr A", true),
            src(5, "\\Tr B", false),
        ],
        NumberingMode::None,
    );
    for n in 1..=5 {
        render_formula(p.get(NodeId(n)).unwrap(), &opts())
            .unwrap_or_else(|e| panic!("formula {n}: {e}"));
    }
}

#[test]
fn v42_unclosed_fraction_errors_and_recovers() {
    let tex = "\\frac{1}{";
    let p = plan(&[src(1, tex, true)], NumberingMode::None);
    let f = p.get(NodeId(1)).unwrap();
    assert_eq!(&*f.source, tex, "source kept");
    let e = render_formula(f, &opts()).unwrap_err();
    assert_eq!(e.code, MathErrorCode::Parse);
    assert_eq!((e.line, e.column), (1, 10));
    assert_eq!(e.range, 9..9);

    // The failed task is committed as Error, never Ready.
    let mut s: Scheduler<()> = Scheduler::default();
    let identity = TaskIdentity {
        document: DocumentId(1),
        epoch: Epoch(1),
        node: NodeId(1),
        node_revision: NodeRevision(1),
        theme_revision: ThemeRevision(1),
        kind: RendererKind::Math,
    };
    let id = s.schedule(
        TaskRequest {
            identity,
            priority: Priority::ActiveEdit,
            debounce: Duration::ZERO,
            input: (),
        },
        Duration::ZERO,
    );
    assert_eq!(s.dispatch(Duration::ZERO).len(), 1);
    let c = s.complete(id, render_task(f, &opts()), &|_: &TaskIdentity| true);
    let Completion::Committed(result) = c else {
        panic!("expected commit")
    };
    assert_eq!(result.state, TaskState::Error);
    assert_eq!(result.diagnostics[0].code, "math.parse");

    // After correction the error disappears.
    let p = plan(&[src(1, "\\frac{1}{2}", true)], NumberingMode::None);
    assert!(render_formula(p.get(NodeId(1)).unwrap(), &opts()).is_ok());
}

#[test]
fn error_positions_map_through_rewrites_and_multibyte_text() {
    let tex = "\\label{a}αβ\n+\\undefinedthing";
    let p = plan(&[src(1, tex, true)], NumberingMode::None);
    let e = render_formula(p.get(NodeId(1)).unwrap(), &opts()).unwrap_err();
    assert_eq!(e.code, MathErrorCode::Parse);
    assert_eq!((e.line, e.column), (2, 2));
    assert_eq!(e.range, 13..28);
}

#[test]
fn all_mode_numbers_display_formulas_but_not_starred_or_notag() {
    let p = plan(
        &[
            src(1, "a", true),
            src(2, "b", false),
            src(3, "c\\notag", true),
            src(4, "\\begin{align*}d\\end{align*}", true),
            src(5, "e\\tag{E}", true),
            src(6, "f", true),
        ],
        NumberingMode::All,
    );
    assert_eq!(numbers(&p, 1), ["(1)"]);
    assert!(numbers(&p, 2).is_empty());
    assert!(numbers(&p, 3).is_empty());
    assert!(numbers(&p, 4).is_empty());
    assert_eq!(numbers(&p, 5), ["(E)"]);
    assert_eq!(numbers(&p, 6), ["(2)"]);
    for n in 1..=6 {
        render_formula(p.get(NodeId(n)).unwrap(), &opts()).unwrap();
    }
}

#[test]
fn none_mode_keeps_explicit_tags_and_labels() {
    let p = plan(
        &[
            src(1, "\\begin{equation}a\\label{x}\\end{equation}", true),
            src(2, "b\\tag*{B}\\label{y}", true),
            src(3, "\\ref{x}+\\ref{y}", false),
        ],
        NumberingMode::None,
    );
    assert!(numbers(&p, 1).is_empty());
    assert_eq!(numbers(&p, 2), ["B"]);
    let r = p.get(NodeId(3)).unwrap();
    assert!(r.render_body().contains("\\text{??}") && r.render_body().contains("\\text{B}"));
    assert_eq!(r.diagnostics.len(), 1);
    assert_eq!(r.diagnostics[0].code, warning::UNDEFINED_REFERENCE);
}

#[test]
fn per_row_numbers_in_align_and_gather() {
    let tex =
        "\\begin{align}a&=b\\label{r1}\\\\c&=d\\notag\\\\e&=f\\tag{T}\\\\g&=h\\\\\\end{align}";
    let p = plan(
        &[
            src(1, tex, true),
            src(2, "\\begin{gather}p\\\\q\\end{gather}", true),
            src(3, "\\eqref{r1}", false),
        ],
        NumberingMode::Ams,
    );
    assert_eq!(numbers(&p, 1), ["(1)", "(T)", "(2)"]);
    assert_eq!(numbers(&p, 2), ["(3)", "(4)"]);
    let f = p.get(NodeId(1)).unwrap();
    assert!(
        f.tag.is_none(),
        "row numbers are typeset inside the environment"
    );
    assert!(f.render_body().contains("\\begin{align*}"));
    assert!(f.render_body().contains("\\tag{1}") && f.render_body().contains("\\tag{2}"));
    assert!(
        p.get(NodeId(3))
            .unwrap()
            .render_body()
            .contains("\\text{(1)}")
    );
    for n in 1..=3 {
        render_formula(p.get(NodeId(n)).unwrap(), &opts())
            .unwrap_or_else(|e| panic!("formula {n}: {e}"));
    }
}

#[test]
fn multline_gets_one_number_and_renders() {
    let p = plan(
        &[src(1, "\\begin{multline}a+b\\\\+c\\end{multline}", true)],
        NumberingMode::Ams,
    );
    assert_eq!(numbers(&p, 1), ["(1)"]);
    let r = render_formula(p.get(NodeId(1)).unwrap(), &opts()).unwrap();
    assert!(r.tag.is_some());
}

#[test]
fn duplicate_label_first_wins_with_diagnostic() {
    let p = plan(
        &[
            src(1, "\\begin{equation}a\\label{d}\\end{equation}", true),
            src(2, "\\begin{equation}b\\label{d}\\end{equation}", true),
        ],
        NumberingMode::Ams,
    );
    assert_eq!(p.label("d").unwrap().node, NodeId(1));
    assert_eq!(p.label("d").unwrap().anchor, "mjx-eqn:d");
    let d = &p.get(NodeId(2)).unwrap().diagnostics;
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].code, warning::DUPLICATE_LABEL);
}

#[test]
fn multiple_tags_and_xypic_and_length_are_errors() {
    let long = "x".repeat(10 * 1024 + 1);
    let p = plan(
        &[
            src(1, "a\\tag{1}\\tag{2}", true),
            src(2, "\\xymatrix{A \\ar[r] & B}", true),
            src(3, &long, true),
        ],
        NumberingMode::None,
    );
    let code = |n| {
        render_formula(p.get(NodeId(n)).unwrap(), &opts())
            .unwrap_err()
            .code
    };
    assert_eq!(code(1), MathErrorCode::MultipleTags);
    assert_eq!(code(2), MathErrorCode::XypicUnsupported);
    assert_eq!(code(3), MathErrorCode::InputTooLong);
    assert_eq!(
        &*p.get(NodeId(2)).unwrap().source,
        "\\xymatrix{A \\ar[r] & B}"
    );
}

#[test]
fn physics_package_is_opt_in() {
    let s = [src(1, "\\abs{x}+\\dv{f}{x}+\\div\\vb{E}", true)];
    let off = plan(&s, NumberingMode::None);
    assert!(render_formula(off.get(NodeId(1)).unwrap(), &opts()).is_err());
    let on = prepare_document(
        &s,
        &MathSettings {
            numbering: NumberingMode::None,
            physics: true,
        },
    );
    render_formula(on.get(NodeId(1)).unwrap(), &opts()).unwrap();
}

#[test]
fn alias_table_and_extensions_render() {
    let p = plan(
        &[
            src(1, "\\require{cancel}\\cancel{x}+\\mbox{if }\\ce{H2O}", true),
            src(2, "\\bra{a}\\ket{b}+\\coloneqq+\\idotsint", true),
            src(3, "\\begin{CD}A @>>> B\\end{CD}", true),
            src(
                4,
                "\\begin{pmatrix}1&0\\\\0&1\\end{pmatrix}\\begin{cases}a&b\\\\c&d\\end{cases}",
                true,
            ),
            src(
                5,
                "\\color{red}{\\mathbb{R}}\\sum_{i=1}^n\\int_0^1\\sqrt[3]{x}",
                true,
            ),
        ],
        NumberingMode::None,
    );
    for n in 1..=5 {
        render_formula(p.get(NodeId(n)).unwrap(), &opts())
            .unwrap_or_else(|e| panic!("formula {n}: {e}"));
    }
}

#[test]
fn r08_numbering_and_macro_changes_invalidate_dependents_only() {
    let before = [
        src(1, "\\begin{equation}a\\label{a}\\end{equation}", true),
        src(2, "\\begin{equation}b\\label{b}\\end{equation}", true),
        src(3, "\\eqref{b}", false),
        src(4, "\\begin{equation*}c\\end{equation*}", true),
        src(5, "\\newcommand{\\m}{1}", true),
        src(6, "\\m", false),
    ];
    let old = plan(&before, NumberingMode::Ams);
    // Insert a numbered formula at the front: every later number shifts.
    let mut inserted = vec![src(10, "\\begin{equation}n\\end{equation}", true)];
    inserted.extend(before.iter().cloned());
    let new = plan(&inserted, NumberingMode::Ams);
    let mut affected = new.affected_since(&old);
    affected.sort();
    assert_eq!(affected, [NodeId(1), NodeId(2), NodeId(3), NodeId(10)]);
    assert_eq!(new.get(NodeId(3)).unwrap().render_body(), "\\text{(3)}");
    // The cache key changes with the numbering environment.
    let theme = ThemeRevision(1);
    assert_ne!(
        old.get(NodeId(3)).unwrap().cache_key(&opts(), theme),
        new.get(NodeId(3)).unwrap().cache_key(&opts(), theme)
    );
    // Changing a macro invalidates formulas after it.
    let mut changed = before.to_vec();
    changed[4] = src(5, "\\newcommand{\\m}{2}", true);
    let new = plan(&changed, NumberingMode::Ams);
    assert_eq!(new.affected_since(&old), [NodeId(5), NodeId(6)]);
    // Switching the numbering mode affects numbered formulas and references.
    let none = plan(&before, NumberingMode::None);
    let mut affected = none.affected_since(&old);
    affected.sort();
    assert_eq!(affected, [NodeId(1), NodeId(2), NodeId(3)]);
}

#[test]
fn cache_key_includes_spec_fields() {
    let p = plan(
        &[src(1, "x", true), src(2, "x", false)],
        NumberingMode::None,
    );
    let theme = ThemeRevision(1);
    let block = p.get(NodeId(1)).unwrap().cache_key(&opts(), theme);
    let inline = p.get(NodeId(2)).unwrap().cache_key(&opts(), theme);
    assert_ne!(block, inline, "display mode");
    let bigger = MathRenderOptions {
        font_size: 20.0,
        ..opts()
    };
    assert_ne!(
        block,
        p.get(NodeId(1)).unwrap().cache_key(&bigger, theme),
        "font size"
    );
    assert_ne!(
        block,
        p.get(NodeId(1))
            .unwrap()
            .cache_key(&opts(), ThemeRevision(2))
    );
    assert_eq!(block.kind, RendererKind::Math);
    assert!(block.numbering.is_some());

    let mut cache = PresentationCache::default();
    let r = render_formula(p.get(NodeId(1)).unwrap(), &opts()).unwrap();
    assert!(r.weight() > 0);
    cache.insert(block.clone(), r);
    assert!(cache.get(&block).is_some());
    assert!(cache.get(&inline).is_none());
}

#[test]
fn r04_old_slow_formula_never_overwrites_new_fast_formula() {
    let mut s = Scheduler::default();
    let id = |rev| TaskIdentity {
        document: DocumentId(1),
        epoch: Epoch(1),
        node: NodeId(7),
        node_revision: NodeRevision(rev),
        theme_revision: ThemeRevision(1),
        kind: RendererKind::Math,
    };
    let request = |rev, tex: &str| TaskRequest {
        identity: id(rev),
        priority: Priority::ActiveEdit,
        debounce: Duration::ZERO,
        input: plan(&[src(7, tex, true)], NumberingMode::None),
    };
    let old = s.schedule(request(1, "\\sum_{i=0}^{n} i"), Duration::ZERO);
    let old_work = s.dispatch(Duration::ZERO).pop().unwrap();
    let new = s.schedule(request(2, "y"), Duration::from_millis(5));
    let new_work = s.dispatch(Duration::from_millis(5)).pop().unwrap();
    let current = |i: &TaskIdentity| i.node_revision == NodeRevision(2);
    let render =
        |w: &sumi_render::Dispatch<MathPlan>| render_task(w.input.get(NodeId(7)).unwrap(), &opts());
    let Completion::Committed(r) = s.complete(new, render(&new_work), &current) else {
        panic!()
    };
    assert_eq!(r.identity.node_revision, NodeRevision(2));
    assert!(old_work.token.is_cancelled());
    assert!(matches!(
        s.complete(old, render(&old_work), &current),
        Completion::Stale
    ));
}
