//! How `--explain` and `--list` quote things: strings and TOML values the
//! way Python's `repr()` and `str()` show them, commands the way
//! `shlex.join` does. (The program began as a Python script; its output
//! format stayed, and `tests/golden/` pins it.)

use toml::Value;

fn is_control(c: char) -> bool {
    (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32))
}

/// `s` safe to print on a terminal: control characters (which could move
/// the cursor, retitle the window or forge lines) escaped as `repr` does,
/// the rest as is.
pub fn printable(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.chars().any(is_control) {
        return s.into();
    }
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if is_control(c) => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.into()
}

/// Python's `repr()` of a `str`.
pub fn repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if is_control(c) => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

/// Python's `repr()` of a list of strings: `['a', 'b']`.
pub fn repr_list<S: AsRef<str>>(items: &[S]) -> String {
    let parts: Vec<String> = items.iter().map(|s| repr(s.as_ref())).collect();
    format!("[{}]", parts.join(", "))
}

fn float(f: f64) -> String {
    if f.is_nan() {
        "nan".into()
    } else if f.is_infinite() {
        if f > 0.0 { "inf".into() } else { "-inf".into() }
    } else if f.fract() == 0.0 && f.abs() < 1e16 {
        format!("{f:.1}")
    } else {
        format!("{f}")
    }
}

/// Python's `repr()` of the value `tomllib` would have produced.
pub fn repr_value(v: &Value) -> String {
    match v {
        Value::String(s) => repr(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(repr_value).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Table(t) => {
            let parts: Vec<String> = t
                .iter()
                .map(|(k, v)| format!("{}: {}", repr(k), repr_value(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        other => str_value(other),
    }
}

/// Python's `str()` of the value `tomllib` would have produced.
pub fn str_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Integer(i) => i.to_string(),
        Value::Float(f) => float(*f),
        Value::Boolean(b) => if *b { "True" } else { "False" }.into(),
        Value::Datetime(d) => d.to_string(),
        Value::Array(_) | Value::Table(_) => repr_value(v),
    }
}

/// Python's truthiness of the value `tomllib` would have produced.
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::String(s) => !s.is_empty(),
        Value::Integer(i) => *i != 0,
        Value::Float(f) => *f != 0.0,
        Value::Boolean(b) => *b,
        Value::Datetime(_) => true,
        Value::Array(a) => !a.is_empty(),
        Value::Table(t) => !t.is_empty(),
    }
}

/// `shlex.quote`.
pub fn shell_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".into();
    }
    let safe = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if s.chars().all(safe) {
        s.to_string()
    } else if s.chars().any(is_control) {
        // Bash's $'...', so control characters show as escapes.
        let mut out = String::from("$'");
        for c in s.chars() {
            match c {
                '\\' | '\'' => {
                    out.push('\\');
                    out.push(c);
                }
                c if is_control(c) => out.push_str(&printable(&c.to_string())),
                c => out.push(c),
            }
        }
        out.push('\'');
        out
    } else {
        format!("'{}'", s.replace('\'', "'\"'\"'"))
    }
}

/// `shlex.join`.
pub fn shell_join<S: AsRef<str>>(argv: &[S]) -> String {
    argv.iter()
        .map(|a| shell_quote(a.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_are_escaped_for_terminals() {
        assert_eq!(printable("https://x.example/"), "https://x.example/");
        assert_eq!(printable("a\x1b]0;t\x07\nb"), "a\\x1b]0;t\\x07\\nb");
        assert_eq!(printable("\u{9b}2J"), "\\x9b2J");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("x\x1b[2J'\\"), "$'x\\x1b[2J\\'\\\\'");
    }

    #[test]
    fn repr_quotes_like_python() {
        assert_eq!(repr("abc"), "'abc'");
        assert_eq!(repr("it's"), "\"it's\"");
        assert_eq!(repr("it's \"x\""), "'it\\'s \"x\"'");
        assert_eq!(repr("a\\b\n"), "'a\\\\b\\n'");
        assert_eq!(repr("\x01"), "'\\x01'");
        assert_eq!(repr("Vivaldi — x"), "'Vivaldi — x'");
    }

    #[test]
    fn values_like_python() {
        assert_eq!(repr_value(&Value::Boolean(true)), "True");
        assert_eq!(repr_value(&Value::Float(1.0)), "1.0");
        assert_eq!(repr_value(&Value::Float(0.5)), "0.5");
        assert_eq!(
            repr_value(&Value::Array(vec![Value::String("a".into()), Value::Integer(3)])),
            "['a', 3]"
        );
        assert_eq!(str_value(&Value::String("x".into())), "x");
    }

    #[test]
    fn shell_quoting_like_shlex() {
        assert_eq!(shell_quote(""), "''");
        assert_eq!(
            shell_quote("--profile-directory=Profile 1"),
            "'--profile-directory=Profile 1'"
        );
        assert_eq!(shell_quote("a'b"), "'a'\"'\"'b'");
        assert_eq!(
            shell_quote("https://x.example/a?b=c"),
            "'https://x.example/a?b=c'"
        );
        assert_eq!(shell_quote("https://x.example/a"), "https://x.example/a");
    }
}
