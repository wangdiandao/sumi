//! `mermaid` fences through merman ([A4](../../../../docs/architecture.md#a4)).
//!
//! The renderer runs at Mermaid's strict security level with merman's
//! `resvg_safe` SVG pipeline (no `foreignObject`, scripts, event handlers or
//! external resources); [`super::sanitize_svg`] is applied on top. The theme's
//! `diagram.*` tokens become merman's site configuration, so a diagram's own
//! front matter or directives can still choose presentation but never the
//! security level.

use merman::svg::{RenderResourcePolicy, ResourceLimitId, SvgPipeline, SvgRenderOptions};
use merman::{
    CancelReason, MermaidEngine, ParseOptions, RenderError, RenderOutput, RenderRequest, Renderer,
    SourcePresentationConfig, SvgEnvironment, SvgRequest, TerminalDiagnosticClass,
};
use serde_json::{Map, Value, json};

use super::{DiagramBudget, DiagramCancel, DiagramError, DiagramOptions, SourceLocation};

/// Diagram id used when the caller does not supply one.
const DEFAULT_DIAGRAM_ID: &str = "sumi-mermaid";

/// The merman site configuration for `options`.
pub(crate) fn site_config(options: &DiagramOptions) -> Value {
    let tokens = &options.tokens;
    let theme = match tokens.mermaid_theme {
        sumi_theme::MermaidTheme::Default => "default",
        sumi_theme::MermaidTheme::Neutral => "neutral",
        sumi_theme::MermaidTheme::Dark => "dark",
        sumi_theme::MermaidTheme::Forest => "forest",
        sumi_theme::MermaidTheme::Base => "base",
    };
    let gantt: Map<String, Value> = tokens
        .mermaid_gantt
        .iter()
        .filter(|(_, v)| v.is_finite())
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    json!({
        "theme": theme,
        "securityLevel": "strict",
        "sequence": { "showSequenceNumbers": tokens.mermaid_sequence_numbers },
        "flowchart": { "curve": tokens.mermaid_flowchart_curve },
        "gantt": gantt,
    })
}

pub(crate) fn render(
    source: &str,
    options: &DiagramOptions,
    budget: &DiagramBudget,
    cancel: &DiagramCancel,
) -> Result<String, DiagramError> {
    let engine = MermaidEngine::new()
        .with_site_config(SourcePresentationConfig::from_value(site_config(options)));
    let renderer = Renderer::new()
        .with_presentation_engine(engine)
        .with_parse_options(ParseOptions::strict());
    let policy = RenderResourcePolicy::interactive()
        .with_limit(
            ResourceLimitId::MaxSourceBytes,
            budget.max_source_chars.saturating_mul(4).max(1),
        )
        .map_err(|e| DiagramError::Internal(e.to_string()))?;
    let request = SvgRequest {
        environment: SvgEnvironment::deterministic().with_resource_policy(policy),
        options: SvgRenderOptions {
            diagram_id: Some(
                options
                    .diagram_id
                    .clone()
                    .unwrap_or_else(|| DEFAULT_DIAGRAM_ID.into()),
            ),
            ..SvgRenderOptions::default()
        },
        pipeline: Some(SvgPipeline::resvg_safe()),
        ..SvgRequest::default()
    };
    let control = cancel.control().child().with_deadline(budget.timeout);
    let output = renderer
        .render(
            RenderRequest::svg(source, control, request)
                .with_resource_policy(*policy.input_policy()),
        )
        .map_err(|e| map_error(source, e))?;
    match output {
        RenderOutput::Svg(Some(svg)) => Ok(svg.into_parts().0),
        _ => Err(no_diagram()),
    }
}

fn no_diagram() -> DiagramError {
    DiagramError::UnknownType {
        message: "unknown or unsupported Mermaid diagram type".into(),
    }
}

fn map_error(source: &str, error: RenderError) -> DiagramError {
    match error {
        RenderError::NoDiagram => no_diagram(),
        RenderError::Cancelled(c) => match c.reason {
            CancelReason::DeadlineExceeded => DiagramError::Timeout,
            CancelReason::Requested => DiagramError::Cancelled,
        },
        RenderError::ResourceLimitExceeded(r) => DiagramError::TooLarge {
            limit: r.id,
            actual: r.actual,
            maximum: r.maximum,
        },
        RenderError::Parse(diagnostic) => {
            let details = diagnostic.terminal_diagnostic_details();
            match diagnostic.class() {
                TerminalDiagnosticClass::Cancelled => DiagramError::Cancelled,
                TerminalDiagnosticClass::ResourceLimit => DiagramError::TooLarge {
                    limit: "mermaid_theme_evaluation",
                    actual: 0,
                    maximum: 0,
                },
                TerminalDiagnosticClass::Parse
                    if details.code == "merman.parse.no_diagram_detected"
                        || details.code == "merman.parse.unsupported_diagram" =>
                {
                    DiagramError::UnknownType {
                        message: match details.diagram_type {
                            Some(t) => format!("unsupported Mermaid diagram type `{t}`"),
                            None => "unknown or unsupported Mermaid diagram type".into(),
                        },
                    }
                }
                TerminalDiagnosticClass::Parse => DiagramError::Syntax {
                    message: first_line(&diagnostic.terminal_safe_message()),
                    location: details
                        .span
                        .map(|s| SourceLocation::from_byte_range(source, s.start, s.end)),
                },
                _ => DiagramError::Internal(first_line(&diagnostic.terminal_safe_message())),
            }
        }
        other => DiagramError::Internal(first_line(&other.to_string())),
    }
}

fn first_line(message: &str) -> String {
    message.lines().next().unwrap_or_default().trim().to_owned()
}
