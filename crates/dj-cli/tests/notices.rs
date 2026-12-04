//! `THIRD-PARTY-NOTICES` (M10, RL-03): generated here and checked here.
//!
//! The file lists every crate compiled into the `dj` binary in the sellable configuration
//! (default features, Apple Silicon, normal dependencies), with its licence text and copyright
//! lines, and the few more a build with the licence check adds (`licence-check`, RL-08), marked
//! as such, so that one file serves both; the packages in the console's bundle (`ui/third-party-notices.txt`, written by
//! `npm run notices` in `ui/`); code vendored inside crates that tools cannot see
//! (`notices/hand-kept.toml`); and every model the manifest marks `ship = "yes"`.
//!
//! Regenerate with `DJ_UPDATE_GOLDEN=1 cargo test -p dj-cli --test notices` and review the diff.
//! The tests fail when a shipped crate is missing, when the file is stale, or when an MPL-2.0
//! crate is not the unmodified crates.io release.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const TARGET: &str = "aarch64-apple-darwin";
const NOTICES: &str = "THIRD-PARTY-NOTICES";
const REGENERATE: &str = "DJ_UPDATE_GOLDEN=1 cargo test -p dj-cli --test notices";
/// The one feature a sellable build may add (`scripts/app --licence-check`).
const LICENCE_CHECK: &str = "dj-cli/licence-check";

/// Preference among the terms of an `OR`: the shortest well-known texts first.
const PREFERENCE: &[&str] = &[
    "MIT",
    "Apache-2.0",
    "Zlib",
    "BSD-3-Clause",
    "BSD-2-Clause",
    "ISC",
    "Unicode-3.0",
    "MPL-2.0",
    "BSL-1.0",
    "CC0-1.0",
    "Unlicense",
    "MIT-0",
    "0BSD",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

struct Crate {
    name: String,
    version: String,
    license: String,
    repository: Option<String>,
    authors: Vec<String>,
    dir: PathBuf,
    registry: bool,
    /// Only in a build with the licence check.
    licence_check_only: bool,
    /// A crate of this repository (a path dependency).
    ours: bool,
}

/// The third-party crates compiled into the `dj` binary (see [`binary_crates`]).
fn shipped_crates() -> Vec<Crate> {
    let mut crates = binary_crates();
    crates.retain(|c| !c.ours);
    crates
}

/// The crates in the `dj` binary of either sellable configuration: default features, and
/// default features with the licence check (those marked). This repository's own are included
/// (`ours`): code under its own terms can be vendored in one of them (`notices/hand-kept.toml`).
fn binary_crates() -> Vec<Crate> {
    let default = crates_with(&[]);
    let mut all = crates_with(&["--features", LICENCE_CHECK]);
    for c in &mut all {
        c.licence_check_only = !default
            .iter()
            .any(|d| d.name == c.name && d.version == c.version);
    }
    assert!(
        default.iter().all(|d| all
            .iter()
            .any(|c| c.name == d.name && c.version == d.version)),
        "the licence check removes a crate"
    );
    all
}

/// The external crates in the `dj` binary: normal dependencies of `dj-cli`, default features
/// and `features`.
fn crates_with(features: &[&str]) -> Vec<Crate> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(["--filter-platform", TARGET, "--manifest-path"])
        .arg(root().join("Cargo.toml"))
        .args(features)
        .output()
        .expect("cargo metadata runs");
    assert!(
        out.status.success(),
        "cargo metadata: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: Value = serde_json::from_slice(&out.stdout).expect("cargo metadata JSON");
    let packages: HashMap<&str, &Value> = meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| (p["id"].as_str().expect("id"), p))
        .collect();
    let nodes: HashMap<&str, &Value> = meta["resolve"]["nodes"]
        .as_array()
        .expect("resolve")
        .iter()
        .map(|n| (n["id"].as_str().expect("id"), n))
        .collect();
    let root_id = packages
        .values()
        .find(|p| p["name"] == "dj-cli")
        .and_then(|p| p["id"].as_str())
        .expect("dj-cli in metadata");
    let mut seen = std::collections::BTreeSet::new();
    let mut stack = vec![root_id];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        for dep in nodes[id]["deps"].as_array().expect("deps") {
            let normal = dep["dep_kinds"]
                .as_array()
                .expect("dep_kinds")
                .iter()
                .any(|k| k["kind"].is_null());
            if normal {
                stack.push(dep["pkg"].as_str().expect("pkg"));
            }
        }
    }
    let mut crates: Vec<Crate> = seen
        .into_iter()
        .map(|id| packages[id])
        .map(|p| {
            let manifest = PathBuf::from(p["manifest_path"].as_str().expect("manifest_path"));
            Crate {
                name: p["name"].as_str().expect("name").to_owned(),
                version: p["version"].as_str().expect("version").to_owned(),
                license: p["license"].as_str().unwrap_or("").to_owned(),
                repository: p["repository"].as_str().map(str::to_owned),
                authors: p["authors"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|s| s.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default(),
                dir: manifest.parent().expect("package dir").to_path_buf(),
                registry: p["source"]
                    .as_str()
                    .is_some_and(|s| s == "registry+https://github.com/rust-lang/crates.io-index"),
                licence_check_only: false,
                ours: p["source"].is_null(),
            }
        })
        .collect();
    crates.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    crates
}

