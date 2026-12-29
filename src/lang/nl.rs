//! Dutch. Without "je" or "u": instructions are plain imperatives.

use super::{Entry, KeyName, Place, Text, Why, code, count};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static NL: Text = Text {
    code: "nl",
    letters: "",

    comma: ", ",
    and: " en ",
    or: " of ",
    colon: ": ",
    stop: ". ",

    title: "Link openen met…",
    no_link: "(geen link: alleen de browser openen)",
    no_browsers: "Geen enkele browser gevonden die browser-picker kent.",
    more: |n| format!("(+{n} meer)"),
    warning: "Let op: ",
    opening: |browser| format!("Wordt geopend in {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "geen link opgegeven".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("regel {n}"),
        Reason::Rule { n, note } => format!("regel {n}: {note}"),
        Reason::Fallback => "geen passende regel (standaardkeuze)".into(),
        Reason::NoMatch => "geen passende regel".into(),
        Reason::Differ => "voor deze links gelden verschillende regels".into(),
    },

    clean_up: "Opschonen",
    undo: "Opschonen ongedaan maken",
    look: "Nader bekijken",
    options: "Opschoonopties voor deze link",
    open_as_is: "Ongewijzigd openen",
    use_clipboard: "Het klembord gebruiken",
    use_primary: "De geselecteerde tekst gebruiken",
    back: "Terug naar de browsers",

    rows_open: "1–9 / letter: openen",
    rows_select: "1–9 / letter: selecteren",
    rows_tick: "1–9 of spatie: aanvinken",
    scroll: "Page Up/Down, Home/End: door de lijst bladeren",
    to_open: "openen",
    to_cancel: "annuleren",
    to_go_back: "terug",
    to_copy: "link kopiëren",
    to_copy_cleaned: "opgeschoonde link kopiëren",
    to_read_again: "klembord opnieuw lezen",
    to_show_link: "hele link tonen of verbergen",
    // Dutch keyboards have the English names on them.
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Shift",
        KeyName::Enter => "Enter",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Delete",
        KeyName::Backspace => "Backspace",
        KeyName::Left => "Links",
        KeyName::Right => "Rechts",
        KeyName::Up => "Omhoog",
        KeyName::Down => "Omlaag",
    },

    recommended: "Aanbevolen",
    fixed: "Opgeschoond: ",
    cleaned: "Dit is de opgeschoonde link, zoals die wordt geopend.",
    as_received: "Dit is de link zoals die is ontvangen.",
    scheme_added: "https:// is toegevoegd: dat ontbrak in de gekopieerde tekst.",
    has: |what| format!("Deze link bevat {what}."),
    malformed: |what| format!("Let op: deze link bevat {what}."),
    not_opened: |key| match key {
        Some(k) => {
            format!("Nog niet geopend: schoon de link op, of druk op {k} om die ongewijzigd te openen.")
        }
        None => {
            "Nog niet geopend: schoon de link op, of gebruik de knop om die ongewijzigd te openen.".into()
        }
    },
    not_openable: |key| match key {
        Some(k) => format!("Niet geopend: er moet https:// voor staan ({k})."),
        None => "Niet geopend: er moet https:// voor staan.".into(),
    },
    too_long: |size, most| {
        format!("Let op: dit is te lang om te openen: {size} bytes, en het maximum is {most}.")
    },
    can_shorten: "Na het opschonen is de link kort genoeg om te openen.",
    cannot_shorten: "Ook opgeschoond is de link te lang.",
    copy_instead: "Kopiëren kan nog wel, om de link op een andere manier te openen.",
    fix: |f| match f {
        Fix::Scheme => "https:// ervoor zetten",
        Fix::EscapeBytes => "Beschadigde tekens als %XX schrijven",
        Fix::ReplaceBytes => "Beschadigde tekens door U+FFFD vervangen",
        Fix::Breaks => "Regeleinden en tabs verwijderen",
        Fix::Controls => "Besturingstekens verwijderen",
        Fix::Invisible => "Onzichtbare tekens verwijderen",
        Fix::Ends => "Spaties aan begin en einde verwijderen",
        Fix::Tracking => "Trackingcodes verwijderen",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "geen https:// aan het begin".into(),
        Problem::BadBytes => count(
            n,
            "beschadigd teken (ongeldige UTF-8)",
            "beschadigde tekens (ongeldige UTF-8)",
        ),
        Problem::Wrapped => count(
            n,
            "regeleinde met spaties ernaast",
            "regeleinden met spaties ernaast",
        ),
        Problem::Breaks => count(n, "regeleinde of tab", "regeleinden of tabs"),
        Problem::Controls => count(n, "besturingsteken", "besturingstekens"),
        Problem::Invisible => count(n, "onzichtbaar teken", "onzichtbare tekens"),
        Problem::Ends => format!("spaties of iets dergelijks aan {places}"),
        Problem::Tracking => count(n, "trackingcode", "trackingcodes"),
    },
    about: |p| match p {
        Problem::NoScheme => {
            "Veel programma's laten dat weg, maar zonder https:// kan de link niet worden geopend."
        }
        Problem::BadBytes => {
            "Browsers zetten er soms U+FFFD voor in de plaats, het teken voor “onbekend”, en dan gaat verloren wat er stond."
        }
        Problem::Wrapped => {
            "Dat komt doordat een link is afgebroken en ingesprongen. Browsers laten de spaties staan, en dan is het een ander adres."
        }
        Problem::Breaks => "Browsers slaan dat over.",
        Problem::Controls => "Besturingstekens horen niet in een link.",
        Problem::Invisible => "De link is misschien niet wat hij lijkt.",
        Problem::Ends => "Browsers negeren die meestal.",
        Problem::Tracking => "Daaraan ziet de website waar de link is gevonden.",
    },
    within: |what, places| format!("{what}, in {places}"),
    place: |p| match p {
        Place::Start => "het begin",
        Place::End => "het einde",
        Place::Address => "het adres",
        Place::Query => "de query (na “?”)",
        Place::Fragment => "het fragment (na “#”)",
    },

    goes_to: |host| format!("Let op: deze link gaat naar {host}."),
    decoded: |name| format!("Gedecodeerd ziet de naam met xn-- er zo uit: “{name}”."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("“{name}” is maar een gebruikersnaam, niet de site."),
        Sign::UserName(None) => "Wat voor de @ staat is een wachtwoord, niet de site.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => format!(
            "“{c}” ({u}) is een cyrillische letter tussen niet-cyrillische.",
            u = code(*c)
        ),
        Sign::Mixed(c, Some(Alphabet::Greek)) => {
            format!(
                "“{c}” ({u}) is een Griekse letter tussen niet-Griekse.",
                u = code(*c)
            )
        }
        Sign::Mixed(c, None) => format!(
            "“{c}” ({u}) komt uit een ander alfabet dan de letters eromheen.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("“{part}” bestaat uit cyrillische letters die op Latijnse (a–z) lijken.")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("“{part}” bestaat uit Griekse letters die op Latijnse (a–z) lijken.")
        }
        Sign::Mark(c) => format!(
            "“{c}” ({u}) is niet het leesteken waar het op lijkt.",
            u = code(*c)
        ),
    },
    lift_cover: "Veiligheidsklep openen",
    shut_cover: "Veiligheidsklep sluiten",
    open_in: |browser| format!("Openen in {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Niet geopend: open eerst de veiligheidsklep ({k})."),
        None => "Niet geopend: open eerst de veiligheidsklep met de knop.".into(),
    },
    cover_lifted: "De veiligheidsklep is open. De link is nog niet geopend.",
    to_lift: "veiligheidsklep openen",
    to_shut: "veiligheidsklep sluiten",

    clipboard: "Klembord",
    primary: "Geselecteerde tekst",
    why: |w| match w {
        Why::Reading => "wordt gelezen…",
        Why::Unread => "klik op dit venster om het te lezen",
        Why::Empty => "leeg",
        Why::NotLink => "geen link",
        Why::Secret => "gemarkeerd als geheim, dus niet gelezen",
        Why::NotText => "geen tekst",
        Why::TooLong => "te lang om te openen",
        Why::NoAnswer => "geen antwoord van het programma waar het vandaan komt",
        Why::Missing => "bestaat niet op dit bureaublad",
    },
    nothing_here: "Hier staat geen link, maar in de andere bron wel.",
    nothing_to_open: |key| match key {
        Some(k) => format!("Nog niets te openen. Kopieer een link, kom hier terug en druk op {k}."),
        None => "Niets te openen. Kopieer een link en start dit opnieuw.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Niet gekopieerd: geweigerd door het bureaublad. Probeer {k} nog eens."),
        None => "Niet gekopieerd: geweigerd door het bureaublad.".into(),
    },
    already_copied: "Niets te kopiëren: die link staat al op het klembord.",

    not_web_link: "Dit is geen weblink en wordt daarom niet geopend.",
    ignored: "genegeerd (geen weblink): ",
    one_at_a_time: |tool| format!("{tool} neemt maar één link tegelijk aan."),
    one_line_only: |tool| {
        format!(
            "{tool} kan geen link aannemen met een regeleinde of stuurteken erin, of met een spatie aan het begin of eind."
        )
    },
    could_not_start: |command, error| format!("{command} kon niet worden gestart: {error}"),
    stopped: |browser, status| {
        format!("{browser} stopte vlak na het starten ({status}). Misschien is er niets geopend.")
    },
    close: "Sluiten",

    entry: Entry {
        handler_comment: "Kies in welk browserprofiel een link wordt geopend",
        launcher: "Gekopieerde link openen",
        launcher_comment: "Kies in welk browserprofiel de gekopieerde link wordt geopend",
        keywords: "browser;klembord;link;plakken;url;",
        selected: "Geselecteerde tekst openen",
        edit_rules: "Regels bewerken",
    },
};
