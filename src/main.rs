//! browser-picker: send each clicked link to the right browser profile, or
//! ask.
//!
//! Register as the desktop's http/https handler with `browser-picker
//! --install`. Rules live in `~/.config/browser-picker/rules.toml`.
//!
//! ```text
//! browser-picker URL...           normal use (what the desktop runs)
//! browser-picker --ask URL...     always show the picker
//! browser-picker --from-clipboard ask about the link that was copied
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
mod asked;
mod browsers;
mod cleanup;
mod clipboard;
mod colour;
mod config;
mod dbus;
mod discover;
mod files;
mod fnmatch;
mod holder;
mod keys;
mod lang;
mod launch;
mod matching;
mod order;
mod picker;
mod quote;
mod schemes;
mod trace;
mod urlpattern;
#[cfg(feature = "wayland")]
mod wayland;
mod x11_colours;

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use crate::asked::{Asked, open_url};
use crate::clipboard::Selection;
use crate::config::{Config, load_config};
use crate::discover::{Target, Targets, discover_targets};
use crate::lang::{EN, Text};
use crate::launch::{Log, TokenEnv, config_path, launch};
use crate::matching::{Received, decide, normalise};
use crate::order::{picker_order, style_for};
use crate::picker::{End, Handover};
use crate::quote::{printable, repr, repr_list, shell_join, str_value};