/// An SPDX expression as alternatives, each a list of terms that all apply (`/` is an old `OR`).
fn alternatives(expression: &str) -> Vec<Vec<String>> {
    let spaced = expression
        .replace('/', " OR ")
        .replace('(', " ( ")
        .replace(')', " ) ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut i = 0;
    let result = or(&tokens, &mut i);
    assert_eq!(
        i,
        tokens.len(),
        "cannot read licence expression {expression:?}"
    );
    result
}

fn or(t: &[&str], i: &mut usize) -> Vec<Vec<String>> {
    let mut alts = and(t, i);
    while t.get(*i) == Some(&"OR") {
        *i += 1;
        alts.extend(and(t, i));
    }
    alts
}

fn and(t: &[&str], i: &mut usize) -> Vec<Vec<String>> {
    let mut alts = atom(t, i);
    while t.get(*i) == Some(&"AND") {
        *i += 1;
        let right = atom(t, i);
        alts = alts
            .iter()
            .flat_map(|l| {
                right.iter().map(move |r| {
                    let mut terms = l.clone();
                    terms.extend(r.iter().cloned());
                    terms
                })
            })
            .collect();
    }
    alts
}

fn atom(t: &[&str], i: &mut usize) -> Vec<Vec<String>> {
    let token = *t.get(*i).expect("licence expression ends early");
    *i += 1;
    if token == "(" {
        let inner = or(t, i);
        assert_eq!(t.get(*i), Some(&")"), "unbalanced licence expression");
        *i += 1;
        return inner;
    }
    let mut term = token.to_owned();
    if t.get(*i) == Some(&"WITH") {
        term = format!("{term} WITH {}", t[*i + 1]);
        *i += 2;
    }
    vec![vec![term]]
}

/// Which licence a text is, from its wording; `None` when it cannot tell.
fn classify(text: &str) -> Option<&'static str> {
    let t = text.to_lowercase();
    if t.contains("llvm exceptions") {
        Some("Apache-2.0 WITH LLVM-exception")
    } else if t.contains("apache license") && t.contains("version 2.0") {
        Some("Apache-2.0")
    } else if t.contains("mozilla public license") {
        Some("MPL-2.0")
    } else if t.contains("unicode") && t.contains("data files and software") {
        Some("Unicode-3.0")
    } else if t.contains("boost software license") {
        Some("BSL-1.0")
    } else if t.contains("creative commons") && t.contains("cc0") {
        Some("CC0-1.0")
    } else if t.contains("free and unencumbered software released into the public domain") {
        Some("Unlicense")
    } else if t.contains("permission is hereby granted, free of charge") {
        if t.contains("the above copyright notice and this permission notice") {
            Some("MIT")
        } else {
            Some("MIT-0")
        }
    } else if t.contains("redistribution and use in source and binary forms") {
        if t.contains("neither the name") || t.contains("names of its contributors") {
            Some("BSD-3-Clause")
        } else {
            Some("BSD-2-Clause")
        }
    } else if t.contains("this software is provided 'as-is'") {
        Some("Zlib")
    } else if t.contains("permission to use, copy, modify, and/or distribute") {
        if t.contains("above copyright notice and this permission notice appear") {
            Some("ISC")
        } else {
            Some("0BSD")
        }
    } else {
        None
    }
}

