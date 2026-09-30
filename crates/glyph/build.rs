use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=GLYPH_BUILD_RUN_NUMBER");
    println!("cargo:rerun-if-env-changed=GITHUB_RUN_NUMBER");
    println!("cargo:rerun-if-env-changed=GLYPH_BUILD_GIT_SHA");
    println!("cargo:rerun-if-env-changed=GLYPH_BUILD_TAG");
    println!("cargo:rerun-if-env-changed=GITHUB_REF_NAME");

    let run_number = std::env::var("GLYPH_BUILD_RUN_NUMBER")
        .or_else(|_| std::env::var("GITHUB_RUN_NUMBER"))
        .ok();
    if let Some(run_num) = run_number
        && !run_num.trim().is_empty()
    {
        println!("cargo:rustc-env=GLYPH_BUILD_RUN_NUMBER={run_num}");
    }

    let tag = std::env::var("GLYPH_BUILD_TAG").or_else(|_| std::env::var("GITHUB_REF_NAME")).ok();
    if let Some(t) = tag
        && !t.trim().is_empty()
    {
        let clean = t.trim().trim_start_matches(['v', 'V']);
        if clean.chars().next().map_or(false, |c| c.is_ascii_digit()) {
            println!("cargo:rustc-env=GLYPH_BUILD_TAG={t}");
        }
    }

    let git_sha = std::env::var("GLYPH_BUILD_GIT_SHA").ok().or_else(|| {
        let output = Command::new("git").args(["rev-parse", "--short", "HEAD"]).output().ok()?;
        if output.status.success() {
            String::from_utf8(output.stdout).ok().map(|s| s.trim().to_string())
        } else {
            None
        }
    });
    if let Some(sha) = git_sha
        && !sha.trim().is_empty()
    {
        println!("cargo:rustc-env=GLYPH_GIT_SHA={sha}");
    }
}
