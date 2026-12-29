//! Russian. Buttons and keys are infinitives; sentences use the polite
//! imperative without "вы" ("скопируйте", "нажмите").

use super::{Entry, KeyName, Place, Text, Why, code, count_in_three as count};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static RU: Text = Text {
    code: "ru",
    letters: "",

    comma: ", ",
    and: " и ",
    or: " или ",
    colon: ": ",
    stop: ". ",

    title: "Открыть ссылку в…",
    no_link: "(ссылки нет: просто открыть браузер)",
    no_browsers: "Не найден ни один из браузеров, известных browser-picker.",
    more: |n| format!("(и ещё {n})"),
    warning: "Внимание: ",
    opening: |browser| format!("Открывается в {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "ссылка не указана".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("правило {n}"),
        Reason::Rule { n, note } => format!("правило {n}: {note}"),
        Reason::Fallback => "подходящего правила нет (выбор по умолчанию)".into(),
        Reason::NoMatch => "подходящего правила нет".into(),
        Reason::Differ => "этим ссылкам соответствуют разные правила".into(),
    },

    clean_up: "Очистить",
    undo: "Отменить очистку",
    look: "Подробнее",
    options: "Варианты очистки этой ссылки",
    open_as_is: "Открыть как есть",
    use_clipboard: "Взять из буфера обмена",
    use_primary: "Взять выделенный текст",
    back: "Назад к браузерам",

    rows_open: "1–9 / буква: открыть",
    rows_select: "1–9 / буква: выбрать",
    rows_tick: "1–9 или пробел: отметить",
    scroll: "Page Up/Down, Home/End: прокрутить список",
    to_open: "открыть",
    to_cancel: "отмена",
    to_go_back: "назад",
    to_copy: "копировать ссылку",
    to_copy_cleaned: "копировать очищенную ссылку",
    to_read_again: "прочитать буфер обмена заново",
    to_show_link: "показать или скрыть ссылку целиком",
    // Russian keyboards have the English names on them.
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Shift",
        KeyName::Enter => "Enter",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Delete",
        KeyName::Backspace => "Backspace",
        KeyName::Left => "Влево",
        KeyName::Right => "Вправо",
        KeyName::Up => "Вверх",
        KeyName::Down => "Вниз",
    },

    recommended: "Рекомендуется",
    fixed: "Исправлено: ",
    cleaned: "Это очищенная ссылка, в таком виде она и откроется.",
    as_received: "Это ссылка в том виде, в каком она получена.",
    scheme_added: "Добавлено https://: в скопированном тексте его нет.",
    has: |what| format!("Эту ссылку стоит очистить: {what}."),
    malformed: |what| format!("Внимание, ссылка записана неправильно: {what}."),
    not_opened: |key| match key {
        Some(k) => format!("Ещё не открыто: очистите ссылку или нажмите {k}, чтобы открыть её как есть."),
        None => "Ещё не открыто: очистите ссылку или откройте её как есть с помощью кнопки.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("Не открыто: в начале нужно https:// ({k})."),
        None => "Не открыто: в начале нужно https://.".into(),
    },
    too_long: |size, most| {
        format!("Внимание, слишком длинно, чтобы открыть. Размер в байтах: {size}, предел: {most}.")
    },
    can_shorten: "После очистки ссылка станет достаточно короткой, чтобы её открыть.",
    cannot_shorten: "Даже после очистки ссылка останется слишком длинной.",
    copy_instead: "Её всё же можно скопировать, чтобы открыть другим способом.",
    fix: |f| match f {
        Fix::Scheme => "Добавить https:// в начало",
        Fix::EscapeBytes => "Записать повреждённые символы как %XX",
        Fix::ReplaceBytes => "Заменить повреждённые символы на U+FFFD",
        Fix::Breaks => "Удалить переводы строк и табуляции",
        Fix::Controls => "Удалить управляющие символы",
        Fix::Invisible => "Удалить невидимые символы",
        Fix::Ends => "Удалить пробелы по краям",
        Fix::Tracking => "Удалить метки отслеживания",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "нет https:// в начале".into(),
        Problem::BadBytes => count(
            n,
            "повреждённый символ (недопустимый UTF-8)",
            "повреждённых символа (недопустимый UTF-8)",
            "повреждённых символов (недопустимый UTF-8)",
        ),
        Problem::Wrapped => count(
            n,
            "перевод строки с пробелами рядом",
            "перевода строки с пробелами рядом",
            "переводов строки с пробелами рядом",
        ),
        Problem::Breaks => count(
            n,
            "перевод строки или табуляция",
            "перевода строки или табуляции",
            "переводов строки или табуляций",
        ),
        Problem::Controls => count(
            n,
            "управляющий символ",
            "управляющих символа",
            "управляющих символов",
        ),
        Problem::Invisible => count(n, "невидимый символ", "невидимых символа", "невидимых символов"),
        Problem::Ends => format!("пробелы или что-то подобное {places}"),
        Problem::Tracking => count(
            n,
            "метка отслеживания",
            "метки отслеживания",
            "меток отслеживания",
        ),
    },
    about: |p| match p {
        Problem::NoScheme => "Многие программы его опускают, но без него ссылку не открыть.",
        Problem::BadBytes => {
            "Браузеры могут подставить U+FFFD, знак «неизвестный символ», и то, что там было, потеряется."
        }
        Problem::Wrapped => {
            "Так бывает, когда ссылку разбивают на строки с отступом. Браузеры сохраняют пробелы, и получается другой адрес."
        }
        Problem::Breaks => "Браузеры это пропускают.",
        Problem::Controls => "В ссылках их быть не должно.",
        Problem::Invisible => "Возможно, ссылка не такая, какой кажется.",
        Problem::Ends => "Обычно браузеры это пропускают.",
        Problem::Tracking => "Так сайт узнаёт, где была найдена ссылка.",
    },
    within: |what, places| format!("{what}, {places}"),
    place: |p| match p {
        Place::Start => "в начале",
        Place::End => "в конце",
        Place::Address => "в адресе",
        Place::Query => "в запросе (после «?»)",
        Place::Fragment => "во фрагменте (после «#»)",
    },

    goes_to: |host| format!("Внимание: эта ссылка ведёт на {host}."),
    decoded: |name| format!("В раскодированном виде имя с xn-- выглядит так: «{name}»."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("«{name}» — это только имя пользователя, а не сайт."),
        Sign::UserName(None) => "Перед @ стоит пароль, а не сайт.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => {
            format!(
                "«{c}» ({u}) — буква кириллицы среди некириллических.",
                u = code(*c)
            )
        }
        Sign::Mixed(c, Some(Alphabet::Greek)) => {
            format!("«{c}» ({u}) — греческая буква среди негреческих.", u = code(*c))
        }
        Sign::Mixed(c, None) => format!(
            "«{c}» ({u}) — буква не из того алфавита, что соседние.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("«{part}» состоит только из букв кириллицы, похожих на латинские (a–z).")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("«{part}» состоит только из греческих букв, похожих на латинские (a–z).")
        }
        Sign::Mark(c) => format!(
            "«{c}» ({u}) — не тот знак препинания, на который похож.",
            u = code(*c)
        ),
    },
    lift_cover: "Поднять защитную крышку",
    shut_cover: "Закрыть защитную крышку",
    open_in: |browser| format!("Открыть в {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Не открыто: сначала поднимите защитную крышку ({k})."),
        None => "Не открыто: сначала поднимите защитную крышку с помощью кнопки.".into(),
    },
    cover_lifted: "Защитная крышка поднята. Ссылка ещё не открыта.",
    to_lift: "поднять защитную крышку",
    to_shut: "закрыть защитную крышку",

    clipboard: "Буфер обмена",
    primary: "Выделенный текст",
    why: |w| match w {
        Why::Reading => "чтение…",
        Why::Unread => "щёлкните по этому окну, чтобы прочитать",
        Why::Empty => "пусто",
        Why::NotLink => "не ссылка",
        Why::Secret => "помечено как секретное, поэтому не прочитано",
        Why::NotText => "не текст",
        Why::TooLong => "слишком длинно, чтобы открыть",
        Why::NoAnswer => "нет ответа от исходной программы",
        Why::Missing => "нет в этой среде рабочего стола",
    },
    nothing_here: "Здесь ссылки нет, но она есть в другом источнике.",
    nothing_to_open: |key| match key {
        Some(k) => format!("Пока нечего открывать. Скопируйте ссылку, вернитесь сюда и нажмите {k}."),
        None => "Нечего открывать. Скопируйте ссылку и запустите программу снова.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Не скопировано: рабочий стол отказал. Нажмите {k} ещё раз."),
        None => "Не скопировано: рабочий стол отказал.".into(),
    },
    already_copied: "Копировать нечего: эта ссылка уже в буфере обмена.",

    not_web_link: "Это не веб-ссылка, поэтому она не будет открыта.",
    ignored: "пропущено (не веб-ссылка): ",
    one_at_a_time: |tool| format!("{tool} принимает только одну ссылку за раз."),
    one_line_only: |tool| {
        format!(
            "{tool} не принимает ссылки, в которых есть разрыв строки или управляющий символ либо пробел в начале или в конце."
        )
    },
    could_not_start: |command, error| format!("Не удалось запустить {command}: {error}"),
    stopped: |browser, status| {
        format!("Работа {browser} завершилась сразу после запуска ({status}). Возможно, ничего не открылось.")
    },
    close: "Закрыть",

    entry: Entry {
        handler_comment: "Выбрать, в каком профиле браузера открыть ссылку",
        launcher: "Открыть скопированную ссылку",
        launcher_comment: "Выбрать, в каком профиле браузера открыть скопированную ссылку",
        keywords: "браузер;буфер обмена;ссылка;вставить;url;",
        selected: "Открыть выделенный текст",
        edit_rules: "Изменить правила",
    },
};