// ---- Command line ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Edit,
    Ask,
    /// As `Ask`, with the link from here if there are none as arguments.
    FromClipboard(Selection),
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
    "usage: browser-picker [-h] [-V] [-e | --ask | --from-clipboard[=primary] | --explain | --list | --install | --schema-json]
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
  --from-clipboard[=primary]
                   always show the picker, with the link that was copied
                   (or, with =primary, the one that's highlighted)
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
        "from-clipboard",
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
            "from-clipboard" => {
                let which = p.optional_value().unwrap_or_else(|| "clipboard".into());
                match which.to_str().and_then(Selection::from_arg) {
                    Some(s) => Mode::FromClipboard(s),
                    None => {
                        return Err(arg_error(
                            "argument --from-clipboard: expected clipboard or primary, after a =",
                        ));
                    }
                }
            }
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

/// An argument we won't open.
struct Rejected {
    text: String,
    why: String,
    /// It's a link, but over `launch::LONGEST` with those before it.
    too_long: bool,
}

/// Links to open, and rejected arguments.
fn split_urls(args: &[OsString]) -> (Vec<Received>, Vec<Rejected>) {
    let mut good: Vec<Received> = Vec::new();
    let mut bad = Vec::new();
    let mut size = 0;
    for a in args {
        let mut link = Received::new(a.clone());
        if schemes::raw(&link.text).is_empty()
            && !a.is_empty()
            && let Ok(p) = Path::new(a).canonicalize()
        {
            link = Received::new(file_uri(&p).into());
        }
        let too_long = size + link.given.len() > launch::LONGEST;
        let (why, too_long) = if !schemes::accepted(&schemes::raw(&link.text)) {
            (format!("not one of {}", schemes::accepted_list()), false)
        } else if url::Url::parse(&link.text).is_err() {
            ("not a valid link".into(), false)
        } else if too_long {
            let why = format!("too long: the most is {} bytes in all", launch::LONGEST);
            (why, true)
        } else {
            size += link.given.len();
            good.push(link);
            continue;
        };
        bad.push(Rejected {
            text: link.text,
            why,
            too_long,
        });
    }
    (good, bad)
}

/// A rejected argument as a window shows it: anything can be in one, so on
/// one line, and cut short lest the window outgrow the screen.
fn excerpt(rejected: &str, most: usize) -> String {
    picker::short(&printable(rejected), most)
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

/// Arguments as text, for messages and the log.
fn lossy(args: &[OsString]) -> Vec<String> {
    args.iter().map(|a| a.to_string_lossy().into_owned()).collect()
}

fn cmd_explain(urls: &[Received], bad: &[Rejected], targets: &Targets, cfg: &Config) -> i32 {
    for e in &cfg.errors {
        println!("config error: {e}");
    }
    for b in bad {
        println!("rejected:   {} ({})", printable(&b.text), b.why);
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
        println!("decision:   {}", printable(&d.reason.to_string()));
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

    let text = lang::choose(cfg.language);
    let log = Log::open(&cfg);
    if cfg.log {
        eprintln!("{}", launch::LOG_WARNING);
    }
    launch::prepare();
    for b in &bad {
        log.write(&format!("rejected {}", repr(&b.text)));
    }
    if !bad.is_empty() && urls.is_empty() {
        // An alert doesn't wrap its text.
        let list: Vec<String> = bad.iter().map(|b| excerpt(&b.text, 80)).collect();
        let too_long = bad.iter().all(|b| b.too_long);
        let why = |t: &lang::Text| if too_long { t.link_too_long } else { t.not_web_link }.into();
        picker::gui_error(text, why, &list.join("\n"));
        return 2;
    }

    let mut asked = Asked::new(urls, &cfg);
    asked.errors.extend(bad.iter().map(|b| {
        let why = if b.too_long {
            text.ignored_too_long
        } else {
            text.ignored
        };
        format!("{why}{}", excerpt(&b.text, 300))
    }));
    let mut clipboard = match a.mode {
        Mode::FromClipboard(s) if asked.urls.is_empty() => Some(s),
        _ => None,
    };
    let app_id = match a.mode {
        Mode::FromClipboard(_) => launch::CLIPBOARD_APP_ID,
        _ => launch::APP_ID,
    };
    trace::mark("decided");

    let foreground = env_set("BROWSER_PICKER_FOREGROUND");
    if a.mode == Mode::Normal && has_display() && !foreground {
        launch::detach();
    }
    let mut kept = picker::Kept::default();
    // A second time round only if the browser didn't start.
    let mut failed = false;
    loop {
        let mut token = TokenEnv::Inherit;
        let mut handover = None;
        let mut links = asked.open.clone();
        let (chosen, how) = match &asked.dec.target {
            Some(t) if a.mode == Mode::Normal && asked.errors.is_empty() => {
                // Everything is open or found by now: from here, only the log
                // descriptor and exec of the browser (see picker.rs, "ready").
                trace::mark("ready");
                (Some(t.clone()), asked.dec.reason.to_string())
            }
            _ => {
                let args = picker::PickerArgs {
                    asked: &asked,
                    clipboard,
                    app_id,
                    targets: &targets,
                    cfg: &cfg,
                    text,
                };
                match picker::run_picker(&args, &mut kept) {
                    Ok(End::Picked(p)) => {
                        token = p.token;
                        handover = p.handover;
                        links = p.links;
                        let how = if p.cleaned {
                            "picked, link cleaned up"
                        } else {
                            "picked"
                        };
                        (Some(p.id), how.to_string())
                    }
                    Ok(End::Cancelled) => (None, String::new()),
                    Ok(End::Copied(owner)) => {
                        log.write(&format!("copied {}", repr_list(&lossy(&links))));
                        holder::hold(owner, 1, foreground);
                    }
                    Err(e) if clipboard.is_some() => {
                        eprintln!("browser-picker: picker failed ({e}), so there's no reading the clipboard");
                        return 1;
                    }
                    Err(e) if failed => {
                        eprintln!("browser-picker: picker failed ({e})");
                        return 1;
                    }
                    Err(e) => {
                        // No display, or the toolkit failed: don't lose the click.
                        let order = picker_order(&cfg, &targets, asked.dec.choices.as_deref());
                        let chosen = asked.dec.suggest.clone().or_else(|| order.first().cloned());
                        let shown = chosen.as_deref().map_or("None".to_string(), repr);
                        let how = format!("picker failed ({e}); used {shown}");
                        eprintln!("browser-picker: {how}");
                        (chosen, how)
                    }
                }
            }
        };

        let Some(chosen) = chosen else {
            log.write(&format!("cancelled {}", repr_list(&lossy(&links))));
            return 1;
        };
        let Some(t) = targets.get(&chosen) else {
            return 1;
        };
        let Err(failure) = open(t, &links, &token, handover, &log, &how) else {
            return 0;
        };
        let what = failure.say(&EN);
        let what = printable(&what);
        eprintln!("browser-picker: {what}");
        log.write(&format!("failed {}: {what}", repr(&chosen)));
        if !has_display() {
            return 1;
        }

        // Never lose a link: ask what to do with it now.
        if clipboard.take().is_some() {
            asked = Asked::new(links.into_iter().map(Received::new).collect(), &cfg);
        } else if failed {
            asked.errors.remove(0);
        }
        failed = true;
        asked.errors.insert(0, failure.say(text));
        asked.dec.target = None;
        asked.dec.suggest = Some(chosen);
    }
}

/// Why a browser may not have opened the links.
enum Failure<'a> {
    NotStarted(&'a Target, std::io::Error),
    Stopped(&'a Target, ExitStatus),
}

impl Failure<'_> {
    fn say(&self, text: &Text) -> String {
        match self {
            Failure::NotStarted(t, e) => (text.could_not_start)(&shell_join(&t.argv), &e.to_string()),
            Failure::Stopped(t, status) => (text.stopped)(&t.label, &status.to_string()),
        }
    }
}

/// Opens `links` in `t`, and says what went wrong if the browser didn't
/// start, or failed soon after.
fn open<'a>(
    t: &'a Target,
    links: &[OsString],
    token: &TokenEnv,
    handover: Option<Handover>,
    log: &Log,
    how: &str,
) -> Result<(), Failure<'a>> {
    let mut browser = launch(t, links, token).map_err(|e| Failure::NotStarted(t, e))?;
    trace::mark("browser started");
    log.write(&format!("{} ({how}) {}", repr(&t.id), repr_list(&lossy(links))));
    if let Some(h) = handover {
        h.wait(&mut browser);
        trace::mark("handed over");
    }
    // Without a display there'd be no window to say it in.
    if has_display()
        && let Some(status) = launch::failed_start(&mut browser)
    {
        return Err(Failure::Stopped(t, status));
    }
    Ok(())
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