struct LicenceFile {
    name: String,
    text: String,
    kind: Option<&'static str>,
    notice: bool,
}

fn licence_files(dir: &Path) -> Vec<LicenceFile> {
    let mut files: Vec<LicenceFile> = std::fs::read_dir(dir)
        .expect("package dir")
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            let licence = ["license", "licence", "copying", "unlicense"]
                .iter()
                .any(|p| lower.starts_with(p));
            let notice = lower.starts_with("notice");
            if !(licence || notice) || lower.ends_with(".rs") {
                return None;
            }
            let text = std::fs::read_to_string(e.path()).ok()?;
            Some(LicenceFile {
                kind: if notice { None } else { classify(&text) },
                name,
                text,
                notice,
            })
        })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

fn rank(term: &str) -> usize {
    PREFERENCE
        .iter()
        .position(|p| *p == term)
        .unwrap_or(PREFERENCE.len() + 1)
}

fn canonical(term: &str) -> Option<String> {
    std::fs::read_to_string(root().join("notices/licenses").join(format!("{term}.txt"))).ok()
}

/// Copyright lines: a line naming copyright with a year or a symbol, not template text.
fn copyright_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().trim_start_matches(['*', '/', '#', ' ']).trim())
        .filter(|l| {
            let lower = l.to_lowercase();
            (lower.starts_with("copyright") || l.starts_with('©'))
                && l.chars().any(|c| c.is_ascii_digit() || c == '©')
                && !lower.contains("[yyyy]")
                && !lower.contains("<year>")
        })
        .map(str::to_owned)
        .collect()
}

/// Identical texts (by words) are printed once and referred to by number.
#[derive(Default)]
struct Texts {
    by_key: HashMap<String, usize>,
    list: Vec<(String, String)>,
}

impl Texts {
    fn add(&mut self, title: &str, text: &str) -> usize {
        let key = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(&n) = self.by_key.get(&key) {
            return n;
        }
        // Some packages ship CRLF line endings; the notices use LF throughout.
        let text = text.replace("\r\n", "\n");
        self.list
            .push((title.to_owned(), text.trim_end().to_owned()));
        let n = self.list.len();
        self.by_key.insert(key, n);
        n
    }
}

fn patched_crates() -> Vec<String> {
    let text = std::fs::read_to_string(root().join("Cargo.toml")).expect("Cargo.toml");
    let manifest: toml::Table = toml::from_str(&text).expect("Cargo.toml parses");
    manifest
        .get("patch")
        .and_then(|p| p.as_table())
        .map(|sources| {
            sources
                .values()
                .filter_map(|s| s.as_table())
                .flat_map(|t| t.keys().cloned())
                .collect()
        })
        .unwrap_or_default()
}

