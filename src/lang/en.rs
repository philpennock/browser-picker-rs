//! English: what the others are translated from.

use super::{Entry, KeyName, Place, Text, Why, code, count};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static EN: Text = Text {
    code: "en",
    letters: "",

    comma: ", ",
    and: " and ",
    or: " or ",
    colon: ": ",
    stop: ". ",

    title: "Open link with…",
    no_link: "(no link: just open the browser)",
    no_browsers: "None of the browsers that browser-picker knows were found.",
    more: |n| format!("(+{n} more)"),
    warning: "Warning: ",
    opening: |browser| format!("Opening in {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "no URL given".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("rule {n}"),
        Reason::Rule { n, note } => format!("rule {n}: {note}"),
        Reason::Fallback => "no rule matched (fallback)".into(),
        Reason::NoMatch => "no rule matched".into(),
        Reason::Differ => "these links match different rules".into(),
    },

    clean_up: "Clean up",
    undo: "Undo clean-up",
    look: "Look closer",
    options: "Clean-ups for this link",
    open_as_is: "Open as it is",
    use_clipboard: "Use the clipboard instead",
    use_primary: "Use the selected text instead",
    back: "Back to the browsers",

    rows_open: "1–9 / letter: open",
    rows_select: "1–9 / letter: select",
    rows_tick: "1–9 or Space: tick",
    scroll: "Page Up/Down, Home/End: move through the list",
    to_open: "open",
    to_cancel: "cancel",
    to_go_back: "back",
    to_copy: "copy link",
    to_copy_cleaned: "copy cleaned link",
    to_read_again: "read the clipboard again",
    to_show_link: "show or hide the whole link",
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Shift",
        KeyName::Enter => "Enter",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Delete",
        KeyName::Backspace => "Backspace",
        KeyName::Left => "Left",
        KeyName::Right => "Right",
        KeyName::Up => "Up",
        KeyName::Down => "Down",
    },

    recommended: "Recommended",
    fixed: "Cleaned up: ",
    cleaned: "This is the link cleaned up, as it will be opened.",
    as_received: "This is the link as it arrived.",
    scheme_added: "https:// was added: the copied text has none.",
    has: |what| format!("This link has {what}."),
    malformed: |what| format!("Warning: this link has {what}."),
    not_opened: |key| match key {
        Some(k) => format!("Not opened yet: clean it up, or press {k} to open it as it is."),
        None => "Not opened yet: clean it up, or use the button to open it as it is.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("Not opened: it needs https:// in front ({k})."),
        None => "Not opened: it needs https:// in front.".into(),
    },
    too_long: |size, most| {
        format!("Warning: this is too long to open: {size} bytes, and the most is {most}.")
    },
    can_shorten: "Cleaning it up makes it short enough to open.",
    cannot_shorten: "Cleaning it up doesn't make it short enough.",
    copy_instead: "You can still copy it, to open it some other way.",
    fix: |f| match f {
        Fix::Scheme => "Put https:// in front",
        Fix::EscapeBytes => "Write broken characters as %XX",
        Fix::ReplaceBytes => "Replace broken characters with U+FFFD",
        Fix::Breaks => "Remove line breaks and tabs",
        Fix::Controls => "Remove control characters",
        Fix::Invisible => "Remove invisible characters",
        Fix::Ends => "Remove spaces at the ends",
        Fix::Tracking => "Remove tracking tags",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "no https:// at the start".into(),
        Problem::BadBytes => count(
            n,
            "broken character (not valid UTF-8)",
            "broken characters (not valid UTF-8)",
        ),
        Problem::Wrapped => count(
            n,
            "line break with spaces beside it",
            "line breaks with spaces beside them",
        ),
        Problem::Breaks => count(n, "line break or tab inside it", "line breaks or tabs inside it"),
        Problem::Controls => count(n, "control character", "control characters"),
        Problem::Invisible => count(n, "invisible character", "invisible characters"),
        Problem::Ends => format!("spaces or similar at {places}"),
        Problem::Tracking => count(n, "tracking tag", "tracking tags"),
    },
    about: |p| match p {
        Problem::NoScheme => "Many programs leave it out, but the link can't be opened without.",
        Problem::BadBytes => {
            "Browsers may put U+FFFD, the “unknown character” mark, in place of each, which loses what was there."
        }
        Problem::Wrapped => {
            "This happens when a link is wrapped and indented. Browsers keep the spaces, which makes it a different address."
        }
        Problem::Breaks => "Browsers skip these.",
        Problem::Controls => "Links shouldn't have any.",
        Problem::Invisible => "The link may not be what it looks like.",
        Problem::Ends => "Browsers mostly ignore them.",
        Problem::Tracking => "They tell the site where you found the link.",
    },
    within: |what, places| format!("{what}, in {places}"),
    place: |p| match p {
        Place::Start => "the start",
        Place::End => "the end",
        Place::Address => "the address",
        Place::Query => "the query (after “?”)",
        Place::Fragment => "the fragment (after “#”)",
    },

    goes_to: |host| format!("Warning: this link goes to {host}."),
    decoded: |name| format!("Decoded, the xn-- name looks like “{name}”."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("“{name}” is only a user name, not the site."),
        Sign::UserName(None) => "What's in front of the @ is a password, not the site.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => {
            format!(
                "“{c}” ({u}) is a Cyrillic letter mixed in with non-Cyrillic ones.",
                u = code(*c)
            )
        }
        Sign::Mixed(c, Some(Alphabet::Greek)) => {
            format!(
                "“{c}” ({u}) is a Greek letter mixed in with non-Greek ones.",
                u = code(*c)
            )
        }
        Sign::Mixed(c, None) => format!(
            "“{c}” ({u}) isn't from the same alphabet as the letters around it.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("“{part}” is all Cyrillic letters that look like Latin ones (a–z).")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("“{part}” is all Greek letters that look like Latin ones (a–z).")
        }
        Sign::Mark(c) => format!(
            "“{c}” ({u}) isn't the punctuation mark it looks like.",
            u = code(*c)
        ),
    },
    lift_cover: "Lift the safety cover",
    shut_cover: "Shut the safety cover",
    open_in: |browser| format!("Open in {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Not opened: first lift the safety cover ({k})."),
        None => "Not opened: first lift the safety cover, with the button.".into(),
    },
    cover_lifted: "The safety cover is lifted. Nothing has been opened yet.",
    to_lift: "lift the safety cover",
    to_shut: "shut the safety cover",

    clipboard: "Clipboard",
    primary: "Selected text",
    why: |w| match w {
        Why::Reading => "reading…",
        Why::Unread => "click this window to read it",
        Why::Empty => "empty",
        Why::NotLink => "not a URL",
        Why::Secret => "marked secret, so not read",
        Why::NotText => "not text",
        Why::TooLong => "too long to open",
        Why::NoAnswer => "no answer from the program it came from",
        Why::Missing => "not available on this desktop",
    },
    nothing_here: "There's no link here, but the other clipboard has one.",
    nothing_to_open: |key| match key {
        Some(k) => format!("Nothing to open yet. Copy a link, come back here and press {k}."),
        None => "Nothing to open. Copy a link, then start this again.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Not copied: the desktop refused. Try {k} again."),
        None => "Not copied: the desktop refused.".into(),
    },
    already_copied: "Nothing to copy: that link is on the clipboard already.",

    not_web_link: "Not a web link, so not opening it.",
    ignored: "ignored (not a web link): ",
    one_at_a_time: |tool| format!("{tool} takes only one link at a time."),
    one_line_only: |tool| {
        format!(
            "{tool} can't take a link with a line break or control character in it, or a space at either end."
        )
    },
    could_not_start: |command, error| format!("Could not start {command}: {error}"),
    stopped: |browser, status| {
        format!("{browser} stopped just after starting ({status}), so this may not have opened.")
    },
    close: "Close",

    entry: Entry {
        handler_comment: "Choose which browser profile opens a link",
        launcher: "Open Copied Link",
        launcher_comment: "Choose which browser profile opens the link you copied",
        keywords: "browser;clipboard;link;paste;url;",
        selected: "Open Selected Text",
        edit_rules: "Edit Rules",
    },
};
