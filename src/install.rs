//! `--install`: our desktop entries and icon, and registering as the default
//! browser.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::config::SCHEMA_JSON;
use crate::files::{OTHERS_MAX, read_regular, text};
use crate::lang::{self, Entry, Text};
use crate::launch::{APP_ID, CLIPBOARD_APP_ID};
use crate::paths::{config_path, is_executable, self_exe, which, xdg};
use crate::quote::{repr, shell_join, shell_quote};
use crate::schemes;

const ICON: &[u8] = include_bytes!("../assets/browser-picker.svg");

/// The link handler. Hidden, as opening it without a link does nothing.
///
/// `StartupNotify`: GLib-based launchers pass an activation token only to
/// entries that have it. Without one, a browser that a rule picks may not
/// come forward from another workspace.
const DESKTOP_ENTRY: &str = "\
[Desktop Entry]
Type=Application
Name=Browser Picker
{comment}Exec={exec} -- %U
Icon={icon}
Terminal=false
StartupNotify=true
NoDisplay=true
Categories=Network;WebBrowser;
MimeType={types};
";

/// The launcher people see. `%U` is for docks that take a dropped link.
/// "Edit Rules" doesn't run `--edit`: that may be a terminal editor, and an
/// entry's actions can't ask for a terminal of their own.
const CLIPBOARD_ENTRY: &str = "\
[Desktop Entry]
Type=Application
{launcher}{launcher_comment}Exec={exec} --from-clipboard -- %U
Icon={icon}
Terminal=false
StartupNotify=true
StartupWMClass=browser-picker-clipboard
Categories=Network;
{keywords}Actions=primary;edit;

[Desktop Action primary]
{selected}Exec={exec} --from-clipboard=primary

[Desktop Action edit]
{edit_rules}Exec=xdg-open {rules}
";

/// One argument of a desktop entry's `Exec` key, quoted as the Desktop
/// Entry spec says: `%` doubled; quoted if it holds a reserved character,
/// with `"`, `` ` ``, `$` and `\` backslash-escaped inside the quotes; then
/// every backslash doubled again, as the key is itself an escaped string.
/// `None` for control characters, which can't be written.
fn desktop_exec_arg(s: &str) -> Option<String> {
    if s.chars().any(char::is_control) {
        return None;
    }
    let s = s.replace('%', "%%");
    let reserved = |c: char| " \t\n\"'\\><~|&;$*?#()`".contains(c);
    if !s.chars().any(reserved) {
        return Some(s);
    }
    let mut q = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            q.push('\\');
        }
        q.push(c);
    }
    q.push('"');
    Some(q.replace('\\', "\\\\"))
}

/// The lines for `key` in every language, the plain one in English: the
/// desktop picks. It would give Singapore and Hong Kong plain `zh`, which
/// doesn't say in which characters.
fn localised(key: &str, text: fn(&Entry) -> &'static str) -> String {
    let line = |t: &Text| match t.code {
        "en" => format!("{key}={}\n", text(&t.entry)),
        code => {
            let also = match code {
                "zh_CN" => Some("zh_SG"),
                "zh_TW" => Some("zh_HK"),
                _ => None,
            };
            let line = |c| format!("{key}[{c}]={}\n", text(&t.entry));
            [Some(code), also].into_iter().flatten().map(line).collect()
        }
    };
    lang::ALL.into_iter().map(line).collect()
}

/// Fills in an entry's `{name}`s in one pass, as a value could itself hold one.
fn fill(entry: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = entry;
    while let Some((before, (name, after))) = rest
        .split_once('{')
        .and_then(|(b, a)| Some((b, a.split_once('}')?)))
    {
        out.push_str(before);
        out.push_str(values.iter().find(|(n, _)| *n == name).map_or("", |(_, v)| v));
        rest = after;
    }
    out + rest
}