fn generate() -> String {
    let crates = shipped_crates();
    let patched = patched_crates();
    let mut texts = Texts::default();
    let mut out = String::new();
    let mut problems = Vec::new();

    let _ = writeln!(
        out,
        "THIRD-PARTY NOTICES\n\nThis software contains the third-party components listed below. \
         Each is used under\nthe licence named with it; the licence texts follow at the end, \
         numbered. Where a\ncomponent may be used under a choice of licences, the one marked \
         \"used under\" is\nthe one this software relies on.\n\nGenerated by crates/dj-cli/tests/notices.rs from \
         Cargo.lock (the dj binary, default\nfeatures, {TARGET}; the crates a build with the \
         licence check adds are marked),\nui/third-party-notices.txt, notices/hand-kept.toml and \
         models/MANIFEST.toml. Do not edit:\nrun `{REGENERATE}`.\n"
    );

    let _ = writeln!(
        out,
        "\n== 1. Rust crates compiled into the dj binary ({}) ==\n",
        crates.len()
    );
    for c in &crates {
        if c.license.is_empty() {
            problems.push(format!("{} {}: no licence declared", c.name, c.version));
            continue;
        }
        let files = licence_files(&c.dir);
        let alts = alternatives(&c.license);
        let covered = |alt: &[String]| {
            alt.iter()
                .filter(|t| !files.iter().any(|f| f.kind == Some(t.as_str())))
                .count()
        };
        let best = alts
            .iter()
            .filter(|alt| {
                alt.iter().all(|t| {
                    files.iter().any(|f| f.kind == Some(t.as_str())) || canonical(t).is_some()
                })
            })
            .min_by_key(|alt| (covered(alt), alt.iter().map(|t| rank(t)).sum::<usize>()));
        let Some(chosen) = best else {
            problems.push(format!(
                "{} {}: no licence text found for {:?} (add one to notices/licenses/)",
                c.name, c.version, c.license
            ));
            continue;
        };
        let used = chosen.join(" AND ");
        let _ = writeln!(out, "{} {}", c.name, c.version);
        if c.licence_check_only {
            let _ = writeln!(
                out,
                "  Only in a build with the licence check (the licence-check feature)"
            );
        }
        if used == c.license {
            let _ = writeln!(out, "  Licence: {}", c.license);
        } else {
            let _ = writeln!(out, "  Licence: {} (used under {used})", c.license);
        }
        if let Some(repo) = &c.repository {
            let _ = writeln!(out, "  Source: {repo}");
        }
        let mut refs = Vec::new();
        let mut copyrights = Vec::new();
        for f in &files {
            let include = f.notice
                || f.kind.is_some_and(|k| chosen.iter().any(|t| t == k))
                || f.kind.is_none();
            if include {
                copyrights.extend(copyright_lines(&f.text));
                let n = texts.add(&format!("{} {}, {}", c.name, c.version, f.name), &f.text);
                refs.push(format!("[{n}] ({})", f.name));
            }
        }
        for term in chosen {
            if !files.iter().any(|f| f.kind == Some(term.as_str())) {
                let text = canonical(term).unwrap_or_default();
                let n = texts.add(&format!("{term} (standard text)"), &text);
                refs.push(format!(
                    "[{n}] (standard {term} text; the package ships no licence file)"
                ));
            }
        }
        copyrights.dedup();
        if copyrights.is_empty() {
            let who = if c.authors.is_empty() {
                format!("the {} authors", c.name)
            } else {
                c.authors.join(", ")
            };
            let _ = writeln!(out, "  Copyright: {who} (from the package's metadata)");
        } else {
            for line in &copyrights {
                let _ = writeln!(out, "  {line}");
            }
        }
        let _ = writeln!(out, "  Licence text: {}", refs.join(", "));
        if chosen.iter().any(|t| t == "MPL-2.0") {
            if !c.registry || patched.contains(&c.name) {
                problems.push(format!(
                    "{} {}: MPL-2.0 code that is not the unmodified crates.io release; the notice \
                     must point to the modified source (RL-03)",
                    c.name, c.version
                ));
            }
            let _ = writeln!(
                out,
                "  MPL-2.0: used unmodified. Its source is available at \
                 https://crates.io/crates/{}/{}{}",
                c.name,
                c.version,
                c.repository
                    .as_ref()
                    .map(|r| format!(" and {r}"))
                    .unwrap_or_default()
            );
        }
        out.push('\n');
    }

    let ui = std::fs::read_to_string(root().join("ui/third-party-notices.txt"))
        .expect("ui/third-party-notices.txt (run `npm run notices` in ui/)");
    let _ = writeln!(out, "\n== 2. The console (web UI bundle) ==\n");
    out.push_str(ui.trim_end());
    out.push_str("\n\n");

    let _ = writeln!(
        out,
        "\n== 3. Code inside the crates above, under its own terms ==\n"
    );
    let hand: toml::Table = toml::from_str(
        &std::fs::read_to_string(root().join("notices/hand-kept.toml")).expect("hand-kept.toml"),
    )
    .expect("hand-kept.toml parses");
    let every = binary_crates();
    let by_name: BTreeMap<&str, &Crate> = every.iter().map(|c| (c.name.as_str(), c)).collect();
    for comp in hand["component"].as_array().expect("[[component]]") {
        let s = |k: &str| comp.get(k).and_then(|v| v.as_str()).unwrap_or_default();
        let Some(host) = by_name.get(s("inside_crate")) else {
            problems.push(format!(
                "notices/hand-kept.toml: {} is inside {}, which is no longer in the dj binary",
                s("name"),
                s("inside_crate")
            ));
            continue;
        };
        let _ = writeln!(out, "{}", s("name"));
        let inside = if host.ours {
            format!("{} (part of this software)", host.name)
        } else {
            format!("{} {}", host.name, host.version)
        };
        let _ = writeln!(
            out,
            "  Inside: {inside}\n  Licence: {}\n  {}",
            s("license"),
            s("note")
        );
        let mut refs = Vec::new();
        for file in comp
            .get("files")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            match std::fs::read_to_string(host.dir.join(file)) {
                Ok(text) => {
                    for line in copyright_lines(&text) {
                        let _ = writeln!(out, "  {line}");
                    }
                    let n = texts.add(&format!("{}, {file}", s("name")), &text);
                    refs.push(format!("[{n}] ({file})"));
                }
                Err(e) => problems.push(format!("{}: {file}: {e}", s("name"))),
            }
        }
        if !s("text").is_empty() {
            let n = texts.add(s("name"), s("text"));
            refs.push(format!("[{n}]"));
        }
        if !refs.is_empty() {
            let _ = writeln!(out, "  Licence text: {}", refs.join(", "));
        }
        out.push('\n');
    }

    let _ = writeln!(out, "\n== 4. Model files ==\n");
    let manifest: toml::Table = toml::from_str(
        &std::fs::read_to_string(root().join("models/MANIFEST.toml")).expect("manifest"),
    )
    .expect("manifest parses");
    for m in manifest["model"].as_array().expect("[[model]]") {
        let s = |k: &str| m.get(k).and_then(|v| v.as_str()).unwrap_or_default();
        if s("ship") != "yes" {
            continue;
        }
        let _ = writeln!(
            out,
            "{} ({})\n  Code: {}; weights: {}\n  Upstream: {}\n  Training data: {}",
            s("name"),
            s("file"),
            s("code_license"),
            s("weights_license"),
            s("upstream"),
            s("training_data")
        );
        let mut refs = Vec::new();
        for file in m["license_files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            let text = std::fs::read_to_string(root().join("models").join(file))
                .unwrap_or_else(|e| panic!("models/{file}: {e}"));
            for line in copyright_lines(&text) {
                let _ = writeln!(out, "  {line}");
            }
            let n = texts.add(&format!("{}, {file}", s("name")), &text);
            refs.push(format!("[{n}] ({file})"));
        }
        let _ = writeln!(out, "  Licence text: {}\n", refs.join(", "));
    }

    let _ = writeln!(
        out,
        "\n== 5. Inside the app bundle, beside the dj binary ==\n"
    );
    for b in hand
        .get("bundled")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let s = |k: &str| b.get(k).and_then(|v| v.as_str()).unwrap_or_default();
        let _ = writeln!(
            out,
            "{} {}\n  Licence: {}\n  Source: {}\n  {}",
            s("name"),
            s("version"),
            s("license"),
            s("source"),
            s("note")
        );
        match std::fs::read_to_string(root().join(s("license_file"))) {
            Ok(text) => {
                for line in copyright_lines(&text) {
                    let _ = writeln!(out, "  {line}");
                }
                let n = texts.add(&format!("{} {}, LICENSE", s("name"), s("version")), &text);
                let _ = writeln!(out, "  Licence text: [{n}] (LICENSE)\n");
            }
            Err(e) => problems.push(format!("{}: {}: {e}", s("name"), s("license_file"))),
        }
    }

    assert!(
        problems.is_empty(),
        "THIRD-PARTY-NOTICES cannot be generated:\n  {}",
        problems.join("\n  ")
    );

    let _ = writeln!(out, "\n== Licence texts ==");
    for (i, (title, text)) in texts.list.iter().enumerate() {
        let _ = writeln!(out, "\n---- [{}] {title} ----\n\n{text}", i + 1);
    }
    out
}

