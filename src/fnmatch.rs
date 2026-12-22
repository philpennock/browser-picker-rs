//! Shell-style globs: `*` matches anything in the text it is given
//! (including `/`: `src/urlpattern.rs` keeps link parts apart), `?`
//! one character, `[...]` a class (`[!...]` negated, `a-z` ranges). An
//! unclosed `[` is literal and there are no escapes. Case-sensitive: callers
//! lowercase both sides for case-blind matching.

#[derive(Debug)]
enum Tok {
    Lit(char),
    Any,
    Star,
    Class { neg: bool, items: Vec<(char, char)> },
}

fn compile(pat: &str) -> Vec<Tok> {
    let p: Vec<char> = pat.chars().collect();
    let n = p.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let c = p[i];
        i += 1;
        match c {
            '*' => {
                if !matches!(out.last(), Some(Tok::Star)) {
                    out.push(Tok::Star);
                }
            }
            '?' => out.push(Tok::Any),
            '[' => {
                let mut j = i;
                if j < n && p[j] == '!' {
                    j += 1;
                }
                if j < n && p[j] == ']' {
                    j += 1;
                }
                while j < n && p[j] != ']' {
                    j += 1;
                }
                if j >= n {
                    out.push(Tok::Lit('['));
                    continue;
                }
                let stuff = &p[i..j];
                i = j + 1;
                let (neg, body) = match stuff.first() {
                    Some('!') => (true, &stuff[1..]),
                    _ => (false, stuff),
                };
                let mut items = Vec::new();
                let mut k = 0;
                while k < body.len() {
                    if k + 2 < body.len() && body[k + 1] == '-' {
                        if body[k] <= body[k + 2] {
                            items.push((body[k], body[k + 2]));
                        }
                        k += 3;
                    } else {
                        items.push((body[k], body[k]));
                        k += 1;
                    }
                }
                out.push(Tok::Class { neg, items });
            }
            c => out.push(Tok::Lit(c)),
        }
    }
    out
}

fn tok_matches(t: &Tok, c: char) -> bool {
    match t {
        Tok::Lit(l) => *l == c,
        Tok::Any => true,
        Tok::Class { neg, items } => items.iter().any(|&(lo, hi)| lo <= c && c <= hi) != *neg,
        Tok::Star => unreachable!(),
    }
}

/// `fnmatch.fnmatchcase(s, pat)`.
pub fn fnmatchcase(s: &str, pat: &str) -> bool {
    let toks = compile(pat);
    let s: Vec<char> = s.chars().collect();
    let (mut si, mut ti) = (0, 0);
    let mut backtrack: Option<(usize, usize)> = None; // (token after star, string pos)
    while si < s.len() {
        if ti < toks.len() {
            if let Tok::Star = toks[ti] {
                backtrack = Some((ti + 1, si));
                ti += 1;
                continue;
            }
            if tok_matches(&toks[ti], s[si]) {
                ti += 1;
                si += 1;
                continue;
            }
        }
        match backtrack {
            Some((bt, bs)) => {
                ti = bt;
                si = bs + 1;
                backtrack = Some((bt, bs + 1));
            }
            None => return false,
        }
    }
    toks[ti..].iter().all(|t| matches!(t, Tok::Star))
}

/// Whether a target id or pattern contains glob characters.
pub fn is_glob(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

#[cfg(test)]
mod tests {
    use super::fnmatchcase as m;

    #[test]
    fn basics() {
        assert!(m("https://github.com/a/b", "https://github.com/*"));
        assert!(m("abc", "a?c"));
        assert!(!m("abc", "a?d"));
        assert!(m("a/b/c", "a*c"));
        assert!(m("", "*"));
        assert!(!m("", "?"));
        assert!(m("x.example.com", "*.example.com"));
        assert!(!m("example.com", "*.example.com"));
        assert!(m("aXb", "a*X*b"));
        assert!(!m("aXbY", "a*X*b"));
    }

    #[test]
    fn classes() {
        assert!(m("b", "[abc]"));
        assert!(!m("d", "[abc]"));
        assert!(m("d", "[!abc]"));
        assert!(m("m", "[a-z]"));
        assert!(!m("M", "[a-z]"));
        assert!(m("]", "[]]"));
        assert!(m("-", "[a-]"));
        assert!(m("-", "[-a]"));
        assert!(m("[", "["));
        assert!(m("[ab", "[ab"));
        assert!(!m("a", "[z-a]"));
        assert!(m("\\", "[\\]"));
        assert!(m("a\\b", "a\\b"));
    }
}
