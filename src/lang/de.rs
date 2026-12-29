//! German. Formal, but without "Sie" where a plain infinitive will do.

use super::{Entry, KeyName, Place, Text, Why, code, count};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static DE: Text = Text {
    code: "de",
    letters: "",

    comma: ", ",
    and: " und ",
    or: " oder ",
    colon: ": ",
    stop: ". ",

    title: "Link öffnen mit…",
    no_link: "(kein Link: nur den Browser öffnen)",
    no_browsers: "Keiner der Browser, die browser-picker kennt, wurde gefunden.",
    more: |n| format!("(+{n} weitere)"),
    warning: "Achtung: ",
    opening: |browser| format!("Wird geöffnet in {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "kein Link angegeben".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("Regel {n}"),
        Reason::Rule { n, note } => format!("Regel {n}: {note}"),
        Reason::Fallback => "keine passende Regel (Standardauswahl)".into(),
        Reason::NoMatch => "keine passende Regel".into(),
        Reason::Differ => "für diese Links gelten verschiedene Regeln".into(),
    },

    clean_up: "Bereinigen",
    undo: "Bereinigung rückgängig machen",
    look: "Genauer ansehen",
    options: "Bereinigungen für diesen Link",
    open_as_is: "Unverändert öffnen",
    use_clipboard: "Stattdessen die Zwischenablage verwenden",
    use_primary: "Stattdessen den markierten Text verwenden",
    back: "Zurück zu den Browsern",

    rows_open: "1–9 / Buchstabe: öffnen",
    rows_select: "1–9 / Buchstabe: auswählen",
    rows_tick: "1–9 oder Leertaste: ankreuzen",
    scroll: "Bild auf/ab, Pos1/Ende: durch die Liste blättern",
    to_open: "öffnen",
    to_cancel: "abbrechen",
    to_go_back: "zurück",
    to_copy: "Link kopieren",
    to_copy_cleaned: "bereinigten Link kopieren",
    to_read_again: "Zwischenablage neu lesen",
    to_show_link: "ganzen Link ein- oder ausblenden",
    key: |k| match k {
        KeyName::Ctrl => "Strg",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Umschalt",
        KeyName::Enter => "Eingabe",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Einfg",
        KeyName::Delete => "Entf",
        KeyName::Backspace => "Rücktaste",
        KeyName::Left => "Links",
        KeyName::Right => "Rechts",
        KeyName::Up => "Auf",
        KeyName::Down => "Ab",
    },

    recommended: "Empfohlen",
    fixed: "Bereinigt: ",
    cleaned: "Das ist der bereinigte Link, so wie er geöffnet wird.",
    as_received: "Das ist der Link, so wie er ankam.",
    scheme_added: "https:// wurde ergänzt: Im kopierten Text fehlt es.",
    has: |what| format!("Dieser Link enthält {what}."),
    malformed: |what| format!("Achtung: Dieser Link enthält {what}."),
    not_opened: |key| match key {
        Some(k) => format!("Noch nicht geöffnet: Link bereinigen oder mit {k} unverändert öffnen."),
        None => "Noch nicht geöffnet: Link bereinigen oder mit der Schaltfläche unverändert öffnen.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("Nicht geöffnet: Davor muss https:// stehen ({k})."),
        None => "Nicht geöffnet: Davor muss https:// stehen.".into(),
    },
    too_long: |size, most| {
        format!("Achtung: Das ist zu lang zum Öffnen: {size} Bytes, erlaubt sind höchstens {most}.")
    },
    can_shorten: "Bereinigt ist der Link kurz genug zum Öffnen.",
    cannot_shorten: "Auch bereinigt ist der Link zu lang.",
    copy_instead: "Er lässt sich aber kopieren, um ihn auf andere Weise zu öffnen.",
    fix: |f| match f {
        Fix::Scheme => "https:// voranstellen",
        Fix::EscapeBytes => "Beschädigte Zeichen als %XX schreiben",
        Fix::ReplaceBytes => "Beschädigte Zeichen durch U+FFFD ersetzen",
        Fix::Breaks => "Zeilenumbrüche und Tabs entfernen",
        Fix::Controls => "Steuerzeichen entfernen",
        Fix::Invisible => "Unsichtbare Zeichen entfernen",
        Fix::Ends => "Leerzeichen an den Enden entfernen",
        Fix::Tracking => "Tracking-Parameter entfernen",
    },
    // After "enthält" and on their own, so in words that are the same in both.
    problem: |p, n, places| match p {
        Problem::NoScheme => "kein https:// am Anfang".into(),
        Problem::BadBytes => count(
            n,
            "beschädigtes Zeichen (ungültiges UTF-8)",
            "beschädigte Zeichen (ungültiges UTF-8)",
        ),
        Problem::Wrapped => count(
            n,
            "Zeilenumbruch mit Leerzeichen daneben",
            "Zeilenumbrüche mit Leerzeichen daneben",
        ),
        Problem::Breaks => count(n, "Zeilenumbruch oder Tab", "Zeilenumbrüche oder Tabs"),
        Problem::Controls => count(n, "Steuerzeichen", "Steuerzeichen"),
        Problem::Invisible => count(n, "unsichtbares Zeichen", "unsichtbare Zeichen"),
        Problem::Ends => format!("Leerzeichen oder Ähnliches {places}"),
        Problem::Tracking => count(n, "Tracking-Parameter", "Tracking-Parameter"),
    },
    about: |p| match p {
        Problem::NoScheme => {
            "Viele Programme lassen es weg, aber ohne https:// lässt sich der Link nicht öffnen."
        }
        Problem::BadBytes => {
            "Browser setzen dafür manchmal U+FFFD ein, das Zeichen für „unbekannt“, und was dort stand, geht verloren."
        }
        Problem::Wrapped => {
            "Das kommt vom Umbrechen und Einrücken eines Links. Browser behalten die Leerzeichen bei, und damit ist es eine andere Adresse."
        }
        Problem::Breaks => "Browser überspringen das.",
        Problem::Controls => "Steuerzeichen haben in Links nichts zu suchen.",
        Problem::Invisible => "Der Link ist vielleicht nicht das, wonach er aussieht.",
        Problem::Ends => "Browser ignorieren das meistens.",
        Problem::Tracking => "Daran erkennt die Website, wo der Link gefunden wurde.",
    },
    within: |what, places| format!("{what}, in {places}"),
    place: |p| match p {
        Place::Start => "am Anfang",
        Place::End => "am Ende",
        Place::Address => "der Adresse",
        Place::Query => "der Abfrage (nach „?“)",
        Place::Fragment => "dem Fragment (nach „#“)",
    },

    goes_to: |host| format!("Achtung: Dieser Link führt zu {host}."),
    decoded: |name| format!("Decodiert sieht der Name mit xn-- so aus: „{name}“."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("„{name}“ ist nur ein Benutzername, nicht die Website."),
        Sign::UserName(None) => "Vor dem @ steht ein Passwort, nicht die Website.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => format!(
            "„{c}“ ({u}) ist ein kyrillischer Buchstabe zwischen nicht kyrillischen.",
            u = code(*c)
        ),
        Sign::Mixed(c, Some(Alphabet::Greek)) => format!(
            "„{c}“ ({u}) ist ein griechischer Buchstabe zwischen nicht griechischen.",
            u = code(*c)
        ),
        Sign::Mixed(c, None) => format!(
            "„{c}“ ({u}) stammt aus einem anderen Alphabet als die Buchstaben daneben.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("„{part}“ besteht nur aus kyrillischen Buchstaben, die wie lateinische (a–z) aussehen.")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("„{part}“ besteht nur aus griechischen Buchstaben, die wie lateinische (a–z) aussehen.")
        }
        Sign::Mark(c) => format!(
            "„{c}“ ({u}) ist nicht das Satzzeichen, nach dem es aussieht.",
            u = code(*c)
        ),
    },
    lift_cover: "Schutzabdeckung öffnen",
    shut_cover: "Schutzabdeckung schließen",
    open_in: |browser| format!("Öffnen in {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Nicht geöffnet: zuerst die Schutzabdeckung öffnen ({k})."),
        None => "Nicht geöffnet: zuerst die Schutzabdeckung mit der Schaltfläche öffnen.".into(),
    },
    cover_lifted: "Die Schutzabdeckung ist offen. Der Link wurde noch nicht geöffnet.",
    to_lift: "Schutzabdeckung öffnen",
    to_shut: "Schutzabdeckung schließen",

    clipboard: "Zwischenablage",
    primary: "Markierter Text",
    why: |w| match w {
        Why::Reading => "wird gelesen…",
        Why::Unread => "zum Lesen in dieses Fenster klicken",
        Why::Empty => "leer",
        Why::NotLink => "kein Link",
        Why::Secret => "als geheim markiert, daher nicht gelesen",
        Why::NotText => "kein Text",
        Why::TooLong => "zu lang zum Öffnen",
        Why::NoAnswer => "keine Antwort vom Programm, aus dem es stammt",
        Why::Missing => "auf diesem Desktop nicht vorhanden",
    },
    nothing_here: "Hier ist kein Link, aber in der anderen Quelle.",
    nothing_to_open: |key| match key {
        Some(k) => {
            format!("Noch nichts zu öffnen. Einen Link kopieren, hierher zurückkehren und {k} drücken.")
        }
        None => "Nichts zu öffnen. Einen Link kopieren und dann neu starten.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Nicht kopiert: Der Desktop hat es abgelehnt. Bitte {k} noch einmal drücken."),
        None => "Nicht kopiert: Der Desktop hat es abgelehnt.".into(),
    },
    already_copied: "Nichts zu kopieren: Dieser Link ist schon in der Zwischenablage.",

    not_web_link: "Das ist kein Weblink und wird deshalb nicht geöffnet.",
    ignored: "ignoriert (kein Weblink): ",
    one_at_a_time: |tool| format!("{tool} nimmt nur einen Link auf einmal an."),
    one_line_only: |tool| {
        format!(
            "{tool} kann keinen Link annehmen, der einen Zeilenumbruch oder ein Steuerzeichen enthält oder mit einem Leerzeichen beginnt oder endet."
        )
    },
    could_not_start: |command, error| format!("{command} konnte nicht gestartet werden: {error}"),
    stopped: |browser, status| {
        format!(
            "{browser} hat sich kurz nach dem Start beendet ({status}). Möglicherweise wurde nichts geöffnet."
        )
    },
    close: "Schließen",

    entry: Entry {
        handler_comment: "Auswählen, in welchem Browserprofil ein Link geöffnet wird",
        launcher: "Kopierten Link öffnen",
        launcher_comment: "Auswählen, in welchem Browserprofil der kopierte Link geöffnet wird",
        keywords: "Browser;Zwischenablage;Link;Einfügen;URL;",
        selected: "Markierten Text öffnen",
        edit_rules: "Regeln bearbeiten",
    },
};
