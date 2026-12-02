//! Embeds the git commit the binary was built from (`DJ_BUILD_COMMIT`), so feedback records
//! say which build made each transition. Outside a git checkout it is `unknown`.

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
}

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
