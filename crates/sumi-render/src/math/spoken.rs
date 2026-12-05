//! Spoken text derived from the TeX source ([A3](../../../../docs/architecture.md#a3):
//! assistive technology and export descriptions read this instead of MathML).

use super::scan::{Tok, TokKind, read_arg, tokenize};

fn word_for_cs(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "alpha",
        "beta" => "beta",
        "gamma" | "Gamma" => "gamma",
        "delta" | "Delta" => "delta",
        "epsilon" | "varepsilon" => "epsilon",
        "zeta" => "zeta",
        "eta" => "eta",
        "theta" | "Theta" | "vartheta" => "theta",
        "iota" => "iota",
        "kappa" => "kappa",
        "lambda" | "Lambda" => "lambda",
        "mu" => "mu",
        "nu" => "nu",
        "xi" | "Xi" => "xi",
        "pi" | "Pi" => "pi",
        "rho" => "rho",
        "sigma" | "Sigma" => "sigma",
        "tau" => "tau",
        "phi" | "Phi" | "varphi" => "phi",
        "chi" => "chi",
        "psi" | "Psi" => "psi",
        "omega" | "Omega" => "omega",
        "sum" => "sum",
        "prod" => "product",
        "int" => "integral",
        "iint" => "double integral",
        "oint" => "contour integral",
        "lim" => "limit",
        "infty" => "infinity",
        "partial" => "partial",
        "nabla" => "nabla",
        "cdot" | "times" => "times",
        "div" => "divided by",
        "pm" => "plus or minus",
        "mp" => "minus or plus",
        "le" | "leq" => "less than or equal to",
        "ge" | "geq" => "greater than or equal to",
        "ne" | "neq" => "not equal to",
        "approx" => "approximately equal to",
        "equiv" => "equivalent to",
        "sim" => "similar to",
        "propto" => "proportional to",
        "in" => "in",
        "notin" => "not in",
        "subset" => "subset of",
        "subseteq" => "subset of or equal to",
        "cup" => "union",
        "cap" => "intersection",
        "forall" => "for all",
        "exists" => "there exists",
        "to" | "rightarrow" => "to",
        "Rightarrow" | "implies" => "implies",
        "iff" | "Leftrightarrow" => "if and only if",
        "mapsto" => "maps to",
        "ldots" | "cdots" | "dots" => "dots",
        "sin" => "sine",
        "cos" => "cosine",
        "tan" => "tangent",
        "log" => "log",
        "ln" => "natural log",
        "exp" => "exponential",
        "\\" | "cr" => ",",
        _ => return None,
    })
}

/// Commands that only change presentation; their arguments are read normally.
fn is_silent(name: &str) -> bool {
    matches!(
        name,
        "left"
            | "right"
            | "big"
            | "Big"
            | "bigg"
            | "Bigg"
            | "displaystyle"
            | "textstyle"
            | "mathrm"
            | "mathbf"
            | "mathit"
            | "mathsf"
            | "mathtt"
            | "mathcal"
            | "mathbb"
            | "mathfrak"
            | "mathscr"
            | "boldsymbol"
            | "operatorname"
            | "color"
            | "begin"
            | "end"
            | "label"
            | "notag"
            | "nonumber"
            | "quad"
            | "qquad"
            | ","
            | ";"
            | ":"
            | "!"
            | " "
    )
}

struct Speaker<'a> {
    src: &'a str,
    toks: Vec<Tok>,
    out: Vec<String>,
}

impl Speaker<'_> {
    fn arg(&mut self, i: usize) -> usize {
        match read_arg(&self.toks, i) {
            Some(arg) => {
                let sub = &self.src[arg.content.clone()];
                self.out.push(spoken_text(sub));
                arg.next
            }
            None => i,
        }
    }

    fn run(&mut self) {
        let mut i = 0;
        while let Some(&tok) = self.toks.get(i) {
            i += 1;
            match tok.kind {
                TokKind::Space | TokKind::Open | TokKind::Close => {}
                TokKind::Other => {
                    let t = tok.text(self.src);
                    let w = match t {
                        "+" => "plus",
                        "-" => "minus",
                        "=" => "equals",
                        "<" => "less than",
                        ">" => "greater than",
                        "/" => "over",
                        "^" => "to the power",
                        "_" => "sub",
                        "'" => "prime",
                        "&" | "$" => "",
                        "(" | ")" | "[" | "]" | "|" => "",
                        t => {
                            self.out.push(t.to_owned());
                            continue;
                        }
                    };
                    if !w.is_empty() {
                        self.out.push(w.to_owned());
                    }
                }
                TokKind::Cs => {
                    let name = tok.name(self.src);
                    match name {
                        "frac" | "dfrac" | "tfrac" | "cfrac" => {
                            self.out.push("fraction".to_owned());
                            i = self.arg(i);
                            self.out.push("over".to_owned());
                            i = self.arg(i);
                            self.out.push("end fraction".to_owned());
                        }
                        "sqrt" => {
                            self.out.push("square root of".to_owned());
                            i = self.arg(i);
                        }
                        "text" | "textrm" | "textit" | "textbf" | "mathrm" => {
                            if let Some(arg) = read_arg(&self.toks, i) {
                                if name.starts_with("text") {
                                    self.out
                                        .push(self.src[arg.content.clone()].trim().to_owned());
                                    i = arg.next;
                                } else {
                                    i = self.arg(i);
                                }
                            }
                        }
                        "tag" => {
                            if let Some(arg) = read_arg(&self.toks, i) {
                                i = arg.next;
                            }
                        }
                        n if is_silent(n) => {}
                        n => match word_for_cs(n) {
                            Some(w) => self.out.push(w.to_owned()),
                            None => self.out.push(n.to_owned()),
                        },
                    }
                }
            }
        }
    }
}

/// Plain-language reading of a TeX formula.
#[must_use]
pub fn spoken_text(tex: &str) -> String {
    let mut s = Speaker {
        src: tex,
        toks: tokenize(tex),
        out: Vec::new(),
    };
    s.run();
    s.out
        .into_iter()
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::spoken_text;

    #[test]
    fn reads_fraction_and_power() {
        assert_eq!(
            spoken_text("\\frac{1}{2} + x^2"),
            "fraction 1 over 2 end fraction plus x to the power 2"
        );
        assert_eq!(
            spoken_text("\\alpha \\leq \\beta"),
            "alpha less than or equal to beta"
        );
    }
}