#[test]
fn notices_are_current() {
    let fresh = generate();
    let path = root().join(NOTICES);
    if std::env::var_os("DJ_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &fresh).expect("write THIRD-PARTY-NOTICES");
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == fresh,
        "{NOTICES} is stale (a dependency, the UI notices, the hand-kept list or the model \
         manifest changed). Run `{REGENERATE}` and review the diff."
    );
}

#[test]
fn every_shipped_crate_is_in_the_notices() {
    let committed = std::fs::read_to_string(root().join(NOTICES)).unwrap_or_default();
    let missing: Vec<String> = shipped_crates()
        .iter()
        .map(|c| format!("{} {}", c.name, c.version))
        .filter(|entry| !committed.lines().any(|l| l == entry))
        .collect();
    assert!(
        missing.is_empty(),
        "crates in the dj binary missing from {NOTICES}: {missing:?}. Run `{REGENERATE}`."
    );
}

#[test]
fn licence_expressions_are_read_as_alternatives() {
    assert_eq!(
        alternatives("(MIT OR Apache-2.0) AND Unicode-3.0"),
        [
            vec!["MIT", "Unicode-3.0"],
            vec!["Apache-2.0", "Unicode-3.0"]
        ]
    );
    assert_eq!(
        alternatives("MIT/Apache-2.0"),
        [vec!["MIT"], vec!["Apache-2.0"]]
    );
    assert_eq!(
        alternatives("CC0-1.0 OR Apache-2.0 WITH LLVM-exception"),
        [vec!["CC0-1.0"], vec!["Apache-2.0 WITH LLVM-exception"]]
    );
}

