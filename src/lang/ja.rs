//! Japanese.
//!
//! - **Level**: plain polite (です/ます) in sentences, as desktops and
//!   browsers do, and never humble or honorific. Buttons, keys and ticks are
//!   bare nouns or dictionary forms (コピー, 開く), not polite.
//! - **Kanji** for everyday words that people expect in it (開く, 選択,
//!   修正), and none beyond the common-use list. **Kana** for helper words,
//!   which look stiff in kanji: ください, できません, すべて, そのまま, ため.
//!   Computing words are the usual katakana (リンク, クリップボード), with
//!   a final ー (ブラウザー).
//! - Digits, Latin letters and brackets round a key are half width; sentences
//!   end in 。.

use super::{Entry, KeyName, Place, Text, Why, code};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static JA: Text = Text {
    code: "ja",
    letters: "、。「」あいうえおかがきぎくけげこさざしじすせそただちっつてでとどなにのはびほまみむめもやよらりるれ\
              わをんァアィイウェエカキギクグコサザシスセタチッテデトドバパピフブプペボムメャユラリルレロワンー\
              一上下不中了付以件伝似体作使修個元先全内切列別制前加動取受可右号合名含告問報場壊外多失字安定容密\
              対尾左常度式形後御必応性情戻所折択押指換改文方既明書替末正残法混済無用略異白目直省示秘移種空答終\
              編置能致行表要見視覧記詳読警貼起跡返追途通違選長閉開降限除集項頭題類",

    comma: "、",
    and: "、",
    or: "または",
    colon: ": ",
    stop: "。",

    title: "リンクを開くブラウザーの選択",
    no_link: "(リンクなし: ブラウザーだけを開きます)",
    no_browsers: "browser-pickerが対応しているブラウザーが見つかりません。",
    more: |n| format!("(ほか{n}件)"),
    warning: "警告: ",
    opening: |browser| format!("{browser}で開いています…"),
    reason: |r| match r {
        Reason::NoLink => "リンクが指定されていません".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("ルール{n}"),
        Reason::Rule { n, note } => format!("ルール{n}: {note}"),
        Reason::Fallback => "一致するルールがありません (既定の動作)".into(),
        Reason::NoMatch => "一致するルールがありません".into(),
        Reason::Differ => "リンクによって一致するルールが異なります".into(),
    },

    clean_up: "リンクを修正",
    undo: "修正を元に戻す",
    look: "詳しく見る",
    options: "このリンクの修正項目",
    open_as_is: "そのまま開く",
    use_clipboard: "クリップボードを使う",
    use_primary: "選択した文字列を使う",
    back: "ブラウザーの一覧に戻る",

    rows_open: "1–9 / 文字キー: 開く",
    rows_select: "1–9 / 文字キー: 選択",
    rows_tick: "1–9 / スペース: チェック",
    scroll: "Page Up/Down、Home/End: 一覧を移動",
    to_open: "開く",
    to_cancel: "キャンセル",
    to_go_back: "戻る",
    to_copy: "リンクをコピー",
    to_copy_cleaned: "修正したリンクをコピー",
    to_read_again: "クリップボードを読み直す",
    to_show_link: "リンク全体の表示を切り替え",
    // Japanese keyboards have the English names on them.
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

    recommended: "おすすめ",
    fixed: "修正済み: ",
    cleaned: "修正したリンクです。このリンクを開きます。",
    as_received: "受け取ったままのリンクです。",
    scheme_added: "コピーした文字列にhttps://がないため、追加しました。",
    has: |what| format!("このリンクには問題があります: {what}。"),
    malformed: |what| format!("警告: このリンクは正しい形式ではありません: {what}。"),
    not_opened: |key| match key {
        Some(k) => format!("まだ開いていません。リンクを修正するか、{k}を押してそのまま開いてください。"),
        None => "まだ開いていません。リンクを修正するか、ボタンを押してそのまま開いてください。".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("開けません。先頭にhttps://が必要です ({k})。"),
        None => "開けません。先頭にhttps://が必要です。".into(),
    },
    too_long: |size, most| format!("警告: 長すぎるため、開けません: {size}バイト (上限は{most}バイト)。"),
    can_shorten: "修正すると、開ける長さになります。",
    cannot_shorten: "修正しても長すぎます。",
    copy_instead: "リンクをコピーして、別の方法で開くことはできます。",
    fix: |f| match f {
        Fix::Scheme => "先頭にhttps://を付ける",
        Fix::EscapeBytes => "壊れた文字を%XXの形で書く",
        Fix::ReplaceBytes => "壊れた文字をU+FFFDに置き換える",
        Fix::Breaks => "改行とタブを取り除く",
        Fix::Controls => "制御文字を取り除く",
        Fix::Invisible => "見えない文字を取り除く",
        Fix::Ends => "前後の空白を取り除く",
        Fix::Tracking => "追跡用パラメーターを取り除く",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "先頭にhttps://がない".into(),
        Problem::BadBytes => format!("壊れた文字が{n}個 (不正なUTF-8)"),
        Problem::Wrapped => format!("前後に空白のある改行が{n}か所"),
        Problem::Breaks => format!("途中の改行またはタブが{n}か所"),
        Problem::Controls => format!("制御文字が{n}個"),
        Problem::Invisible => format!("見えない文字が{n}個"),
        Problem::Ends => format!("{places}に空白など"),
        Problem::Tracking => format!("追跡用パラメーターが{n}個"),
    },
    about: |p| match p {
        Problem::NoScheme => "省略するプログラムも多いのですが、これがないとリンクを開けません。",
        Problem::BadBytes => {
            "ブラウザーがU+FFFD (「不明な文字」の記号) に置き換えることがあり、その場合は元の内容が失われます。"
        }
        Problem::Wrapped => {
            "リンクが折り返されて字下げされるとこうなります。ブラウザーは空白を残すため、別のアドレスになります。"
        }
        Problem::Breaks => "ブラウザーはこれを無視します。",
        Problem::Controls => "通常、リンクには含まれません。",
        Problem::Invisible => "見た目とは違うリンクかもしれません。",
        Problem::Ends => "ほとんどのブラウザーはこれを無視します。",
        Problem::Tracking => "リンクをどこで見つけたかがサイトに伝わります。",
    },
    within: |what, places| format!("{what} ({places})"),
    place: |p| match p {
        Place::Start => "先頭",
        Place::End => "末尾",
        Place::Address => "アドレス",
        Place::Query => "「?」以降のクエリ",
        Place::Fragment => "「#」以降のフラグメント",
    },

    goes_to: |host| format!("警告: このリンクの行き先は{host}です。"),
    decoded: |name| format!("xn--の付いた名前は、デコードすると「{name}」のように見えます。"),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("「{name}」はただのユーザー名で、サイトの名前ではありません。"),
        Sign::UserName(None) => "@の前にあるのはパスワードで、サイトの名前ではありません。".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => format!(
            "「{c}」({u}) は、キリル文字以外の文字に混ざったキリル文字です。",
            u = code(*c)
        ),
        Sign::Mixed(c, Some(Alphabet::Greek)) => format!(
            "「{c}」({u}) は、ギリシャ文字以外の文字に混ざったギリシャ文字です。",
            u = code(*c)
        ),
        Sign::Mixed(c, None) => format!(
            "「{c}」({u}) は、前後の文字とは別の種類の文字です。",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("「{part}」は、ラテン文字 (a–z) に似たキリル文字だけでできています。")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("「{part}」は、ラテン文字 (a–z) に似たギリシャ文字だけでできています。")
        }
        Sign::Mark(c) => format!("「{c}」({u}) は、見かけとは違う記号です。", u = code(*c)),
    },
    lift_cover: "安全カバーを開ける",
    shut_cover: "安全カバーを閉じる",
    open_in: |browser| format!("{browser}で開く"),
    cover_shut: |key| match key {
        Some(k) => format!("開いていません。先に安全カバーを開けてください ({k})。"),
        None => "開いていません。先にボタンで安全カバーを開けてください。".into(),
    },
    cover_lifted: "安全カバーが開いています。リンクはまだ開いていません。",
    to_lift: "安全カバーを開ける",
    to_shut: "安全カバーを閉じる",

    clipboard: "クリップボード",
    primary: "選択した文字列",
    why: |w| match w {
        Why::Reading => "読み取り中…",
        Why::Unread => "読み取るにはこのウィンドウをクリックしてください",
        Why::Empty => "空",
        Why::NotLink => "リンクではありません",
        Why::Secret => "秘密の情報とされているため、読み取っていません",
        Why::NotText => "文字列ではありません",
        Why::TooLong => "長すぎるため、開けません",
        Why::NoAnswer => "コピー元のプログラムから応答がありません",
        Why::Missing => "このデスクトップにはありません",
    },
    nothing_here: "こちらにリンクはありませんが、もう一方にはあります。",
    nothing_to_open: |key| match key {
        Some(k) => {
            format!("開くリンクがまだありません。リンクをコピーしてからここに戻り、{k}を押してください。")
        }
        None => "開くリンクがありません。リンクをコピーしてから、もう一度起動してください。".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("コピーできませんでした。もう一度{k}を押してください。"),
        None => "コピーできませんでした。".into(),
    },
    already_copied: "このリンクはすでにクリップボードにあります。",

    not_web_link: "Webのリンクではないため、開きません。",
    ignored: "無視しました (Webのリンクではありません): ",
    one_at_a_time: |tool| format!("{tool}が一度に受け取れるリンクは1つだけです。"),
    one_line_only: |tool| {
        format!("{tool}は、改行や制御文字を含むリンク、または先頭や末尾に空白があるリンクを受け取れません。")
    },
    could_not_start: |command, error| format!("{command}を起動できませんでした: {error}"),
    stopped: |browser, status| {
        format!("{browser}が起動直後に終了しました ({status})。開けていない可能性があります。")
    },
    close: "閉じる",

    entry: Entry {
        handler_comment: "リンクを開くブラウザーのプロファイルを選びます",
        launcher: "コピーしたリンクを開く",
        launcher_comment: "コピーしたリンクを開くブラウザーのプロファイルを選びます",
        keywords: "ブラウザー;クリップボード;リンク;貼り付け;url;",
        selected: "選択した文字列を開く",
        edit_rules: "ルールを編集",
    },
};
