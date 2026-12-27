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
//!                                (add --from-clipboard to explain a copied link)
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
mod deception;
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

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;

use crate::asked::{Asked, open_url};
use crate::clipboard::{Held, Selection};
use crate::config::{Config, load_config};
use crate::deception::{Check, Trick};
use crate::discover::{Target, Targets, discover_targets};
use crate::lang::{EN, Text};
use crate::launch::{Log, TokenEnv, config_path, launch};
use crate::matching::{Decision, Received, decide, normalise};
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
    /// If `--from-clipboard` was given too, which clipboard to take the link
    /// from when there are none as arguments.
    Explain(Option<Selection>),
    List,
    Install,
    SchemaJson,
}

impl Mode {
    /// The mode for a command line that asks for both `self` and `other`, or
    /// `None` if they can't be used together.
    fn with(self, other: Mode) -> Option<Mode> {
        use Mode::{Explain, FromClipboard};
        match (self, other) {
            (Explain(None), FromClipboard(s)) | (FromClipboard(s), Explain(None)) => Some(Explain(Some(s))),
            // Already combined, and one of the two options is repeated.
            (Explain(Some(_)), Explain(None)) => Some(self),
            (Explain(Some(s)), FromClipboard(t)) if s == t => Some(self),
            _ => (self == other).then_some(self),
        }
    }
}

struct Args {
    mode: Mode,
    config: PathBuf,
    urls: Vec<OsString>,
}

fn usage() -> String {
    "usage: browser-picker [-h] [-V] [-e | --ask | [--from-clipboard[=primary]] [--explain] | --list | --install |
                      --schema-json] [--config CONFIG] [urls ...]"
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
  --explain        show the decision; open nothing (also with
                   --from-clipboard, for the link that was copied)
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
            "explain" => Mode::Explain(None),
            "list" => Mode::List,
            "schema-json" => Mode::SchemaJson,
            _ => Mode::Install,
        };
        mode = Some(match mode {
            None => (m, name),
            Some((prev, prev_name)) => match prev.with(m) {
                Some(both) => (both, name),
                None => {
                    let option = |name| match name {
                        "edit" => "-e/--edit".to_string(),
                        _ => format!("--{name}"),
                    };
                    return Err(arg_error(&format!(
                        "argument {}: not allowed with argument {}",
                        option(name),
                        option(prev_name)
                    )));
                }
            },
        });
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

