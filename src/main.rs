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
mod cli;
mod clipboard;
mod colour;
mod config;
mod dbus;
mod deception;
mod discover;
mod edit;
mod explain;
mod files;
mod fnmatch;
mod groups;
mod holder;
mod install;
mod keys;
mod lang;
mod launch;
mod log;
mod matching;
mod order;
mod paths;
mod picker;
mod quote;
mod schemes;
mod tools;
mod trace;
mod urlpattern;
#[cfg(feature = "wayland")]
mod wayland;
mod x11;
mod x11_colours;

use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitStatus;

use crate::asked::Asked;
use crate::cli::Mode;
use crate::config::load_config;
use crate::discover::{Target, Unfit, discover_targets};
use crate::lang::{EN, Text};
use crate::launch::{TokenEnv, launch};
use crate::log::Log;
use crate::matching::Received;
use crate::paths::env_set;
use crate::picker::{End, Handover, has_display};
use crate::quote::{lossy, printable, repr, repr_list, shell_join};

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

// ---- Main ---------------------------------------------------------------------------

fn run() -> i32 {
    trace::start();
    let a = match cli::parse_args() {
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
        Mode::Install => return install::cmd_install(),
        Mode::Edit => return edit::cmd_edit(&a.config),
        Mode::SchemaJson => {
            print!("{}", config::SCHEMA_JSON);
            return 0;
        }
        _ => {}
    }
    let (mut targets, mut skipped) = discover_targets();
    trace::mark("targets found");
    let cfg = load_config(&a.config, &mut targets, &mut skipped);
    trace::mark("config loaded");
    if a.mode == Mode::List {
        return explain::cmd_list(&targets, &skipped, &cfg);
    }
    let (urls, bad) = split_urls(&a.urls);
    let text = lang::choose(cfg.language);
    lang::tell_pango(text);
    if let Mode::Explain(clipboard) = a.mode {
        let urls = match clipboard {
            Some(s) if a.urls.is_empty() => match explain::copied_links(s, &cfg, text) {
                Ok(l) => l,
                Err(code) => return code,
            },
            _ => urls,
        };
        return explain::cmd_explain(&urls, &bad, clipboard.is_some(), &targets, &cfg);
    }

    let log = Log::open(&cfg);
    if cfg.log {
        eprintln!("{}", log::LOG_WARNING);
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
                        eprintln!("browser-picker: picker failed ({e}), so the clipboard can't be read");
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
                        let order = asked.offered(&cfg, &targets);
                        let chosen = asked.selected().or(order.first()).cloned();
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
        asked.failed_in = Some(chosen);
    }
}

/// Why a browser may not have opened the links.
enum Failure<'a> {
    Unfit(&'a Target, Unfit),
    NotStarted(&'a Target, std::io::Error),
    Stopped(&'a Target, ExitStatus),
}

impl Failure<'_> {
    fn say(&self, text: &Text) -> String {
        match self {
            Failure::Unfit(t, Unfit::Several) => (text.one_at_a_time)(&t.label),
            Failure::Unfit(t, Unfit::NotOneLine) => (text.one_line_only)(&t.label),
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
    if let Some(unfit) = t.unfit(links) {
        return Err(Failure::Unfit(t, unfit));
    }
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

fn main() {
    std::process::exit(run());
}
