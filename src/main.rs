//! browser-picker: send each clicked link to the right browser profile, or
//! ask.
//!
//! Register as the desktop's http/https handler with `browser-picker
//! --install`. Rules live in `~/.config/browser-picker/rules.toml`.
//!
//! ```text
//! browser-picker URL...           normal use (what the desktop runs)
//! browser-picker --ask URL...     always show the picker
//! browser-picker --explain URL    show what would happen; open nothing
//! browser-picker --list           list discovered browser/profile targets
//! browser-picker --install        register as the default web browser
//! browser-picker --schema-json    print a JSON Schema for the rules file
//! browser-picker -e | --edit      open an editor on the rules file
//! ```

// Exactly one of the two builds. Both would ask FLTK for Wayland without
// Pango, which it can't do; neither would be an X11 build with Pango/Cairo,
// slower than x11-only and with nothing to gain.
#[cfg(all(feature = "wayland", feature = "x11-only"))]
compile_error!("x11-only replaces the default Wayland build: use --no-default-features --features x11-only");
#[cfg(not(any(feature = "wayland", feature = "x11-only")))]
compile_error!(
    "no build chosen: use the default features, or --no-default-features --features x11-only for X11 alone"
);

#[cfg(feature = "wayland")]
mod activation;
mod argv;
mod browsers;
mod cleanup;
mod colour;
mod config;
mod dbus;
mod discover;
mod fnmatch;
mod launch;
mod matching;
mod order;
mod picker;
mod quote;
mod schemes;
mod trace;
mod urlpattern;
mod x11_colours;

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::config::{Config, Unwrap, load_config};
use crate::discover::{Targets, discover_targets};
use crate::launch::{Log, TokenEnv, config_path, launch};
use crate::matching::{Decision, Received, decide, normalise};
use crate::order::{picker_order, style_for};
use crate::quote::{printable, repr, repr_list, shell_join, str_value};

// ---- Command line ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Edit,
    Ask,
    Explain,
    List,
    Install,
    SchemaJson,
}

struct Args {
    mode: Mode,
    config: PathBuf,
    urls: Vec<OsString>,
}

fn usage() -> String {
    "usage: browser-picker [-h] [-V] [-e | --ask | --explain | --list | --install | --schema-json]
                      [--config CONFIG] [urls ...]"
        .into()
}

/// `browser-picker X.Y.Z`, then any build stamp: `BROWSER_PICKER_BUILD_STAMP`
/// as it was at compile time, so a stale binary can be told from a fresh one.
fn version() -> String {
    let v = format!("browser-picker {}", env!("CARGO_PKG_VERSION"));
    match option_env!("BROWSER_PICKER_BUILD_STAMP") {
        Some(stamp) if !stamp.is_empty() => format!("{v} ({stamp})"),
        _ => v,
    }
}

fn help() -> String {
    format!(
        "{}

Open links in the right browser profile, or ask.

positional arguments:
  urls             links to open

options:
  -h, --help       show this help message and exit
  -V, --version    show the version and exit
  -e, --edit       open $EDITOR on the config file (on rules)
  --ask            always show the picker
  --explain        show the decision; open nothing
  --list           list browser/profile targets
  --install        register as the default browser
  --schema-json    print a JSON Schema for the config file, for editors
  --config CONFIG  default: {}

`log = true` in the config records every link opened, with any tokens in
them: for debugging only. Set BROWSER_PICKER_TRACE=1 to print start-up
timings on stderr.",
        usage(),
        config_path().display()
    )
}

fn arg_error(msg: &str) -> i32 {
    eprintln!("{}\nbrowser-picker: error: {msg}", usage());
    2
}

