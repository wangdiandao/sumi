//! Bundled local macro sets: the alias table and the physics package
//! ([A3](../../../../docs/architecture.md#a3),
//! `docs/design/rendering.md#supported-capabilities`).
//!
//! Every set is plain TeX evaluated by RaTeX's macro expander: macros cannot
//! touch files, the network, system commands or application objects.

/// MathJax commands RaTeX lacks, mapped onto supported constructs. Always on.
/// `\providecommand` keeps a native RaTeX definition if one appears later.
pub const ALIAS_TABLE: &[(&str, &str)] = &[
    // MathJax extension loading: extensions are bundled, so this is a no-op.
    ("\\require", "\\providecommand{\\require}[1]{}"),
    ("\\mbox", "\\providecommand{\\mbox}[1]{\\text{#1}}"),
    ("\\ensuremath", "\\providecommand{\\ensuremath}[1]{#1}"),
    // HTML / CSS hooks have no meaning in native rendering.
    ("\\class", "\\providecommand{\\class}[2]{#2}"),
    ("\\cssId", "\\providecommand{\\cssId}[2]{#2}"),
    ("\\style", "\\providecommand{\\style}[2]{#2}"),
    // amsmath / mathtools helpers.
    ("\\shoveleft", "\\providecommand{\\shoveleft}[1]{#1}"),
    ("\\shoveright", "\\providecommand{\\shoveright}[1]{#1}"),
    (
        "\\idotsint",
        "\\providecommand{\\idotsint}{\\int\\cdots\\int}",
    ),
    (
        "\\eqalign",
        "\\providecommand{\\eqalign}[1]{\\begin{aligned}#1\\end{aligned}}",
    ),
    (
        "\\displaylines",
        "\\providecommand{\\displaylines}[1]{\\begin{gathered}#1\\end{gathered}}",
    ),
    // xfrac / cancel package pieces.
    (
        "\\nicefrac",
        "\\providecommand{\\nicefrac}[2]{{}^{#1}\\!/\\!{}_{#2}}",
    ),
    (
        "\\cancelto",
        "\\providecommand{\\cancelto}[2]{\\cancel{#2}^{\\scriptstyle #1}}",
    ),
];

/// The physics package subset. Off by default; it redefines commands such as
/// `\div`, `\Re` and `\Im` (`docs/design/rendering.md#supported-capabilities`).
pub const PHYSICS_MACROS: &[(&str, &str)] = &[
    ("\\qty", "[1]{\\left(#1\\right)}"),
    ("\\pqty", "[1]{\\left(#1\\right)}"),
    ("\\bqty", "[1]{\\left[#1\\right]}"),
    ("\\Bqty", "[1]{\\left\\{#1\\right\\}}"),
    ("\\vqty", "[1]{\\left\\lvert #1\\right\\rvert}"),
    ("\\abs", "[1]{\\left\\lvert #1\\right\\rvert}"),
    ("\\norm", "[1]{\\left\\lVert #1\\right\\rVert}"),
    ("\\eval", "[1]{\\left.#1\\right\\rvert}"),
    ("\\order", "[1]{\\mathcal{O}\\left(#1\\right)}"),
    ("\\comm", "[2]{\\left[#1,#2\\right]}"),
    ("\\acomm", "[2]{\\left\\{#1,#2\\right\\}}"),
    ("\\pb", "[2]{\\left\\{#1,#2\\right\\}}"),
    ("\\vb", "[1]{\\mathbf{#1}}"),
    ("\\va", "[1]{\\vec{\\mathrm{#1}}}"),
    ("\\vu", "[1]{\\hat{\\mathbf{#1}}}"),
    ("\\vdot", "{\\cdot}"),
    ("\\cross", "{\\times}"),
    ("\\grad", "{\\nabla}"),
    ("\\div", "{\\nabla\\cdot}"),
    ("\\curl", "{\\nabla\\times}"),
    ("\\laplacian", "{\\nabla^2}"),
    ("\\dd", "{\\mathrm{d}}"),
    ("\\dv", "[2]{\\frac{\\mathrm{d}#1}{\\mathrm{d}#2}}"),
    ("\\pdv", "[2]{\\frac{\\partial #1}{\\partial #2}}"),
    ("\\fdv", "[2]{\\frac{\\delta #1}{\\delta #2}}"),
    ("\\bra", "[1]{\\left\\langle #1\\right\\rvert}"),
    ("\\ket", "[1]{\\left\\lvert #1\\right\\rangle}"),
    (
        "\\braket",
        "[2]{\\left\\langle #1\\middle\\vert #2\\right\\rangle}",
    ),
    (
        "\\ketbra",
        "[2]{\\left\\lvert #1\\right\\rangle\\!\\left\\langle #2\\right\\rvert}",
    ),
    ("\\ev", "[1]{\\left\\langle #1\\right\\rangle}"),
    (
        "\\mel",
        "[3]{\\left\\langle #1\\middle\\vert #2\\middle\\vert #3\\right\\rangle}",
    ),
    ("\\Re", "{\\operatorname{Re}}"),
    ("\\Im", "{\\operatorname{Im}}"),
    ("\\tr", "{\\operatorname{tr}}"),
    ("\\Tr", "{\\operatorname{Tr}}"),
    ("\\rank", "{\\operatorname{rank}}"),
    ("\\erf", "{\\operatorname{erf}}"),
    ("\\Res", "{\\operatorname{Res}}"),
    ("\\qq", "[1]{\\quad\\text{#1}\\quad}"),
    ("\\mqty", "[1]{\\begin{matrix}#1\\end{matrix}}"),
    ("\\pmqty", "[1]{\\begin{pmatrix}#1\\end{pmatrix}}"),
    ("\\bmqty", "[1]{\\begin{bmatrix}#1\\end{bmatrix}}"),
    ("\\vmqty", "[1]{\\begin{vmatrix}#1\\end{vmatrix}}"),
];

/// Commands the physics package redefines that exist without it; shown in the
/// notice before enabling the package.
pub const PHYSICS_REDEFINED: &[&str] = &["\\div", "\\Re", "\\Im", "\\bra", "\\ket", "\\braket"];

/// Builds the preamble for the bundled sets.
pub(crate) fn bundled_preamble(physics: bool) -> String {
    let mut out = String::new();
    for (_, def) in ALIAS_TABLE {
        out.push_str(def);
    }
    if physics {
        for (name, rest) in PHYSICS_MACROS {
            out.push_str("\\providecommand{");
            out.push_str(name);
            out.push_str("}{}\\renewcommand{");
            out.push_str(name);
            out.push('}');
            out.push_str(rest);
        }
    }
    out
}
