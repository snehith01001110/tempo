//! Embeds the git commit the binary was built from (`DJ_BUILD_COMMIT`), so feedback records
//! say which build made each transition. Outside a git checkout it is `unknown`. Compiles the
//! Swift bridge to Apple's Music Understanding framework where the SDK has it (ST-06).

use std::process::Command;

fn main() {
    let commit = git(&["rev-parse", "--short=12", "HEAD"]);
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
        .is_some_and(|s| !s.trim().is_empty());
    let value = match commit {
        Some(c) if dirty => format!("{}-dirty", c.trim()),
        Some(c) => c.trim().to_owned(),
        None => "unknown".to_owned(),
    };
    println!("cargo:rustc-env=DJ_BUILD_COMMIT={value}");
    // Rebuild when HEAD moves. In a worktree `.git` is a file naming the real git directory.
    if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
        let dir = dir.trim();
        println!("cargo:rerun-if-changed={dir}/HEAD");
        println!("cargo:rerun-if-changed={dir}/index");
        if let Some(head) = std::fs::read_to_string(format!("{dir}/HEAD")).ok()
            && let Some(r) = head.trim().strip_prefix("ref: ")
        {
            println!("cargo:rerun-if-changed={dir}/{r}");
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
    music_understanding();
}

/// Compiles the bridge to Apple's Music Understanding framework (ST-06) into a static library
/// with a C interface, when the `system-analysis` feature is on and the SDK has the framework
/// (the macOS 27 SDK). Otherwise the bridge is left out and `dj` reports the source as not in
/// this build; nothing else changes. The framework is weakly linked, so a binary built here
/// still starts on an older macOS and answers "absent" there.
fn music_understanding() {
    println!("cargo:rustc-check-cfg=cfg(dj_music_understanding)");
    println!("cargo:rerun-if-changed=swift/music_understanding.swift");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    if std::env::var_os("CARGO_FEATURE_SYSTEM_ANALYSIS").is_none()
        || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos")
    {
        return;
    }
    let Some(sdk) = xcrun(&["--sdk", "macosx", "--show-sdk-path"]) else {
        println!("cargo:warning=no macOS SDK found: Apple's music analysis is left out");
        return;
    };
    let sdk = sdk.trim().to_owned();
    if !std::path::Path::new(&sdk)
        .join("System/Library/Frameworks/MusicUnderstanding.framework")
        .exists()
    {
        // CI's runner has the macOS 26 SDK: the build goes on without the bridge.
        return;
    }
    let Some(swiftc) = xcrun(&["--sdk", "macosx", "--find", "swiftc"]) else {
        println!("cargo:warning=no swiftc found: Apple's music analysis is left out");
        return;
    };
    let swiftc = swiftc.trim().to_owned();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap_or_default());
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x86_64",
        _ => "arm64",
    };
    let deployment =
        std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "11.0".to_owned());
    let lib = out.join("libdj_music_understanding.a");
    let status = Command::new(&swiftc)
        .args([
            "-emit-library",
            "-static",
            "-parse-as-library",
            "-O",
            "-swift-version",
            "5",
            "-module-name",
            "DjMusicUnderstanding",
            "-sdk",
            &sdk,
            "-target",
            &format!("{arch}-apple-macos{deployment}"),
            "-module-cache-path",
        ])
        .arg(out.join("swift-module-cache"))
        .arg("swift/music_understanding.swift")
        .arg("-o")
        .arg(&lib)
        .status();
    // The SDK has the framework, so a failure here is a fault in the bridge: stop the build
    // rather than make a binary that silently lacks it.
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => panic!("swiftc failed on swift/music_understanding.swift ({s})"),
        Err(e) => panic!("could not run swiftc: {e}"),
    }
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=dj_music_understanding");
    // The Swift runtime: the system's, plus the toolchain's back-deployment shims.
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    if let Some(bin) = std::path::Path::new(&swiftc).parent()
        && let Some(usr) = bin.parent()
    {
        println!(
            "cargo:rustc-link-search=native={}",
            usr.join("lib/swift/macosx").display()
        );
    }
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    for framework in ["Foundation", "AVFoundation", "CoreMedia"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,MusicUnderstanding");
    println!("cargo:rustc-cfg=dj_music_understanding");
}

fn xcrun(args: &[&str]) -> Option<String> {
    let out = Command::new("xcrun").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