/// Links to open, and rejected arguments with the reason.
fn split_urls(args: &[OsString]) -> (Vec<Received>, Vec<(String, String)>) {
    let mut good = Vec::new();
    let mut bad = Vec::new();
    for a in args {
        let mut link = Received::new(a.clone());
        if schemes::raw(&link.text).is_empty()
            && !a.is_empty()
            && let Ok(p) = Path::new(a).canonicalize()
        {
            link = Received::new(file_uri(&p).into());
        }
        if !schemes::accepted(&schemes::raw(&link.text)) {
            bad.push((link.text, format!("not one of {}", schemes::accepted_list())));
        } else if url::Url::parse(&link.text).is_err() {
            bad.push((link.text, "not a valid link".into()));
        } else {
            good.push(link);
        }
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

/// The safety checks that `link` fails, in the note about it: what happens
/// then (`so`), and what would allow it.
fn explain_unsafe(d: &Decision, link: &Received, open: &OsStr, so: &str) {
    let mut failed: Vec<Check> = d.warnings().map(Trick::check).collect();
    let deceptive = !failed.is_empty();
    if asked::malformed(d, link, open) {
        failed.push(Check::Malformed);
    }
    if failed.is_empty() {
        return;
    }
    let why = if deceptive {
        "may be deceptive"
    } else {
        "is malformed"
    };
    println!("note:       the link {why}, so {so}");
    let mut all = d.bypass.clone();
    for c in &failed {
        if !all.contains(c) {
            all.push(*c);
        }
    }
    let bypass: Vec<String> = all.iter().map(|c| format!("\"{}\"", c.name())).collect();
    // A bypass is for what the rule matched.
    if d.on_wrapper.is_empty() && (d.match_url == link.text || !failed.contains(&Check::Malformed)) {
        println!(
            "            safety_bypass = [{}] on a rule for it would allow it",
            bypass.join(", ")
        );
    }
}

/// Prints what kind of thing is in each clipboard, then returns the links in
/// clipboard `s` as the picker would open them. If there are none, returns the
/// exit status as the error.
fn copied_links(s: Selection, cfg: &Config, text: &'static Text) -> Result<Vec<Received>, i32> {
    let held = picker::read_clipboards(cfg, text).map_err(|e| {
        eprintln!("browser-picker: can't read the clipboard: {e}");
        1
    })?;
    for (which, held) in Selection::BOTH.into_iter().zip(&held) {
        let name = match which {
            Selection::Clipboard => "clipboard:",
            Selection::Primary => "primary:",
        };
        let other = if which != s && matches!(held, Held::Links(_)) {
            ", not explained here"
        } else {
            ""
        };
        println!("{name:<11} {}{other}", held.kind());
    }
    let [clipboard, primary] = held;
    let used = match s {
        Selection::Clipboard => clipboard,
        Selection::Primary => primary,
    };
    let Held::Links(mut links) = used else {
        return Err(1);
    };
    for l in &mut links {
        if cleanup::add_scheme(l) {
            println!(
                "note:       {} put in front, as it was missing",
                cleanup::DEFAULT_SCHEME
            );
        }
    }
    Ok(links)
}

/// Prints what would happen to each link. `asks` is true if the picker would
/// always be shown, even for a link that a rule matches.
fn cmd_explain(
    urls: &[Received],
    bad: &[(String, String)],
    asks: bool,
    targets: &Targets,
    cfg: &Config,
) -> i32 {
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
        println!("decision:   {}", printable(&d.reason.to_string()));
        for t in d.on_wrapper.iter().chain(&d.tricks) {
            println!("deceptive:  {}", printable(&(EN.sign)(&t.sign)));
        }
        if !d.bypass.is_empty() {
            let all: Vec<&str> = d.bypass.iter().map(|c| c.name()).collect();
            println!("bypassed:   {} (safety_bypass, on that rule)", all.join(", "));
        }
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
            if asks {
                println!("note:       --from-clipboard always asks first, with that browser selected");
            }
            if !cfg.errors.is_empty() {
                println!("note:       config has errors, so the picker would be shown instead");
            } else if launch::size(&open) > launch::LONGEST {
                println!(
                    "note:       the link is too long to open (over {} bytes), so the picker would be shown instead",
                    launch::LONGEST
                );
            } else {
                explain_unsafe(
                    &d,
                    link,
                    &open_url(cfg, &d, link),
                    "the picker would be shown instead",
                );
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
            explain_unsafe(
                &d,
                link,
                &open_url(cfg, &d, link),
                "the picker would warn about it",
            );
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
        Mode::List | Mode::Explain(_) | Mode::Install | Mode::SchemaJson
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
    let text = lang::choose(cfg.language);
    lang::tell_pango(text);
    if let Mode::Explain(clipboard) = a.mode {
        let urls = match clipboard {
            Some(s) if a.urls.is_empty() => match copied_links(s, &cfg, text) {
                Ok(l) => l,
                Err(code) => return code,
            },
            _ => urls,
        };
        return cmd_explain(&urls, &bad, clipboard.is_some(), &targets, &cfg);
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
        // An alert doesn't wrap its text.
        let list: Vec<String> = bad.iter().map(|(b, _)| excerpt(b, 80)).collect();
        picker::gui_error(text, |t| t.not_web_link.into(), &list.join("\n"));
        return 2;
    }

    let mut asked = Asked::new(urls, &cfg);
    asked.errors.extend(
        bad.iter()
            .map(|(b, _)| format!("{}{}", text.ignored, excerpt(b, 300))),
    );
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
                    Err(e) if asked.unsafe_unasked().is_some() => {
                        // Nobody to ask, and stderr is all we have to say so.
                        let why = asked.unsafe_unasked().unwrap_or_default();
                        let how = format!("not opened: the link {why}, and the picker failed ({e})");
                        eprintln!("browser-picker: {how}");
                        log.write(&format!("{how} {}", repr_list(&lossy(&links))));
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
