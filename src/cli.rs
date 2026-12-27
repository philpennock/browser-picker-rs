//! The command line: what it can ask for, and `--help`.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::argv;
use crate::clipboard::Selection;
use crate::paths::config_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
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

pub struct Args {
    pub mode: Mode,
    pub config: PathBuf,
    pub urls: Vec<OsString>,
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
pub fn parse_args() -> Result<Args, i32> {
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