/// Writes `data` to `file`, making its directory. Says so if it can't.
fn write_file(file: &Path, data: &[u8]) -> bool {
    let r = file
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(file, data));
    if let Err(e) = &r {
        eprintln!("browser-picker: cannot write {}: {e}", file.display());
    }
    r.is_ok()
}

/// Takes us out of `file` (a mimeapps.list) as the handler for schemes we
/// refuse. Returns the MIME types removed; no such file is nothing to do.
fn unregister_refused(file: &Path, app: &str) -> std::io::Result<Vec<String>> {
    // Followed to the real file, so a symlinked one stays a symlink.
    let file = match file.canonicalize() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        r => r?,
    };
    let old = read_regular(&file, OTHERS_MAX).and_then(text)?;
    let (text, removed) = schemes::without_refused(&old, app);
    if !removed.is_empty() {
        // Replaced in one step: it holds every other default application too.
        let mut tmp = file.clone().into_os_string();
        tmp.push(format!(".browser-picker-{}", std::process::id()));
        let replaced = std::fs::write(&tmp, text)
            .and_then(|()| std::fs::set_permissions(&tmp, file.metadata()?.permissions()))
            .and_then(|()| std::fs::rename(&tmp, &file));
        if replaced.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        replaced?;
    }
    Ok(removed)
}

/// Brings a copy of the schema that sits beside the rules file up to date:
/// one from an older version marks new settings as mistakes. Only a copy
/// that's there already, as only some people want one. Written in place, so
/// a symlinked copy stays a symlink.
fn update_schema(rules: &Path) {
    let file = rules.with_file_name("rules.schema.json");
    match replace_if_different(&file, SCHEMA_JSON.as_bytes()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Ok(true) => println!("updated {}", file.display()),
        Ok(false) => println!("already up to date: {}", file.display()),
        // Not worth failing the install for: links don't depend on it.
        Err(e) => println!("warning: cannot update {}: {e}", file.display()),
    }
}

/// Makes an existing file hold `data`. Returns whether it had to change.
fn replace_if_different(file: &Path, data: &[u8]) -> std::io::Result<bool> {
    match read_regular(file, data.len() as u64) {
        Ok(old) if old == data => return Ok(false),
        Err(e) if e.kind() != std::io::ErrorKind::FileTooLarge => return Err(e),
        _ => {}
    }
    std::fs::write(file, data)?;
    Ok(true)
}

