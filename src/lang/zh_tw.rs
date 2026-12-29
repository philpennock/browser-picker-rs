//! Chinese, in traditional characters and with the words used in Taiwan
//! (連結, 剪貼簿, 位元組). `lang::find` gives it to Hong Kong and Macau, too.
//!
//! The same style as in `zh_cn.rs`: no 您 or 你, bare verbs on buttons and
//! keys, full-width punctuation except for brackets and the `/` between keys,
//! and a space between Chinese and Latin letters or digits.

use super::{Entry, KeyName, Place, Text, Why, code};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static ZH_TW: Text = Text {
    code: "zh_TW",
    letters: "、。「」一丁上下不並中之也了些仍他代以任似但位何使來供依保個們僅元先內全共其再別到制則前剪加動勾即\
              原參取另只可右合同名向含告和哪問啟單器回因在址境壞多失始字它安完定容密實寫將尚就尾屬左已希帶常度\
              建式形後得復必忽情應成或打找折拉拒指按捲排接控提換援損擇支收改效整數文新方於是時會有未本束查格桌標\
              樣機檔檢次正此段母求沒況法消混清源瀏為無然爾片理環生用由留略發白的省看知確碼示移程種稱空窗站符簿\
              細組結絕網編縮者能臘與蓋藉藏處號行表被裡製複西要見規視覽解訊設許詢該詳請識警議讀變貼資起蹤輯返追\
              這通連過選遺還那部里重鈕鍵長閉開闔關限除際隨隱需非面頁項須預頭題類顯點，：",

    comma: "、",
    and: "、",
    or: " 或 ",
    colon: "：",
    stop: "。",

    title: "選擇用來開啟連結的瀏覽器",
    no_link: "(沒有連結：僅開啟瀏覽器)",
    no_browsers: "找不到 browser-picker 支援的任何瀏覽器。",
    more: |n| format!("(另有 {n} 個)"),
    warning: "警告：",
    opening: |browser| format!("正在用 {browser} 開啟…"),
    reason: |r| match r {
        Reason::NoLink => "未提供連結".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("規則 {n}"),
        Reason::Rule { n, note } => format!("規則 {n}：{note}"),
        Reason::Fallback => "沒有符合的規則 (預設選項)".into(),
        Reason::NoMatch => "沒有符合的規則".into(),
        Reason::Differ => "這些連結符合不同的規則".into(),
    },

    clean_up: "清理連結",
    undo: "復原清理",
    look: "檢視詳細資訊",
    options: "此連結的清理選項",
    open_as_is: "依原樣開啟",
    use_clipboard: "改用剪貼簿",
    use_primary: "改用選取的文字",
    back: "返回瀏覽器清單",

    rows_open: "1–9 / 字母：開啟",
    rows_select: "1–9 / 字母：選取",
    rows_tick: "1–9 或空白鍵：勾選",
    scroll: "Page Up/Down、Home/End：捲動清單",
    to_open: "開啟",
    to_cancel: "取消",
    to_go_back: "返回",
    to_copy: "複製連結",
    to_copy_cleaned: "複製清理後的連結",
    to_read_again: "重新讀取剪貼簿",
    to_show_link: "顯示或隱藏完整連結",
    // Keyboards in Taiwan have the English names on them.
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Shift",
        KeyName::Enter => "Enter",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Delete",
        KeyName::Backspace => "Backspace",
        KeyName::Left => "左",
        KeyName::Right => "右",
        KeyName::Up => "上",
        KeyName::Down => "下",
    },

    recommended: "建議",
    fixed: "已清理：",
    cleaned: "這是清理後的連結，將依此開啟。",
    as_received: "這是收到的原始連結。",
    scheme_added: "已加上 https://，因為複製的文字中沒有。",
    has: |what| format!("此連結有以下問題：{what}。"),
    malformed: |what| format!("警告：此連結的格式不正確：{what}。"),
    not_opened: |key| match key {
        Some(k) => format!("尚未開啟：請清理連結，或按 {k} 依原樣開啟。"),
        None => "尚未開啟：請清理連結，或使用按鈕依原樣開啟。".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("未開啟：連結開頭必須有 https:// ({k})。"),
        None => "未開啟：連結開頭必須有 https://。".into(),
    },
    too_long: |size, most| format!("警告：內容過長，無法開啟：共 {size} 位元組，上限為 {most} 位元組。"),
    can_shorten: "清理後，連結的長度就可以開啟了。",
    cannot_shorten: "即使清理，連結仍然過長。",
    copy_instead: "仍可複製連結，再用其他方式開啟。",
    fix: |f| match f {
        Fix::Scheme => "在開頭加上 https://",
        Fix::EscapeBytes => "將損壞的字元寫成 %XX",
        Fix::ReplaceBytes => "將損壞的字元取代為 U+FFFD",
        Fix::Breaks => "移除換行和定位字元",
        Fix::Controls => "移除控制字元",
        Fix::Invisible => "移除看不見的字元",
        Fix::Ends => "移除頭尾的空格",
        Fix::Tracking => "移除追蹤參數",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "開頭沒有 https://".into(),
        Problem::BadBytes => format!("{n} 個損壞的字元 (無效的 UTF-8)"),
        Problem::Wrapped => format!("{n} 處帶有空格的換行"),
        Problem::Breaks => format!("{n} 個換行或定位字元"),
        Problem::Controls => format!("{n} 個控制字元"),
        Problem::Invisible => format!("{n} 個看不見的字元"),
        Problem::Ends => format!("{places}有空格或類似字元"),
        Problem::Tracking => format!("{n} 個追蹤參數"),
    },
    about: |p| match p {
        Problem::NoScheme => "許多程式會省略它，但沒有它就無法開啟連結。",
        Problem::BadBytes => "瀏覽器可能會將其取代為 U+FFFD (「未知字元」符號)，原本的內容會因此遺失。",
        Problem::Wrapped => "連結被折行並縮排時會發生這種情況。瀏覽器會保留空格，使其變成另一個網址。",
        Problem::Breaks => "瀏覽器會忽略它們。",
        Problem::Controls => "連結中不應含有控制字元。",
        Problem::Invisible => "連結可能與看起來的不一樣。",
        Problem::Ends => "瀏覽器通常會忽略它們。",
        Problem::Tracking => "網站可以藉此得知連結是在哪裡找到的。",
    },
    within: |what, places| format!("{what}，位於{places}"),
    place: |p| match p {
        Place::Start => "開頭",
        Place::End => "結尾",
        Place::Address => "位址",
        Place::Query => "查詢參數 (「?」之後)",
        Place::Fragment => "片段識別碼 (「#」之後)",
    },

    goes_to: |host| format!("警告：此連結實際指向 {host}。"),
    decoded: |name| format!("帶 xn-- 的名稱解碼後看起來是「{name}」。"),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("「{name}」只是使用者名稱，不是網站。"),
        Sign::UserName(None) => "@ 前面的是密碼，不是網站。".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => {
            format!("「{c}」({u}) 是混在非西里爾字母中的西里爾字母。", u = code(*c))
        }
        Sign::Mixed(c, Some(Alphabet::Greek)) => {
            format!("「{c}」({u}) 是混在非希臘字母中的希臘字母。", u = code(*c))
        }
        Sign::Mixed(c, None) => format!("「{c}」({u}) 與前後的字母不屬於同一種字母表。", u = code(*c)),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("「{part}」全部由形似拉丁字母 (a–z) 的西里爾字母組成。")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("「{part}」全部由形似拉丁字母 (a–z) 的希臘字母組成。")
        }
        Sign::Mark(c) => format!("「{c}」({u}) 並不是它看起來的那個標點符號。", u = code(*c)),
    },
    lift_cover: "打開安全蓋",
    shut_cover: "闔上安全蓋",
    open_in: |browser| format!("用 {browser} 開啟"),
    cover_shut: |key| match key {
        Some(k) => format!("尚未開啟：請先打開安全蓋 ({k})。"),
        None => "尚未開啟：請先用按鈕打開安全蓋。".into(),
    },
    cover_lifted: "安全蓋已打開。連結尚未開啟。",
    to_lift: "打開安全蓋",
    to_shut: "闔上安全蓋",

    clipboard: "剪貼簿",
    primary: "選取的文字",
    why: |w| match w {
        Why::Reading => "正在讀取…",
        Why::Unread => "請點一下此視窗以讀取",
        Why::Empty => "空白",
        Why::NotLink => "不是連結",
        Why::Secret => "已標示為機密，因此未讀取",
        Why::NotText => "不是文字",
        Why::TooLong => "過長，無法開啟",
        Why::NoAnswer => "來源程式沒有回應",
        Why::Missing => "此桌面環境不提供",
    },
    nothing_here: "這裡沒有連結，但另一處有。",
    nothing_to_open: |key| match key {
        Some(k) => format!("還沒有可開啟的連結。請複製一個連結，回到這裡再按 {k}。"),
        None => "沒有可開啟的連結。請複製一個連結，然後重新啟動本程式。".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("未能複製：桌面環境拒絕了要求。請再按一次 {k}。"),
        None => "未能複製：桌面環境拒絕了要求。".into(),
    },
    already_copied: "不需要複製：該連結已在剪貼簿中。",

    not_web_link: "這不是網頁連結，因此不會開啟。",
    ignored: "已忽略 (不是網頁連結)：",
    one_at_a_time: |tool| format!("{tool} 一次只能接收一個連結。"),
    one_line_only: |tool| {
        format!("{tool} 無法接收含有換行符號或控制字元的連結，也無法接收開頭或結尾有空格的連結。")
    },
    could_not_start: |command, error| format!("無法啟動 {command}：{error}"),
    stopped: |browser, status| format!("{browser} 啟動後隨即結束 ({status})，連結可能沒有開啟。"),
    close: "關閉",

    entry: Entry {
        handler_comment: "選擇用哪個瀏覽器設定檔開啟連結",
        launcher: "開啟複製的連結",
        launcher_comment: "選擇用哪個瀏覽器設定檔開啟複製的連結",
        keywords: "瀏覽器;剪貼簿;連結;貼上;url;",
        selected: "開啟選取的文字",
        edit_rules: "編輯規則",
    },
};
