//! `--edit`: an editor on the rules file.

use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::paths::{expand_user, which};
use crate::quote::repr;

/// `Path.resolve()` (non-strict): absolute, with symlinks resolved as far
/// as the path exists.
fn resolve(p: &Path) -> PathBuf {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    if let Ok(c) = abs.canonicalize() {
        return c;
    }
    match (abs.parent(), abs.file_name()) {
        (Some(parent), Some(name)) => resolve(parent).join(name),
        _ => abs,
    }
}

pub fn cmd_edit(config_file: &Path) -> i32 {
    const ENV_NAMES: &[&str] = &["BROWSER_PICKER_EDITOR", "VISUAL", "EDITOR"];
    const FALLBACKS: &[&str] = &[
        "sensible-editor",
        "editor",
        "hx",
        "helix",
        "nvim",
        "vim",
        "vi",
        "emacs",
        "mg",
        "jove",
        "joe",
        "nano",
    ];
    let mut argv: Vec<String> = if let Some((var, val)) = ENV_NAMES
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()).map(|s| (v, s)))
    {
        match shell_words::split(&val) {
            Ok(a) if !a.is_empty() => a,
            _ => {
                eprintln!("browser-picker: cannot read ${var} as a command: {}", repr(&val));
                return 69; // EX_UNAVAILABLE
            }
        }
    } else if let Some(found) = FALLBACKS.iter().find_map(|f| which(f)) {
        vec![found.to_string_lossy().into_owned()]
    } else {
        eprintln!("browser-picker: no text editor found; set $EDITOR to the one to use");
        return 69; // EX_UNAVAILABLE
    };

    let base = Path::new(&argv[0])
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if ["vi", "vim", "nvim"].contains(&base) {
        argv.push(r"+/\[\[rules\]\]".into());
    }

    // Absolute, so it can't look like an option to editors that don't take
    // `--`.
    let config_file = resolve(&expand_user(&config_file.to_string_lossy()));
    if let Some(parent) = config_file.parent() {
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent);
    }
    argv.push(config_file.to_string_lossy().into_owned());

    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    let e = Command::new(&argv[0]).args(&argv[1..]).exec();
    eprintln!("browser-picker: cannot run {}: {e}", repr(&argv[0]));
    71 // EX_OSERR
}
