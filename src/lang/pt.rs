//! Portuguese, for Brazil and everywhere else: Brazilian where the two
//! differ, as most speakers are there, but the word both use where there is
//! one. Imperatives without "você" ("copie", "pressione").

use super::{Entry, KeyName, Place, Text, Why, code, count};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static PT: Text = Text {
    code: "pt",
    letters: "",

    comma: ", ",
    and: " e ",
    or: " ou ",
    colon: ": ",
    stop: ". ",

    title: "Abrir link com…",
    no_link: "(sem link: só abrir o navegador)",
    no_browsers: "Não foi encontrado nenhum dos navegadores que o browser-picker conhece.",
    more: |n| format!("(+{n})"),
    warning: "Atenção: ",
    opening: |browser| format!("Abrindo em {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "nenhum link indicado".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("regra {n}"),
        Reason::Rule { n, note } => format!("regra {n}: {note}"),
        Reason::Fallback => "nenhuma regra corresponde (opção padrão)".into(),
        Reason::NoMatch => "nenhuma regra corresponde".into(),
        Reason::Differ => "estes links correspondem a regras diferentes".into(),
    },

    clean_up: "Limpar",
    undo: "Desfazer a limpeza",
    look: "Ver em detalhe",
    options: "Limpezas para este link",
    open_as_is: "Abrir como está",
    use_clipboard: "Usar a área de transferência",
    use_primary: "Usar o texto selecionado",
    back: "Voltar aos navegadores",

    rows_open: "1–9 / letra: abrir",
    rows_select: "1–9 / letra: selecionar",
    rows_tick: "1–9 ou Espaço: marcar",
    scroll: "Page Up/Down, Home/End: percorrer a lista",
    to_open: "abrir",
    to_cancel: "cancelar",
    to_go_back: "voltar",
    to_copy: "copiar link",
    to_copy_cleaned: "copiar link limpo",
    to_read_again: "ler de novo a área de transferência",
    to_show_link: "mostrar ou ocultar o link completo",
    // Brazilian keyboards have the English names on them.
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Shift",
        KeyName::Enter => "Enter",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Delete",
        KeyName::Backspace => "Backspace",
        KeyName::Left => "Esquerda",
        KeyName::Right => "Direita",
        KeyName::Up => "Acima",
        KeyName::Down => "Abaixo",
    },

    recommended: "Recomendado",
    fixed: "Limpo: ",
    cleaned: "Este é o link limpo, tal como será aberto.",
    as_received: "Este é o link tal como chegou.",
    scheme_added: "https:// foi acrescentado: falta no texto copiado.",
    has: |what| format!("Este link precisa de uma limpeza: {what}."),
    malformed: |what| format!("Atenção, este link está malformado: {what}."),
    not_opened: |key| match key {
        Some(k) => format!("Ainda não aberto: limpe o link ou pressione {k} para abrir como está."),
        None => "Ainda não aberto: limpe o link ou use o botão para abrir como está.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("Não aberto: precisa de https:// no início ({k})."),
        None => "Não aberto: precisa de https:// no início.".into(),
    },
    too_long: |size, most| format!("Atenção, é longo demais para abrir: {size} bytes, e o máximo é {most}."),
    can_shorten: "Depois de limpo, o link fica curto o bastante para abrir.",
    cannot_shorten: "Mesmo limpo, o link continua longo demais.",
    copy_instead: "Ainda é possível copiar o link para abrir de outra forma.",
    fix: |f| match f {
        Fix::Scheme => "Pôr https:// no início",
        Fix::EscapeBytes => "Escrever os caracteres corrompidos como %XX",
        Fix::ReplaceBytes => "Substituir os caracteres corrompidos por U+FFFD",
        Fix::Breaks => "Remover quebras de linha e tabulações",
        Fix::Controls => "Remover caracteres de controle",
        Fix::Invisible => "Remover caracteres invisíveis",
        Fix::Ends => "Remover espaços do início e do fim",
        Fix::Tracking => "Remover parâmetros de rastreamento",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "falta https:// no início".into(),
        Problem::BadBytes => count(
            n,
            "caractere corrompido (UTF-8 inválido)",
            "caracteres corrompidos (UTF-8 inválido)",
        ),
        Problem::Wrapped => count(
            n,
            "quebra de linha com espaços ao lado",
            "quebras de linha com espaços ao lado",
        ),
        Problem::Breaks => count(
            n,
            "quebra de linha ou tabulação",
            "quebras de linha ou tabulações",
        ),
        Problem::Controls => count(n, "caractere de controle", "caracteres de controle"),
        Problem::Invisible => count(n, "caractere invisível", "caracteres invisíveis"),
        Problem::Ends => format!("espaços ou algo parecido {places}"),
        Problem::Tracking => count(n, "parâmetro de rastreamento", "parâmetros de rastreamento"),
    },
    about: |p| match p {
        Problem::NoScheme => "Muitos programas omitem isso, mas sem https:// não é possível abrir o link.",
        Problem::BadBytes => {
            "Às vezes os navegadores põem no lugar U+FFFD, o sinal de “caractere desconhecido”, e o que havia ali se perde."
        }
        Problem::Wrapped => {
            "Isso acontece quando um link é quebrado em linhas com recuo. Os navegadores mantêm os espaços, e o resultado é outro endereço."
        }
        Problem::Breaks => "Os navegadores ignoram isso.",
        Problem::Controls => "Um link não deveria ter nenhum.",
        Problem::Invisible => "O link pode não ser o que parece.",
        Problem::Ends => "Os navegadores geralmente ignoram isso.",
        Problem::Tracking => "Assim o site sabe onde o link foi encontrado.",
    },
    within: |what, places| format!("{what}, {places}"),
    place: |p| match p {
        Place::Start => "no início",
        Place::End => "no fim",
        Place::Address => "no endereço",
        Place::Query => "na consulta (após “?”)",
        Place::Fragment => "no fragmento (após “#”)",
    },

    goes_to: |host| format!("Atenção: este link leva a {host}."),
    decoded: |name| format!("Decodificado, o nome com xn-- fica assim: “{name}”."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("“{name}” é só um nome de usuário, não o site."),
        Sign::UserName(None) => "O que vem antes do @ é uma senha, não o site.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => format!(
            "“{c}” ({u}) é uma letra cirílica entre outras que não são.",
            u = code(*c)
        ),
        Sign::Mixed(c, Some(Alphabet::Greek)) => format!(
            "“{c}” ({u}) é uma letra grega entre outras que não são.",
            u = code(*c)
        ),
        Sign::Mixed(c, None) => format!(
            "“{c}” ({u}) é de um alfabeto diferente do das letras ao redor.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("“{part}” só tem letras cirílicas que parecem latinas (a–z).")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("“{part}” só tem letras gregas que parecem latinas (a–z).")
        }
        Sign::Mark(c) => format!(
            "“{c}” ({u}) não é o sinal de pontuação que parece ser.",
            u = code(*c)
        ),
    },
    lift_cover: "Levantar a tampa de segurança",
    shut_cover: "Fechar a tampa de segurança",
    open_in: |browser| format!("Abrir em {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Não aberto: levante antes a tampa de segurança ({k})."),
        None => "Não aberto: levante antes a tampa de segurança com o botão.".into(),
    },
    cover_lifted: "A tampa de segurança está levantada. Nada foi aberto ainda.",
    to_lift: "levantar a tampa de segurança",
    to_shut: "fechar a tampa de segurança",

    clipboard: "Área de transferência",
    primary: "Texto selecionado",
    why: |w| match w {
        Why::Reading => "lendo…",
        Why::Unread => "clique nesta janela para ler o conteúdo",
        Why::Empty => "nada",
        Why::NotLink => "não é um link",
        Why::Secret => "marcado como secreto, por isso não foi lido",
        Why::NotText => "não é texto",
        Why::TooLong => "longo demais para abrir",
        Why::NoAnswer => "sem resposta do programa de origem",
        Why::Missing => "não existe neste ambiente gráfico",
    },
    nothing_here: "Aqui não há link, mas na outra origem há.",
    nothing_to_open: |key| match key {
        Some(k) => format!("Ainda não há nada para abrir. Copie um link, volte aqui e pressione {k}."),
        None => "Não há nada para abrir. Copie um link e inicie o programa de novo.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Não copiado: o ambiente gráfico recusou. Tente {k} de novo."),
        None => "Não copiado: o ambiente gráfico recusou.".into(),
    },
    already_copied: "Nada para copiar: esse link já está na área de transferência.",

    not_web_link: "Não é um link da web, por isso não será aberto.",
    ignored: "ignorado (não é um link da web): ",
    one_at_a_time: |tool| format!("{tool} aceita apenas um link por vez."),
    one_line_only: |tool| {
        format!(
            "{tool} não aceita links que contenham uma quebra de linha ou um caractere de controle, nem que comecem ou terminem com um espaço."
        )
    },
    could_not_start: |command, error| format!("Não foi possível iniciar {command}: {error}"),
    stopped: |browser, status| {
        format!("{browser} fechou logo depois de iniciar ({status}). Talvez nada tenha sido aberto.")
    },
    close: "Fechar",

    entry: Entry {
        handler_comment: "Escolher em qual perfil de navegador abrir um link",
        launcher: "Abrir link copiado",
        launcher_comment: "Escolher em qual perfil de navegador abrir o link copiado",
        keywords: "navegador;área de transferência;link;colar;url;",
        selected: "Abrir texto selecionado",
        edit_rules: "Editar regras",
    },
};
