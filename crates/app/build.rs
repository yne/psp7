//! Tells the About dialog what the program was built from.

use std::path::Path;
use std::process::Command;

fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git").args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let head = git(&["rev-parse", "--short=12", "HEAD"]);
    println!("cargo::rustc-env=GIT_HEAD={}", head.unwrap_or_default());
    // Commits and checkouts change these. Naming a file that does not exist would
    // build the program anew every time.
    for name in ["HEAD", "logs/HEAD", "refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name])
            && Path::new(&path).exists()
        {
            println!("cargo::rerun-if-changed={path}");
        }
    }

    let lock = "../../Cargo.lock";
    println!("cargo::rerun-if-changed={lock}");
    let lock = std::fs::read_to_string(lock).unwrap_or_default();
    for name in ["egui", "wgpu", "winit"] {
        let start = format!("name = \"{name}\"\nversion = \"");
        let version = lock.replace('\r', "");
        let version = version.split_once(&start).and_then(|(_, rest)| rest.split('"').next());
        let version = version.unwrap_or("(unknown version)");
        println!("cargo::rustc-env={}_VERSION={version}", name.to_uppercase());
    }
}