/// argparse-compatible: long options may be abbreviated to any unique
/// prefix, `--config=PATH` and `--config PATH` both work, `--` ends options.
fn parse_args() -> Result<Args, i32> {
    use lexopt::prelude::*;
    const LONG: &[&str] = &[
        "help",
        "version",
        "edit",
        "ask",
        "explain",
        "list",
        "install",
        "schema-json",
        "config",
    ];
    let mut p = lexopt::Parser::from_iter(argv::args());
    let mut mode: Option<(Mode, &str)> = None;
    let mut config = None;
    let mut urls = Vec::new();
    loop {
        let arg = match p.next() {
            Ok(Some(a)) => a,
            Ok(None) => break,
            Err(e) => return Err(arg_error(&e.to_string())),
        };
        let name: &str = match arg {
            Short('h') => "help",
            Short('V') => "version",
            Short('e') => "edit",
            Long(l) => {
                let hits: Vec<&&str> = LONG.iter().filter(|o| o.starts_with(l)).collect();
                match hits.as_slice() {
                    [one] => one,
                    [] => return Err(arg_error(&format!("unrecognized arguments: --{l}"))),
                    many => {
                        let opts: Vec<String> = many.iter().map(|o| format!("--{o}")).collect();
                        return Err(arg_error(&format!(
                            "ambiguous option: --{l} could match {}",
                            opts.join(", ")
                        )));
                    }
                }
            }
            Value(v) => {
                urls.push(v);
                continue;
            }
            other => return Err(arg_error(&other.unexpected().to_string())),
        };
        let m = match name {
            "help" => {
                println!("{}", help());
                return Err(0);
            }
            "version" => {
                println!("{}", version());
                return Err(0);
            }
            "config" => {
                match p.value() {
                    Ok(v) => config = Some(PathBuf::from(v)),
                    Err(_) => return Err(arg_error("argument --config: expected one argument")),
                }
                continue;
            }
            "edit" => Mode::Edit,
            "ask" => Mode::Ask,
            "explain" => Mode::Explain,
            "list" => Mode::List,
            "schema-json" => Mode::SchemaJson,
            _ => Mode::Install,
        };
        let shown = if name == "edit" { "-e/--edit" } else { name };
        match mode {
            Some((prev, prev_name)) if prev != m => {
                let prev_shown = if prev_name == "edit" {
                    "-e/--edit".into()
                } else {
                    format!("--{prev_name}")
                };
                let this = if name == "edit" {
                    shown.to_string()
                } else {
                    format!("--{name}")
                };
                return Err(arg_error(&format!(
                    "argument {this}: not allowed with argument {prev_shown}"
                )));
            }
            _ => mode = Some((m, name)),
        }
    }
    Ok(Args {
        mode: mode.map_or(Mode::Normal, |(m, _)| m),
        config: config.unwrap_or_else(config_path),
        urls,
    })
}

// ---- Links ------------------------------------------------------------------------

/// The scheme as written (before parsing), lowercased; empty if none.
fn raw_scheme(s: &str) -> String {
    let s = s.trim_start_matches(|c: char| c <= ' ');
    let Some(i) = s.find(':') else {
        return String::new();
    };
    let head = &s[..i];
    let ok = head.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && head
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    if ok {
        head.to_ascii_lowercase()
    } else {
        String::new()
    }
}

