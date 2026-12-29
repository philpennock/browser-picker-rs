//! Ukrainian. Buttons and keys are infinitives; sentences use the polite
//! imperative without "ви" ("скопіюйте", "натисніть").

use super::{Entry, KeyName, Place, Text, Why, code, count_in_three as count};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static UK: Text = Text {
    code: "uk",
    letters: "",

    comma: ", ",
    and: " і ",
    or: " або ",
    colon: ": ",
    stop: ". ",

    title: "Відкрити посилання у…",
    no_link: "(посилання немає: просто відкрити браузер)",
    no_browsers: "Не знайдено жодного з браузерів, відомих browser-picker.",
    more: |n| format!("(і ще {n})"),
    warning: "Увага: ",
    opening: |browser| format!("Відкривається у {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "посилання не вказано".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("правило {n}"),
        Reason::Rule { n, note } => format!("правило {n}: {note}"),
        Reason::Fallback => "відповідного правила немає (типовий вибір)".into(),
        Reason::NoMatch => "відповідного правила немає".into(),
        Reason::Differ => "цим посиланням відповідають різні правила".into(),
    },

    clean_up: "Очистити",
    undo: "Скасувати очищення",
    look: "Докладніше",
    options: "Варіанти очищення цього посилання",
    open_as_is: "Відкрити як є",
    use_clipboard: "Узяти з буфера обміну",
    use_primary: "Узяти виділений текст",
    back: "Назад до браузерів",

    rows_open: "1–9 / літера: відкрити",
    rows_select: "1–9 / літера: вибрати",
    rows_tick: "1–9 або пробіл: позначити",
    scroll: "Page Up/Down, Home/End: гортати список",
    to_open: "відкрити",
    to_cancel: "скасувати",
    to_go_back: "назад",
    to_copy: "копіювати посилання",
    to_copy_cleaned: "копіювати очищене посилання",
    to_read_again: "прочитати буфер обміну знову",
    to_show_link: "показати або сховати посилання повністю",
    // Ukrainian keyboards have the English names on them.
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Shift",
        KeyName::Enter => "Enter",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Delete",
        KeyName::Backspace => "Backspace",
        KeyName::Left => "Ліворуч",
        KeyName::Right => "Праворуч",
        KeyName::Up => "Вгору",
        KeyName::Down => "Вниз",
    },

    recommended: "Рекомендовано",
    fixed: "Виправлено: ",
    cleaned: "Це очищене посилання, саме так воно й відкриється.",
    as_received: "Це посилання в тому вигляді, у якому його отримано.",
    scheme_added: "Додано https://: у скопійованому тексті його немає.",
    has: |what| format!("Це посилання варто очистити: {what}."),
    malformed: |what| format!("Увага, посилання записано неправильно: {what}."),
    not_opened: |key| match key {
        Some(k) => format!("Ще не відкрито: очистьте посилання або натисніть {k}, щоб відкрити його як є."),
        None => "Ще не відкрито: очистьте посилання або відкрийте його як є за допомогою кнопки.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("Не відкрито: на початку потрібно https:// ({k})."),
        None => "Не відкрито: на початку потрібно https://.".into(),
    },
    too_long: |size, most| {
        format!("Увага, задовго, щоб відкрити. Розмір у байтах: {size}, найбільше можна: {most}.")
    },
    can_shorten: "Після очищення посилання стане достатньо коротким, щоб його відкрити.",
    cannot_shorten: "Навіть після очищення посилання залишиться задовгим.",
    copy_instead: "Його все одно можна скопіювати, щоб відкрити в інший спосіб.",
    fix: |f| match f {
        Fix::Scheme => "Додати https:// на початок",
        Fix::EscapeBytes => "Записати пошкоджені символи як %XX",
        Fix::ReplaceBytes => "Замінити пошкоджені символи на U+FFFD",
        Fix::Breaks => "Вилучити розриви рядків і табуляції",
        Fix::Controls => "Вилучити керівні символи",
        Fix::Invisible => "Вилучити невидимі символи",
        Fix::Ends => "Вилучити пробіли з країв",
        Fix::Tracking => "Вилучити мітки відстеження",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "немає https:// на початку".into(),
        Problem::BadBytes => count(
            n,
            "пошкоджений символ (неприпустимий UTF-8)",
            "пошкоджені символи (неприпустимий UTF-8)",
            "пошкоджених символів (неприпустимий UTF-8)",
        ),
        Problem::Wrapped => count(
            n,
            "розрив рядка з пробілами поруч",
            "розриви рядка з пробілами поруч",
            "розривів рядка з пробілами поруч",
        ),
        Problem::Breaks => count(
            n,
            "розрив рядка або табуляція",
            "розриви рядка або табуляції",
            "розривів рядка або табуляцій",
        ),
        Problem::Controls => count(n, "керівний символ", "керівні символи", "керівних символів"),
        Problem::Invisible => count(n, "невидимий символ", "невидимі символи", "невидимих символів"),
        Problem::Ends => format!("пробіли чи щось подібне {places}"),
        Problem::Tracking => count(n, "мітка відстеження", "мітки відстеження", "міток відстеження"),
    },
    about: |p| match p {
        Problem::NoScheme => "Багато програм його пропускають, але без нього посилання не відкрити.",
        Problem::BadBytes => {
            "Браузери можуть підставити U+FFFD, знак «невідомий символ», і те, що там було, буде втрачено."
        }
        Problem::Wrapped => {
            "Так буває, коли посилання розбивають на рядки з відступом. Браузери зберігають пробіли, і виходить інша адреса."
        }
        Problem::Breaks => "Браузери це пропускають.",
        Problem::Controls => "У посиланнях їх бути не повинно.",
        Problem::Invisible => "Можливо, посилання не таке, яким здається.",
        Problem::Ends => "Зазвичай браузери це пропускають.",
        Problem::Tracking => "Так сайт дізнається, де знайдено посилання.",
    },
    within: |what, places| format!("{what}, {places}"),
    place: |p| match p {
        Place::Start => "на початку",
        Place::End => "у кінці",
        Place::Address => "в адресі",
        Place::Query => "у запиті (після «?»)",
        Place::Fragment => "у фрагменті (після «#»)",
    },

    goes_to: |host| format!("Увага: це посилання веде на {host}."),
    decoded: |name| format!("Після розкодування ім'я з xn-- виглядає так: «{name}»."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("«{name}» — це лише ім'я користувача, а не сайт."),
        Sign::UserName(None) => "Перед @ стоїть пароль, а не сайт.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => {
            format!("«{c}» ({u}) — літера кирилиці серед некириличних.", u = code(*c))
        }
        Sign::Mixed(c, Some(Alphabet::Greek)) => {
            format!("«{c}» ({u}) — грецька літера серед негрецьких.", u = code(*c))
        }
        Sign::Mixed(c, None) => format!("«{c}» ({u}) — літера не з тієї абетки, що сусідні.", u = code(*c)),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("«{part}» складається лише з літер кирилиці, схожих на латинські (a–z).")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("«{part}» складається лише з грецьких літер, схожих на латинські (a–z).")
        }
        Sign::Mark(c) => format!(
            "«{c}» ({u}) — не той розділовий знак, на який схожий.",
            u = code(*c)
        ),
    },
    lift_cover: "Підняти захисну кришку",
    shut_cover: "Закрити захисну кришку",
    open_in: |browser| format!("Відкрити у {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Не відкрито: спочатку підніміть захисну кришку ({k})."),
        None => "Не відкрито: спочатку підніміть захисну кришку за допомогою кнопки.".into(),
    },
    cover_lifted: "Захисну кришку піднято. Посилання ще не відкрито.",
    to_lift: "підняти захисну кришку",
    to_shut: "закрити захисну кришку",

    clipboard: "Буфер обміну",
    primary: "Виділений текст",
    why: |w| match w {
        Why::Reading => "читання…",
        Why::Unread => "клацніть на цьому вікні, щоб прочитати",
        Why::Empty => "порожньо",
        Why::NotLink => "не посилання",
        Why::Secret => "позначено як таємне, тому не прочитано",
        Why::NotText => "не текст",
        Why::TooLong => "задовге, щоб відкрити",
        Why::NoAnswer => "програма, звідки це взято, не відповідає",
        Why::Missing => "немає в цьому середовищі",
    },
    nothing_here: "Тут посилання немає, але воно є в іншому джерелі.",
    nothing_to_open: |key| match key {
        Some(k) => {
            format!("Поки що нічого відкривати. Скопіюйте посилання, поверніться сюди й натисніть {k}.")
        }
        None => "Нічого відкривати. Скопіюйте посилання та запустіть програму знову.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Не скопійовано: стільниця відмовила. Натисніть {k} ще раз."),
        None => "Не скопійовано: стільниця відмовила.".into(),
    },
    already_copied: "Копіювати нічого: це посилання вже в буфері обміну.",

    not_web_link: "Це не вебпосилання, тому його не буде відкрито.",
    ignored: "пропущено (не вебпосилання): ",
    one_at_a_time: |tool| format!("{tool} приймає лише одне посилання за раз."),
    one_line_only: |tool| {
        format!(
            "{tool} не приймає посилання, у яких є розрив рядка чи керівний символ або пробіл на початку чи в кінці."
        )
    },
    could_not_start: |command, error| format!("Не вдалося запустити {command}: {error}"),
    stopped: |browser, status| {
        format!(
            "Робота {browser} завершилася одразу після запуску ({status}). Можливо, нічого не відкрилося."
        )
    },
    close: "Закрити",

    entry: Entry {
        handler_comment: "Вибрати, у якому профілі браузера відкрити посилання",
        launcher: "Відкрити скопійоване посилання",
        launcher_comment: "Вибрати, у якому профілі браузера відкрити скопійоване посилання",
        keywords: "браузер;буфер обміну;посилання;вставити;url;",
        selected: "Відкрити виділений текст",
        edit_rules: "Змінити правила",
    },
};
