//! Spanish. Formal ("pulse", "copie"), as desktops are.

use super::{Entry, KeyName, Place, Text, Why, code, count};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static ES: Text = Text {
    code: "es",
    letters: "",

    comma: ", ",
    and: " y ",
    or: " o ",
    colon: ": ",
    stop: ". ",

    title: "Abrir enlace con…",
    no_link: "(sin enlace: solo abrir el navegador)",
    no_browsers: "No se ha encontrado ninguno de los navegadores que browser-picker conoce.",
    more: |n| format!("(+{n} más)"),
    warning: "Atención: ",
    opening: |browser| format!("Abriendo en {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "no se ha indicado ningún enlace".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("regla {n}"),
        Reason::Rule { n, note } => format!("regla {n}: {note}"),
        Reason::Fallback => "ninguna regla coincide (opción predeterminada)".into(),
        Reason::NoMatch => "ninguna regla coincide".into(),
        Reason::Differ => "a estos enlaces se les aplican reglas distintas".into(),
    },

    clean_up: "Limpiar",
    undo: "Deshacer la limpieza",
    look: "Ver con detalle",
    options: "Limpiezas para este enlace",
    open_as_is: "Abrir tal cual",
    use_clipboard: "Usar el portapapeles",
    use_primary: "Usar el texto seleccionado",
    back: "Volver a los navegadores",

    rows_open: "1–9 / letra: abrir",
    rows_select: "1–9 / letra: seleccionar",
    rows_tick: "1–9 o Espacio: marcar",
    scroll: "Re Pág/Av Pág, Inicio/Fin: recorrer la lista",
    to_open: "abrir",
    to_cancel: "cancelar",
    to_go_back: "volver",
    to_copy: "copiar enlace",
    to_copy_cleaned: "copiar enlace limpio",
    to_read_again: "volver a leer el portapapeles",
    to_show_link: "mostrar u ocultar el enlace completo",
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Mayús",
        KeyName::Enter => "Intro",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Supr",
        KeyName::Backspace => "Retroceso",
        KeyName::Left => "Izquierda",
        KeyName::Right => "Derecha",
        KeyName::Up => "Arriba",
        KeyName::Down => "Abajo",
    },

    recommended: "Recomendado",
    fixed: "Limpiado: ",
    cleaned: "Este es el enlace limpio, tal como se abrirá.",
    as_received: "Este es el enlace tal como llegó.",
    scheme_added: "Se ha añadido https://, que falta en el texto copiado.",
    has: |what| format!("A este enlace le conviene una limpieza: {what}."),
    malformed: |what| format!("Atención, este enlace está mal formado: {what}."),
    not_opened: |key| match key {
        Some(k) => format!("Aún sin abrir: límpielo, o pulse {k} para abrirlo tal cual."),
        None => "Aún sin abrir: límpielo, o use el botón para abrirlo tal cual.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("No se ha abierto: necesita https:// delante ({k})."),
        None => "No se ha abierto: necesita https:// delante.".into(),
    },
    too_long: |size, most| {
        format!("Atención, es demasiado largo para abrirlo: {size} bytes, y el máximo es {most}.")
    },
    can_shorten: "Con una limpieza, el enlace será lo bastante corto para abrirlo.",
    cannot_shorten: "Incluso limpio, el enlace sigue siendo demasiado largo.",
    copy_instead: "Aun así, puede copiarlo para abrirlo de otra manera.",
    fix: |f| match f {
        Fix::Scheme => "Poner https:// delante",
        Fix::EscapeBytes => "Escribir los caracteres dañados como %XX",
        Fix::ReplaceBytes => "Sustituir los caracteres dañados por U+FFFD",
        Fix::Breaks => "Quitar saltos de línea y tabuladores",
        Fix::Controls => "Quitar caracteres de control",
        Fix::Invisible => "Quitar caracteres invisibles",
        Fix::Ends => "Quitar espacios de los extremos",
        Fix::Tracking => "Quitar parámetros de rastreo",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "falta https:// al principio".into(),
        Problem::BadBytes => count(
            n,
            "carácter dañado (UTF-8 no válido)",
            "caracteres dañados (UTF-8 no válido)",
        ),
        Problem::Wrapped => count(
            n,
            "salto de línea con espacios al lado",
            "saltos de línea con espacios al lado",
        ),
        Problem::Breaks => count(n, "salto de línea o tabulador", "saltos de línea o tabuladores"),
        Problem::Controls => count(n, "carácter de control", "caracteres de control"),
        Problem::Invisible => count(n, "carácter invisible", "caracteres invisibles"),
        Problem::Ends => format!("espacios o similares {places}"),
        Problem::Tracking => count(n, "parámetro de rastreo", "parámetros de rastreo"),
    },
    about: |p| match p {
        Problem::NoScheme => "Muchos programas lo omiten, pero sin él no se puede abrir el enlace.",
        Problem::BadBytes => {
            "A veces los navegadores ponen en su lugar U+FFFD, el signo de «carácter desconocido», y se pierde lo que había."
        }
        Problem::Wrapped => {
            "Ocurre cuando un enlace se parte en líneas con sangría. Los navegadores conservan los espacios, y el resultado es otra dirección."
        }
        Problem::Breaks => "Los navegadores no lo tienen en cuenta.",
        Problem::Controls => "Un enlace no debería tener ninguno.",
        Problem::Invisible => "Puede que el enlace no sea lo que parece.",
        Problem::Ends => "Los navegadores suelen pasarlos por alto.",
        Problem::Tracking => "Así el sitio sabe dónde se encontró el enlace.",
    },
    within: |what, places| format!("{what}, en {places}"),
    place: |p| match p {
        Place::Start => "al principio",
        Place::End => "al final",
        Place::Address => "la dirección",
        Place::Query => "la consulta (tras «?»)",
        Place::Fragment => "el fragmento (tras «#»)",
    },

    goes_to: |host| format!("Atención: este enlace lleva a {host}."),
    decoded: |name| format!("Descodificado, el nombre con xn-- se ve así: «{name}»."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("«{name}» es solo un nombre de usuario, no el sitio."),
        Sign::UserName(None) => "Lo que hay delante de la @ es una contraseña, no el sitio.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => format!(
            "«{c}» ({u}) es una letra cirílica entre otras que no lo son.",
            u = code(*c)
        ),
        Sign::Mixed(c, Some(Alphabet::Greek)) => format!(
            "«{c}» ({u}) es una letra griega entre otras que no lo son.",
            u = code(*c)
        ),
        Sign::Mixed(c, None) => format!(
            "«{c}» ({u}) es de un alfabeto distinto al de las letras que la rodean.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("«{part}» solo tiene letras cirílicas que parecen latinas (a–z).")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("«{part}» solo tiene letras griegas que parecen latinas (a–z).")
        }
        Sign::Mark(c) => format!(
            "«{c}» ({u}) no es el signo de puntuación que parece.",
            u = code(*c)
        ),
    },
    lift_cover: "Levantar la tapa de seguridad",
    shut_cover: "Cerrar la tapa de seguridad",
    open_in: |browser| format!("Abrir en {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Sin abrir: levante antes la tapa de seguridad ({k})."),
        None => "Sin abrir: levante antes la tapa de seguridad con el botón.".into(),
    },
    cover_lifted: "La tapa de seguridad está levantada. Aún no se ha abierto nada.",
    to_lift: "levantar la tapa de seguridad",
    to_shut: "cerrar la tapa de seguridad",

    clipboard: "Portapapeles",
    primary: "Texto seleccionado",
    why: |w| match w {
        Why::Reading => "leyendo…",
        Why::Unread => "haga clic en esta ventana para leer el contenido",
        Why::Empty => "nada",
        Why::NotLink => "no es un enlace",
        Why::Secret => "marcado como secreto, así que no se ha leído",
        Why::NotText => "no es texto",
        Why::TooLong => "demasiado largo para abrirlo",
        Why::NoAnswer => "sin respuesta del programa de origen",
        Why::Missing => "no existe en este escritorio",
    },
    nothing_here: "Aquí no hay ningún enlace, pero en el otro origen sí.",
    nothing_to_open: |key| match key {
        Some(k) => format!("Aún no hay nada que abrir. Copie un enlace, vuelva aquí y pulse {k}."),
        None => "No hay nada que abrir. Copie un enlace y vuelva a iniciar el programa.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("No se ha copiado: el escritorio lo ha rechazado. Vuelva a probar con {k}."),
        None => "No se ha copiado: el escritorio lo ha rechazado.".into(),
    },
    already_copied: "Nada que copiar: ese enlace ya está en el portapapeles.",

    not_web_link: "No es un enlace web, así que no se abrirá.",
    ignored: "omitido (no es un enlace web): ",
    one_at_a_time: |tool| format!("{tool} solo acepta un enlace a la vez."),
    one_line_only: |tool| {
        format!(
            "{tool} no acepta enlaces que contengan un salto de línea o un carácter de control, ni que empiecen o terminen con un espacio."
        )
    },
    could_not_start: |command, error| format!("No se ha podido iniciar {command}: {error}"),
    stopped: |browser, status| {
        format!(
            "{browser} se ha cerrado justo después de iniciarse ({status}). Puede que no se haya abierto nada."
        )
    },
    close: "Cerrar",

    entry: Entry {
        handler_comment: "Elegir con qué perfil de navegador se abre un enlace",
        launcher: "Abrir enlace copiado",
        launcher_comment: "Elegir con qué perfil de navegador se abre el enlace copiado",
        keywords: "navegador;portapapeles;enlace;pegar;url;",
        selected: "Abrir texto seleccionado",
        edit_rules: "Editar reglas",
    },
};
