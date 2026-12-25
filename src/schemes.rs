//! The link schemes we deal in: the one list behind both the check on
//! every link (`src/main.rs`) and what `--install` registers.

struct Scheme {
    name: &'static str,
    /// Whether `--install` makes us the handler for it.
    register: bool,
}

const SCHEMES: &[Scheme] = &[
    Scheme {
        name: "http",
        register: true,
    },
    Scheme {
        name: "https",
        register: true,
    },
    // Not registered: local pages reach us as text/html, and a handler for
    // `file` itself could be handed every kind of local file.
    Scheme {
        name: "file",
        register: false,
    },
];

const HANDLER_PREFIX: &str = "x-scheme-handler/";

/// The scheme as written (before parsing), lowercased; empty if none.
pub fn raw(s: &str) -> String {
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

/// Whether we open links with this (lowercase) scheme.
pub fn accepted(scheme: &str) -> bool {
    SCHEMES.iter().any(|s| s.name == scheme)
}

pub fn names() -> impl Iterator<Item = &'static str> {
    SCHEMES.iter().map(|s| s.name)
}

/// The accepted schemes, for a message.
pub fn accepted_list() -> String {
    names().collect::<Vec<_>>().join(", ")
}

/// The MIME types `--install` registers us for.
pub fn registered_types() -> Vec<String> {
    SCHEMES
        .iter()
        .filter(|s| s.register)
        .map(|s| format!("{HANDLER_PREFIX}{}", s.name))
        .chain(["text/html", "application/xhtml+xml"].map(String::from))
        .collect()
}

/// `mimeapps.list` text without `app` as the handler for any scheme we'd
/// refuse, and the MIME types changed. `xdg-settings set
/// default-web-browser` registers `about` and `unknown` unasked. Other
/// applications' entries, and `[Removed Associations]`, stay as they are.
pub fn without_refused(text: &str, app: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut changed: Vec<String> = Vec::new();
    let mut in_scope = false;
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        if t.starts_with('[') {
            in_scope = matches!(t, "[Default Applications]" | "[Added Associations]");
        }
        let refused = t.split_once('=').filter(|(key, _)| {
            in_scope
                && key
                    .trim()
                    .strip_prefix(HANDLER_PREFIX)
                    .is_some_and(|s| !accepted(&s.to_ascii_lowercase()))
        });
        let Some((key, apps)) = refused else {
            out.push_str(line);
            continue;
        };
        let apps: Vec<&str> = apps.split(';').map(str::trim).filter(|a| !a.is_empty()).collect();
        if !apps.contains(&app) {
            out.push_str(line);
            continue;
        }
        let key = key.trim().to_string();
        let others: Vec<&str> = apps.into_iter().filter(|a| *a != app).collect();
        if !others.is_empty() {
            out.push_str(&format!("{key}={};\n", others.join(";")));
        }
        if !changed.contains(&key) {
            changed.push(key);
        }
    }
    (out, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_registered_is_accepted() {
        let types = registered_types();
        assert_eq!(
            types,
            [
                "x-scheme-handler/http",
                "x-scheme-handler/https",
                "text/html",
                "application/xhtml+xml"
            ]
        );
        for s in types.iter().filter_map(|t| t.strip_prefix(HANDLER_PREFIX)) {
            assert!(accepted(s), "{s} is registered but refused");
        }
    }

    #[test]
    fn only_our_refused_schemes_are_removed() {
        let text = "\
# comment
[Default Applications]
x-scheme-handler/http=me.desktop
x-scheme-handler/about=me.desktop
x-scheme-handler/unknown=other.desktop
x-scheme-handler/file=me.desktop
x-scheme-handler/mailto=mail.desktop
text/plain=me.desktop

[Added Associations]
x-scheme-handler/about=other.desktop;me.desktop;third.desktop;
x-scheme-handler/unknown=me.desktop;

[Removed Associations]
x-scheme-handler/about=me.desktop;
";
        let (out, changed) = without_refused(text, "me.desktop");
        assert_eq!(
            out,
            "\
# comment
[Default Applications]
x-scheme-handler/http=me.desktop
x-scheme-handler/unknown=other.desktop
x-scheme-handler/file=me.desktop
x-scheme-handler/mailto=mail.desktop
text/plain=me.desktop

[Added Associations]
x-scheme-handler/about=other.desktop;third.desktop;

[Removed Associations]
x-scheme-handler/about=me.desktop;
"
        );
        assert_eq!(changed, ["x-scheme-handler/about", "x-scheme-handler/unknown"]);
        assert_eq!(without_refused(&out, "me.desktop"), (out.clone(), vec![]));
    }
}