/// `Path.as_uri()` for an absolute path.
fn file_uri(p: &Path) -> String {
    let mut out = String::from("file://");
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/_.-~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Links to open, and rejected arguments with the reason.
fn split_urls(args: &[OsString]) -> (Vec<Received>, Vec<(String, String)>) {
    let mut good = Vec::new();
    let mut bad = Vec::new();
    for a in args {
        let mut link = Received::new(a.clone());
        if raw_scheme(&link.text).is_empty()
            && !a.is_empty()
            && let Ok(p) = Path::new(a).canonicalize()
        {
            link = Received::new(file_uri(&p).into());
        }
        if !schemes::accepted(&raw_scheme(&link.text)) {
            bad.push((link.text, format!("not one of {}", schemes::accepted_list())));
        } else if url::Url::parse(&link.text).is_err() {
            bad.push((link.text, "not a valid link".into()));
        } else {
            good.push(link);
        }
    }
    (good, bad)
}

// ---- --list and --explain -------------------------------------------------------

fn cmd_list(targets: &Targets, skipped: &[String], cfg: &Config) -> i32 {
    let found = if cfg.path.exists() { "" } else { " (not found)" };
    println!("config: {}{found}", cfg.path.display());
    for e in &cfg.errors {
        println!("  config error: {e}");
    }
    println!("targets:");
    let mut hidden = cfg.hidden.clone();
    hidden.sort();
    for tid in picker_order(cfg, targets, None).iter().chain(hidden.iter()) {
        let Some(t) = targets.get(tid) else { continue };
        let st = style_for(cfg, t);
        let extra: Vec<String> = st.iter().map(|(k, v)| format!("{k}={}", str_value(v))).collect();
        let mark = if cfg.hidden.contains(tid) {
            "  [hidden]"
        } else {
            ""
        };
        print!("  {:<32} {}{mark}", repr(tid), shell_join(&t.argv));
        if !extra.is_empty() {
            print!("\n  {:32} {}", "", extra.join(" "));
        }
        println!();
    }
    for s in skipped {
        println!("  skipped {s}");
    }
    0
}

/// What the browser is given: the link exactly as received, byte for byte.
/// Only `unwrap = "open"` in the config changes that, and only for a link
/// that is a known wrapper.
fn open_url(cfg: &Config, d: &Decision, link: &Received) -> OsString {
    if cfg.unwrap == Unwrap::Open && d.match_url != link.text {
        d.match_url.clone().into()
    } else {
        link.given.clone()
    }
}

/// Arguments as text, for messages and the log.
fn lossy(args: &[OsString]) -> Vec<String> {
    args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
}

fn cmd_explain(urls: &[Received], bad: &[(String, String)], targets: &Targets, cfg: &Config) -> i32 {
    for e in &cfg.errors {
        println!("config error: {e}");
    }
    for (b, why) in bad {
        println!("rejected:   {} ({why})", printable(b));
    }
    let none = [Received::new(OsString::new())];
    let urls = if urls.is_empty() { &none[..] } else { urls };
    for link in urls {
        let u = &link.text;
        let d = decide(u, cfg);
        println!(
            "\nurl:        {}",
            if u.is_empty() {
                "(none)".into()
            } else {
                printable(u)
            }
        );
        if !u.is_empty() && d.match_url != *u {
            println!("unwrapped:  {}", printable(&d.match_url));
        }
        if !u.is_empty() {
            println!("normalised: {}", printable(&normalise(&d.match_url).text));
        }
        println!("decision:   {}", printable(&d.reason));
        if let Some(target) = &d.target {
            let open = if u.is_empty() {
                vec![]
            } else {
                vec![open_url(cfg, &d, link)]
            };
            println!("action:     open in {}", repr(target));
            if let Some(t) = targets.get(target) {
                println!("command:    {}", shell_join(&lossy(&t.command(&open))));
            }
            if !cfg.errors.is_empty() {
                println!("note:       config has errors, so the picker would be shown instead");
            } else if cleanup::malformed(&open) {
                println!("note:       the link is malformed, so the picker would be shown instead");
            }
        } else {
            let limit = d
                .choices
                .as_ref()
                .map(|c| format!(" limited to {}", repr_list(c)))
                .unwrap_or_default();
            let sugg = d
                .suggest
                .as_ref()
                .map(|s| format!(", {} preselected", repr(s)))
                .unwrap_or_default();
            println!("action:     ask{limit}{sugg}");
        }
    }
    0
}

// ---- Main ---------------------------------------------------------------------------

fn run() -> i32 {
    trace::start();
    let a = match parse_args() {
        Ok(a) => a,
        Err(code) => return code,
    };
    if matches!(
        a.mode,
        Mode::List | Mode::Explain | Mode::Install | Mode::SchemaJson
    ) {
        // Text output only: die quietly on a closed pipe (`| head`), as
        // command-line tools do, instead of panicking.
        // SAFETY: setting a signal disposition before any threads exist.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    }
    match a.mode {
        Mode::Install => return launch::cmd_install(),
        Mode::Edit => return launch::cmd_edit(&a.config),
        Mode::SchemaJson => {
            print!("{}", config::SCHEMA_JSON);
            return 0;
        }
        _ => {}
    }
    let (targets, skipped) = discover_targets();
    trace::mark("targets found");
    let cfg = load_config(&a.config, &targets);
    trace::mark("config loaded");
    if a.mode == Mode::List {
        return cmd_list(&targets, &skipped, &cfg);
    }
    let (urls, bad) = split_urls(&a.urls);
    if a.mode == Mode::Explain {
        return cmd_explain(&urls, &bad, &targets, &cfg);
    }

    let log = Log::open(&cfg);
    if cfg.log {
        eprintln!("{}", launch::LOG_WARNING);
    }
    launch::prepare();
    for (b, _) in &bad {
        log.write(&format!("rejected {}", repr(b)));
    }
    if !bad.is_empty() && urls.is_empty() {
        let list: Vec<&str> = bad.iter().map(|(b, _)| b.as_str()).collect();
        picker::gui_error("Not a web link, so not opening it.", &list.join("\n"));
        return 2;
    }

    let decisions: Vec<Decision> = if urls.is_empty() {
        vec![decide("", &cfg)]
    } else {
        urls.iter().map(|u| decide(&u.text, &cfg)).collect()
    };
    let mut open_urls: Vec<OsString> = decisions
        .iter()
        .zip(&urls)
        .map(|(d, u)| open_url(&cfg, d, u))
        .collect();
    let mut first = decisions[0].clone();
    let same =
        |d: &Decision| d.target == first.target && d.choices == first.choices && d.suggest == first.suggest;
    if !decisions.iter().all(same) {
        first = Decision {
            target: None,
            choices: None,
            suggest: first.suggest.clone(),
            reason: "these links match different rules".into(),
            match_url: first.match_url.clone(),
        };
    }
    let mut errors = cfg.errors.clone();
    errors.extend(bad.iter().map(|(b, _)| format!("ignored (not a web link): {b}")));
    if first.target.is_some() && cleanup::malformed(&open_urls) {
        // Ask, with the browser it would have opened in selected.
        first.suggest = first.target.take();
    }
    trace::mark("decided");

    let mut token = TokenEnv::Inherit;
    let mut handover = None;
    let (chosen, how) = match &first.target {
        Some(t) if a.mode != Mode::Ask && errors.is_empty() => {
            // Everything is open or found by now: from here, only the log
            // descriptor and exec of the browser (see picker.rs, "ready").
            trace::mark("ready");
            (Some(t.clone()), first.reason.clone())
        }
        _ => {
            if a.mode == Mode::Normal && has_display() && !env_set("BROWSER_PICKER_FOREGROUND") {
                launch::detach();
            }
            let args = picker::PickerArgs {
                urls: &urls,
                open: &open_urls,
                targets: &targets,
                cfg: &cfg,
                dec: &first,
                errors: &errors,
            };
            match picker::run_picker(&args) {
                Ok(c) => {
                    let mut how = "picked";
                    let chosen = c.map(|p| {
                        token = p.token;
                        handover = p.handover;
                        if let Some(links) = p.cleaned {
                            open_urls = links;
                            how = "picked, link cleaned up";
                        }
                        p.id
                    });
                    (chosen, how.to_string())
                }
                Err(e) => {
                    // No display, or the toolkit failed: don't lose the click.
                    let order = picker_order(&cfg, &targets, first.choices.as_deref());
                    let chosen = first.suggest.clone().or_else(|| order.first().cloned());
                    let shown = chosen.as_deref().map_or("None".to_string(), repr);
                    let how = format!("picker failed ({e}); used {shown}");
                    eprintln!("browser-picker: {how}");
                    (chosen, how)
                }
            }
        }
    };

    let Some(chosen) = chosen else {
        log.write(&format!("cancelled {}", repr_list(&lossy(&open_urls))));
        return 1;
    };
    let Some(t) = targets.get(&chosen) else {
        return 1;
    };
    let browser = match launch(t, &open_urls, &token) {
        Ok(b) => b,
        Err(e) => {
            drop(handover);
            picker::gui_error(&format!("Could not start {}: {e}", shell_join(&t.argv)), "");
            return 1;
        }
    };
    trace::mark("browser started");
    log.write(&format!(
        "{} ({how}) {}",
        repr(&chosen),
        repr_list(&lossy(&open_urls))
    ));
    if let Some(h) = handover {
        h.wait(browser);
        trace::mark("handed over");
    }
    0
}

fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// Whether a picker could open: without a display, nobody waits on one.
fn has_display() -> bool {
    env_set("DISPLAY") || env_set("WAYLAND_DISPLAY")
}

fn main() {
    std::process::exit(run());
}