#[test]
fn texts_are_recognised() {
    assert_eq!(classify(&canonical("MIT").expect("MIT text")), Some("MIT"));
    assert_eq!(
        classify(&canonical("Apache-2.0").expect("Apache text")),
        Some("Apache-2.0")
    );
    assert_eq!(classify("some other words"), None);
}

/// RL-07: the Sparkle the app bundles (`scripts/fetch-sparkle`) is the one the notices name.
#[test]
fn the_bundled_sparkle_is_the_one_in_the_notices() {
    let script = std::fs::read_to_string(root().join("scripts/fetch-sparkle")).expect("script");
    let pinned = script
        .lines()
        .find_map(|l| l.strip_prefix("version="))
        .expect("scripts/fetch-sparkle pins a version");
    let hand: toml::Table = toml::from_str(
        &std::fs::read_to_string(root().join("notices/hand-kept.toml")).expect("hand-kept.toml"),
    )
    .expect("hand-kept.toml parses");
    let sparkle = hand["bundled"]
        .as_array()
        .expect("[[bundled]]")
        .iter()
        .find(|b| b["name"].as_str() == Some("Sparkle"))
        .expect("a Sparkle entry");
    assert_eq!(sparkle["version"].as_str(), Some(pinned));
    assert!(
        sparkle["license_file"]
            .as_str()
            .is_some_and(|f| f.contains(pinned)),
        "the licence file is the pinned version's"
    );
}
