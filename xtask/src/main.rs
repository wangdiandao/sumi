//! Repository automation.
//!
//! `cargo run -p xtask -- deps` checks the workspace dependency rules from
//! `docs/architecture.md#workspace-module-layout`:
//! - only `sumi-editor` and `sumi-app` may (transitively) depend on the GPUI stack;
//! - a crate may depend directly only on crates reachable from it in the
//!   architecture DAG.
//!
//! The same check runs as a test, so `cargo test --workspace` guards it.
//!
//! `cargo run -p xtask -- dist` builds the installers and checksums of
//! `docs/release.md#installer-packaging` for the host platform (see
//! [`dist`]).

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, ExitCode};

mod dist;

/// Allowed direct edges of the architecture DAG.
const DAG: &[(&str, &[&str])] = &[
    ("sumi-text", &[]),
    ("sumi-syntax", &["sumi-text"]),
    ("sumi-document", &["sumi-syntax"]),
    ("sumi-config", &[]),
    ("sumi-theme", &["sumi-config"]),
    ("sumi-render", &["sumi-document", "sumi-theme"]),
    ("sumi-persist", &["sumi-document", "sumi-config"]),
    ("sumi-workspace", &["sumi-text", "sumi-config"]),
    ("sumi-host", &[]),
    ("sumi-export", &["sumi-render", "sumi-host"]),
    ("sumi-spell", &["sumi-config"]),
    ("sumi-net", &["sumi-config"]),
    ("sumi-editor", &["sumi-render", "sumi-spell"]),
    (
        "sumi-app",
        &[
            "sumi-editor",
            "sumi-persist",
            "sumi-workspace",
            "sumi-export",
            "sumi-net",
        ],
    ),
];

const UI_CRATES: &[&str] = &["sumi-editor", "sumi-app"];

fn is_gpui(name: &str) -> bool {
    name == "gpui-kit" || name.starts_with("gpui-") || name == "gpui"
}

fn reachable(from: &str) -> BTreeSet<&'static str> {
    let edges: BTreeMap<&str, &[&str]> = DAG.iter().copied().collect();
    let mut out = BTreeSet::new();
    let mut stack: Vec<&str> = edges.get(from).map(|e| e.to_vec()).unwrap_or_default();
    while let Some(n) = stack.pop() {
        if let Some((&k, _)) = edges.get_key_value(n)
            && out.insert(k)
        {
            stack.extend(edges[k].iter().copied());
        }
    }
    out
}

/// Returns the list of violations.
fn check(metadata: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let packages = metadata["packages"].as_array().cloned().unwrap_or_default();
    let id_to_name: BTreeMap<String, String> = packages
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?.to_owned(), p["name"].as_str()?.to_owned())))
        .collect();
    let members: BTreeSet<String> = metadata["workspace_members"]
        .as_array()
        .map(|m| {
            m.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    // Resolved graph (normal dependencies only).
    let mut graph: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Some(nodes) = metadata["resolve"]["nodes"].as_array() {
        for n in nodes {
            let Some(id) = n["id"].as_str() else { continue };
            let deps = n["deps"]
                .as_array()
                .map(|d| {
                    d.iter()
                        .filter(|dep| {
                            dep["dep_kinds"]
                                .as_array()
                                .is_none_or(|kinds| kinds.iter().any(|k| k["kind"].is_null()))
                        })
                        .filter_map(|dep| dep["pkg"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            graph.insert(id.to_owned(), deps);
        }
    }
    for member in &members {
        let Some(name) = id_to_name.get(member) else {
            continue;
        };
        if !name.starts_with("sumi-") {
            continue;
        }
        let Some(direct) = graph.get(member) else {
            continue;
        };
        // Direct internal edges must follow the DAG.
        let allowed = reachable(name);
        for dep in direct {
            let dep_name = &id_to_name[dep];
            if dep_name.starts_with("sumi-") && !allowed.contains(dep_name.as_str()) {
                problems.push(format!("{name} must not depend on {dep_name}"));
            }
        }
        // GPUI isolation (transitive).
        if !UI_CRATES.contains(&name.as_str()) {
            let mut seen = BTreeSet::new();
            let mut stack = direct.clone();
            while let Some(d) = stack.pop() {
                if !seen.insert(d.clone()) {
                    continue;
                }
                let dn = &id_to_name[&d];
                if is_gpui(dn) {
                    problems.push(format!("{name} pulls in GPUI crate {dn}"));
                    break;
                }
                if let Some(next) = graph.get(&d) {
                    stack.extend(next.iter().cloned());
                }
            }
        }
        if !DAG.iter().any(|(n, _)| n == name) {
            problems.push(format!("{name} is not part of the architecture DAG"));
        }
    }
    problems
}

fn metadata() -> Result<Value, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--locked"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("deps") => deps(),
        Some("dist") => match dist::main(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!(
                "usage: cargo run -p xtask -- deps\n       \
                 cargo run -p xtask -- dist [--target <triple>] [--out <dir>] [--no-build]"
            );
            ExitCode::FAILURE
        }
    }
}

fn deps() -> ExitCode {
    match metadata() {
        Ok(m) => {
            let problems = check(&m);
            for p in &problems {
                eprintln!("error: {p}");
            }
            if problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("cargo metadata failed: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_dependency_rules_hold() {
        let m = metadata().expect("cargo metadata");
        let problems = check(&m);
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn reachability() {
        let r = reachable("sumi-app");
        assert!(r.contains("sumi-text") && r.contains("sumi-config") && r.contains("sumi-editor"));
        assert!(!reachable("sumi-document").contains("sumi-config"));
    }
}