pub fn cmd_install() -> i32 {
    let me = self_exe().unwrap_or_else(|| PathBuf::from("browser-picker"));
    let me_s = me.to_string_lossy().into_owned();
    if !is_executable(&me) {
        println!(
            "warning: {me_s} is not executable; run: chmod +x {}",
            shell_quote(&me_s)
        );
    }
    let data = xdg("XDG_DATA_HOME", ".local/share");
    let dir = data.join("applications");
    let name = &format!("{APP_ID}.desktop");
    let desktop = dir.join(name);
    let launcher = dir.join(format!("{CLIPBOARD_APP_ID}.desktop"));
    let icon = data.join("icons/hicolor/scalable/apps/browser-picker.svg");
    let rules_file = config_path();
    let paths = [&me, &rules_file, &icon].map(|p| p.to_string_lossy());
    let [Some(exec), Some(rules), Some(_)] = paths.each_ref().map(|p| desktop_exec_arg(p)) else {
        let odd = paths.iter().find(|p| desktop_exec_arg(p).is_none());
        eprintln!(
            "browser-picker: can't name {} in a desktop entry",
            repr(odd.map_or("", |p| p))
        );
        return 1;
    };
    let types = schemes::registered_types();
    let joined = types.join(";");
    // The icon by its path, not its name: found at once, whatever a desktop
    // has cached of its icon directories. Not an Exec key, so less quoting.
    let icon_value = paths[2].replace('\\', "\\\\");
    let values = [
        ("exec", exec.as_str()),
        ("rules", &rules),
        ("icon", &icon_value),
        ("types", &joined),
        ("comment", &localised("Comment", |e| e.handler_comment)),
        ("launcher", &localised("Name", |e| e.launcher)),
        ("launcher_comment", &localised("Comment", |e| e.launcher_comment)),
        ("keywords", &localised("Keywords", |e| e.keywords)),
        ("selected", &localised("Name", |e| e.selected)),
        ("edit_rules", &localised("Name", |e| e.edit_rules)),
    ];
    let entry = fill(DESKTOP_ENTRY, &values);
    for (file, data) in [
        (&icon, ICON),
        (&desktop, entry.as_bytes()),
        (&launcher, fill(CLIPBOARD_ENTRY, &values).as_bytes()),
    ] {
        if !write_file(file, data) {
            return 1;
        }
        println!("wrote {}", file.display());
    }
    update_schema(&rules_file);
    let dir_s = dir.to_string_lossy().into_owned();
    let run = |c: &[&str]| {
        if which(c[0]).is_none() {
            println!("skipped (not installed): {}", shell_join(c));
            return;
        }
        // Say so first: xdg-settings can take seconds, and silence looks
        // like a hang. Rust's stdout flushes at each newline, even to a pipe.
        println!("running: {}", shell_join(c));
        let start = Instant::now();
        let result = Command::new(c[0]).args(&c[1..]).stdin(Stdio::null()).output();
        let secs = start.elapsed().as_secs_f64();
        match result {
            Ok(o) if o.status.success() => println!("  ok ({secs:.1} s)"),
            Ok(o) => println!(
                "  failed ({}, {secs:.1} s): {}",
                o.status,
                String::from_utf8_lossy(&o.stderr).trim()
            ),
            Err(e) => println!("  failed: {e}"),
        }
    };
    run(&["xdg-settings", "set", "default-web-browser", name]);
    let mut xdg_mime = vec!["xdg-mime", "default", name];
    xdg_mime.extend(types.iter().map(String::as_str));
    run(&xdg_mime);

    // xdg-settings also registers us for schemes we refuse, both in our
    // desktop entry and in mimeapps.list: put both right, before
    // update-desktop-database caches the entry.
    if !write_file(&desktop, entry.as_bytes()) {
        return 1;
    }
    let lists = [
        xdg("XDG_CONFIG_HOME", ".config").join("mimeapps.list"),
        dir.join("mimeapps.list"), // where older xdg-utils wrote
    ];
    for list in lists {
        match unregister_refused(&list, name) {
            Ok(removed) if removed.is_empty() => {}
            Ok(removed) => println!("removed from {}: {}", list.display(), removed.join(", ")),
            Err(e) => println!("warning: cannot tidy {}: {e}", list.display()),
        }
    }
    run(&["update-desktop-database", &dir_s]);
    if let Some(b) = std::env::var_os("BROWSER").filter(|b| !b.is_empty()) {
        println!(
            "note: $BROWSER is set to {}; some programs use it instead of the desktop default.",
            repr(&b.to_string_lossy())
        );
    }
    if !rules_file.exists() {
        println!(
            "note: no rules yet; copy the sample rules.toml to {}",
            rules_file.display()
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_exec_quoting() {
        assert_eq!(desktop_exec_arg("/usr/bin/bp").unwrap(), "/usr/bin/bp");
        assert_eq!(desktop_exec_arg("/a 100%/bp").unwrap(), r#""/a 100%%/bp""#);
        // `$` escaped inside the quotes, and that backslash doubled again.
        assert_eq!(desktop_exec_arg("/a$b/bp").unwrap(), r#""/a\\$b/bp""#);
        assert_eq!(desktop_exec_arg("/a\\b").unwrap(), r#""/a\\\\b""#);
        assert!(desktop_exec_arg("/a\nb").is_none());
    }

    #[test]
    fn a_value_filled_in_is_not_filled_in_again() {
        let values = [("a", "/x{b}y"), ("b", "B")];
        assert_eq!(fill("1{a}2{b}3\n", &values), "1/x{b}y2B3\n");
    }
}
