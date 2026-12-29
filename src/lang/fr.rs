//! French. A no-break space (`\u{a0}`) goes before a colon; the narrow one
//! that's better still isn't in every font.

use super::{Entry, KeyName, Place, Text, Why, code};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

/// Nought is singular in French, too.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n}\u{a0}{}", if n < 2 { one } else { many })
}

pub static FR: Text = Text {
    code: "fr",
    letters: "",

    comma: ", ",
    and: " et ",
    or: " ou ",
    colon: "\u{a0}: ",
    stop: ". ",

    title: "Ouvrir le lien avec…",
    no_link: "(aucun lien\u{a0}: ouvrir simplement le navigateur)",
    no_browsers: "Aucun des navigateurs que browser-picker connaît n'a été trouvé.",
    more: |n| format!("(+{n} autres)"),
    warning: "Attention\u{a0}: ",
    opening: |browser| format!("Ouverture dans {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "aucun lien fourni".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("règle {n}"),
        Reason::Rule { n, note } => format!("règle {n}\u{a0}: {note}"),
        Reason::Fallback => "aucune règle ne correspond (choix par défaut)".into(),
        Reason::NoMatch => "aucune règle ne correspond".into(),
        Reason::Differ => "ces liens correspondent à des règles différentes".into(),
    },

    clean_up: "Nettoyer",
    undo: "Annuler le nettoyage",
    look: "Examiner de plus près",
    options: "Nettoyages possibles pour ce lien",
    open_as_is: "Ouvrir tel quel",
    use_clipboard: "Utiliser plutôt le presse-papiers",
    use_primary: "Utiliser plutôt le texte sélectionné",
    back: "Retour aux navigateurs",

    rows_open: "1–9 / lettre\u{a0}: ouvrir",
    rows_select: "1–9 / lettre\u{a0}: sélectionner",
    rows_tick: "1–9 ou Espace\u{a0}: cocher",
    scroll: "Page préc./suiv., Début/Fin\u{a0}: parcourir la liste",
    to_open: "ouvrir",
    to_cancel: "annuler",
    to_go_back: "retour",
    to_copy: "copier le lien",
    to_copy_cleaned: "copier le lien nettoyé",
    to_read_again: "relire le presse-papiers",
    to_show_link: "afficher ou masquer le lien entier",
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Maj",
        KeyName::Enter => "Entrée",
        KeyName::Escape => "Échap",
        KeyName::Insert => "Inser",
        KeyName::Delete => "Suppr",
        KeyName::Backspace => "Retour arrière",
        KeyName::Left => "Gauche",
        KeyName::Right => "Droite",
        KeyName::Up => "Haut",
        KeyName::Down => "Bas",
    },

    recommended: "Recommandé",
    fixed: "Nettoyé\u{a0}: ",
    cleaned: "Voici le lien nettoyé, tel qu'il sera ouvert.",
    as_received: "Voici le lien tel qu'il est arrivé.",
    scheme_added: "https:// a été ajouté\u{a0}: le texte copié n'en a pas.",
    has: |what| format!("Ce lien a besoin d'un nettoyage\u{a0}: {what}."),
    malformed: |what| format!("Attention, ce lien est mal formé\u{a0}: {what}."),
    not_opened: |key| match key {
        Some(k) => {
            format!("Pas encore ouvert\u{a0}: nettoyez-le, ou appuyez sur {k} pour l'ouvrir tel quel.")
        }
        None => "Pas encore ouvert\u{a0}: nettoyez-le, ou utilisez le bouton pour l'ouvrir tel quel.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("Pas ouvert\u{a0}: il faut https:// au début ({k})."),
        None => "Pas ouvert\u{a0}: il faut https:// au début.".into(),
    },
    too_long: |size, most| {
        format!(
            "Attention, c'est trop long pour être ouvert\u{a0}: {size} octets, pour un maximum de {most}."
        )
    },
    can_shorten: "Une fois nettoyé, le lien sera assez court pour être ouvert.",
    cannot_shorten: "Même nettoyé, le lien reste trop long.",
    copy_instead: "Vous pouvez tout de même le copier, pour l'ouvrir autrement.",
    fix: |f| match f {
        Fix::Scheme => "Mettre https:// au début",
        Fix::EscapeBytes => "Écrire les caractères endommagés sous la forme %XX",
        Fix::ReplaceBytes => "Remplacer les caractères endommagés par U+FFFD",
        Fix::Breaks => "Supprimer les sauts de ligne et les tabulations",
        Fix::Controls => "Supprimer les caractères de contrôle",
        Fix::Invisible => "Supprimer les caractères invisibles",
        Fix::Ends => "Supprimer les espaces aux extrémités",
        Fix::Tracking => "Supprimer les paramètres de pistage",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "pas de https:// au début".into(),
        Problem::BadBytes => count(
            n,
            "caractère endommagé (UTF-8 non valide)",
            "caractères endommagés (UTF-8 non valide)",
        ),
        Problem::Wrapped => count(
            n,
            "saut de ligne accompagné d'espaces",
            "sauts de ligne accompagnés d'espaces",
        ),
        Problem::Breaks => count(n, "saut de ligne ou tabulation", "sauts de ligne ou tabulations"),
        Problem::Controls => count(n, "caractère de contrôle", "caractères de contrôle"),
        Problem::Invisible => count(n, "caractère invisible", "caractères invisibles"),
        Problem::Ends => format!("espaces ou équivalent {places}"),
        Problem::Tracking => count(n, "paramètre de pistage", "paramètres de pistage"),
    },
    about: |p| match p {
        Problem::NoScheme => {
            "Beaucoup de programmes l'omettent, mais sans lui le lien ne peut pas être ouvert."
        }
        Problem::BadBytes => {
            "Les navigateurs y mettent parfois U+FFFD, le signe «\u{a0}caractère inconnu\u{a0}», et ce qui s'y trouvait est alors perdu."
        }
        Problem::Wrapped => {
            "Cela arrive quand un lien est coupé et mis en retrait. Les navigateurs gardent les espaces, ce qui donne une autre adresse."
        }
        Problem::Breaks => "Les navigateurs n'en tiennent pas compte.",
        Problem::Controls => "Un lien ne devrait pas en contenir.",
        Problem::Invisible => "Le lien n'est peut-être pas ce qu'il paraît.",
        Problem::Ends => "En général, les navigateurs n'en tiennent pas compte.",
        Problem::Tracking => "Le site apprend ainsi où le lien a été trouvé.",
    },
    within: |what, places| format!("{what}, dans {places}"),
    place: |p| match p {
        Place::Start => "au début",
        Place::End => "à la fin",
        Place::Address => "l'adresse",
        Place::Query => "la requête (après «\u{a0}?\u{a0}»)",
        Place::Fragment => "le fragment (après «\u{a0}#\u{a0}»)",
    },

    goes_to: |host| format!("Attention, ce lien mène à {host}."),
    decoded: |name| format!("Décodé, le nom en xn-- ressemble à ceci\u{a0}: «\u{a0}{name}\u{a0}»."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => {
            format!("«\u{a0}{name}\u{a0}» n'est qu'un nom d'utilisateur, pas le site.")
        }
        Sign::UserName(None) => "Ce qui précède le @ est un mot de passe, pas le site.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => format!(
            "«\u{a0}{c}\u{a0}» ({u}) est une lettre cyrillique parmi d'autres qui ne le sont pas.",
            u = code(*c)
        ),
        Sign::Mixed(c, Some(Alphabet::Greek)) => format!(
            "«\u{a0}{c}\u{a0}» ({u}) est une lettre grecque parmi d'autres qui ne le sont pas.",
            u = code(*c)
        ),
        Sign::Mixed(c, None) => format!(
            "«\u{a0}{c}\u{a0}» ({u}) vient d'un autre alphabet que les lettres voisines.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => format!(
            "«\u{a0}{part}\u{a0}» n'a que des lettres cyrilliques qui ressemblent à des lettres latines (a–z)."
        ),
        Sign::AllAlike(part, Alphabet::Greek) => format!(
            "«\u{a0}{part}\u{a0}» n'a que des lettres grecques qui ressemblent à des lettres latines (a–z)."
        ),
        Sign::Mark(c) => format!(
            "«\u{a0}{c}\u{a0}» ({u}) n'est pas le signe de ponctuation dont il a l'air.",
            u = code(*c)
        ),
    },
    lift_cover: "Soulever le capot de sécurité",
    shut_cover: "Refermer le capot de sécurité",
    open_in: |browser| format!("Ouvrir dans {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Pas ouvert\u{a0}: soulevez d'abord le capot de sécurité ({k})."),
        None => "Pas ouvert\u{a0}: soulevez d'abord le capot de sécurité avec le bouton.".into(),
    },
    cover_lifted: "Le capot de sécurité est soulevé. Rien n'a encore été ouvert.",
    to_lift: "soulever le capot de sécurité",
    to_shut: "refermer le capot de sécurité",

    clipboard: "Presse-papiers",
    primary: "Texte sélectionné",
    why: |w| match w {
        Why::Reading => "lecture…",
        Why::Unread => "cliquez sur cette fenêtre pour lire le contenu",
        Why::Empty => "vide",
        Why::NotLink => "pas un lien",
        Why::Secret => "marqué comme secret, donc pas lu",
        Why::NotText => "pas du texte",
        Why::TooLong => "trop long pour être ouvert",
        Why::NoAnswer => "pas de réponse du programme d'origine",
        Why::Missing => "absent de ce bureau",
    },
    nothing_here: "Il n'y a pas de lien ici, mais il y en a un dans l'autre source.",
    nothing_to_open: |key| match key {
        Some(k) => format!("Rien à ouvrir pour l'instant. Copiez un lien, revenez ici et appuyez sur {k}."),
        None => "Rien à ouvrir. Copiez un lien, puis relancez ce programme.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Pas copié\u{a0}: le bureau a refusé. Réessayez avec {k}."),
        None => "Pas copié\u{a0}: le bureau a refusé.".into(),
    },
    already_copied: "Rien à copier\u{a0}: ce lien est déjà dans le presse-papiers.",

    not_web_link: "Ce n'est pas un lien web, il ne sera donc pas ouvert.",
    ignored: "ignoré (pas un lien web)\u{a0}: ",
    one_at_a_time: |tool| format!("{tool} n'accepte qu'un seul lien à la fois."),
    one_line_only: |tool| {
        format!(
            "{tool} n'accepte pas les liens qui contiennent un saut de ligne ou un caractère de contrôle, ni ceux qui commencent ou finissent par une espace."
        )
    },
    could_not_start: |command, error| format!("Impossible de lancer {command}\u{a0}: {error}"),
    stopped: |browser, status| {
        format!(
            "{browser} s'est arrêté juste après son lancement ({status}). Il se peut que rien n'ait été ouvert."
        )
    },
    close: "Fermer",

    entry: Entry {
        handler_comment: "Choisir le profil de navigateur dans lequel ouvrir un lien",
        launcher: "Ouvrir le lien copié",
        launcher_comment: "Choisir le profil de navigateur dans lequel ouvrir le lien copié",
        keywords: "navigateur;presse-papiers;lien;coller;url;",
        selected: "Ouvrir le texte sélectionné",
        edit_rules: "Modifier les règles",
    },
};
