//! Neutral vocabulary in what ships (M10, RL-04, ADR 0041).
//!
//! The surfaces a person or a client reads must not use other companies' marks: one key
//! notation's name, and other products' feature names. Checked here: the JSON schemas, the API
//! document, the console's source and its built bundle (when `ui/dist` exists), the
//! third-party notices, and every `dj` help text. Records written by earlier builds still use
//! the old field name; they are read through an alias in the binary and are not a surface.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// Words that must not appear (compared lower case).
const BANNED: &[&str] = &["camelot", "automix", "neural mix"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The banned words found in `text`.
fn found(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    BANNED
        .iter()
        .copied()
        .filter(|w| lower.contains(w))
        .collect()
}

/// Every file under `dir`, recursively.
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn check_files(paths: &[PathBuf], bad: &mut Vec<String>) {
    for p in paths {
        let Ok(bytes) = std::fs::read(p) else {
            continue;
        };
        let words = found(&String::from_utf8_lossy(&bytes));
        if !words.is_empty() {
            bad.push(format!("{}: {words:?}", p.display()));
        }
    }
}

#[test]
fn shipped_files_use_neutral_vocabulary() {
    let root = root();
    let mut paths = Vec::new();
    files(&root.join("schemas"), &mut paths);
    files(&root.join("ui/src"), &mut paths);
    // The built console, when a build exists (CI builds it before the end-to-end run).
    files(&root.join("ui/dist"), &mut paths);
    paths.extend(
        [
            "docs/api.md",
            "ui/index.html",
            "THIRD-PARTY-NOTICES",
            "config/defaults.toml",
        ]
        .map(|p| root.join(p)),
    );
    assert!(
        paths.iter().any(|p| p.ends_with("api.schema.json")),
        "the schemas were not found"
    );
    let mut bad = Vec::new();
    check_files(&paths, &mut bad);
    assert!(
        bad.is_empty(),
        "other companies' marks in shipped files:\n{}",
        bad.join("\n")
    );
}

/// The help text of `dj` and of every subcommand under it, by path.
fn help_texts(path: &mut Vec<String>, out: &mut Vec<(String, String)>) {
    let run = Command::new(env!("CARGO_BIN_EXE_dj"))
        .args(path.iter())
        .arg("--help")
        .output()
        .unwrap();
    assert!(run.status.success(), "dj {path:?} --help failed");
    let text = String::from_utf8_lossy(&run.stdout).into_owned();
    // Subcommands are listed under "Commands:", two spaces in, until a blank line.
    let subcommands: Vec<String> = text
        .lines()
        .skip_while(|l| !l.starts_with("Commands:"))
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| l.strip_prefix("  "))
        .filter(|l| !l.starts_with(' '))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|c| *c != "help")
        .map(str::to_owned)
        .collect();
    out.push((path.join(" "), text));
    for c in subcommands {
        path.push(c);
        help_texts(path, out);
        path.pop();
    }
}

#[test]
fn help_texts_use_neutral_vocabulary() {
    let mut texts = Vec::new();
    help_texts(&mut Vec::new(), &mut texts);
    assert!(
        texts.len() > 10,
        "expected the subcommands' help too, got {}",
        texts.len()
    );
    let bad: Vec<String> = texts
        .iter()
        .filter(|(_, t)| !found(t).is_empty())
        .map(|(p, t)| format!("dj {p} --help: {:?}", found(t)))
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The test can fail: it finds the word where it is.
#[test]
fn the_check_finds_the_words() {
    assert_eq!(found("key: 8A (Camelot)"), ["camelot"]);
    assert_eq!(found("an AutoMix-style blend"), ["automix"]);
    assert!(found("Open Key 1m; stems").is_empty());
}
