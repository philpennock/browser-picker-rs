//! Chinese, in simplified characters as in mainland China and Singapore.
//! `zh_tw.rs` has traditional ones.
//!
//! - No 您 or 你, and 请 only where something has to be done. Buttons and
//!   keys are bare verbs (打开, 复制链接).
//! - Punctuation is full width (，。：), except the brackets round a key or a
//!   note and the `/` between keys. A space goes between Chinese and Latin
//!   letters or digits, as GNOME and KDE have it.

use super::{Entry, KeyName, Place, Text, Why, code};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static ZH_CN: Text = Text {
    code: "zh_CN",
    letters: "、。一丁上下不与丢个中为之也了于些仅仍他以们件任会似但位何使供保借先全共关其内再写况出击列则删到制\
              前剪加动勾包匹即原去参取变口另只可右号合同名后向含启告和响哪器回因在地址坏处复多失头始字存它安完\
              实容密将尔尚就尾属左已希带常并序应度开式形得忽情成或户打找折拉拒择持指按损换接控推提撤支收改效数\
              整文新方无时是显替有未末本机来板查标样格桌次正此段母求没法浏消混添清源滚点然片现理用由留略的盖省\
              看知码确示种称程空窗立站符类粘组绝编缩网置能腊节荐藏行表被西要见规览解警认记许识询该详请读贴起跟\
              踪辑过返还这进退选通那部配里重钮链销长闭问际限除隐需非面页项题首默，：",

    comma: "、",
    and: "、",
    or: " 或 ",
    colon: "：",
    stop: "。",

    title: "选择用于打开链接的浏览器",
    no_link: "(没有链接：仅打开浏览器)",
    no_browsers: "未找到 browser-picker 支持的任何浏览器。",
    more: |n| format!("(另有 {n} 个)"),
    warning: "警告：",
    opening: |browser| format!("正在用 {browser} 打开…"),
    reason: |r| match r {
        Reason::NoLink => "未提供链接".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("规则 {n}"),
        Reason::Rule { n, note } => format!("规则 {n}：{note}"),
        Reason::Fallback => "没有匹配的规则 (默认选项)".into(),
        Reason::NoMatch => "没有匹配的规则".into(),
        Reason::Differ => "这些链接匹配不同的规则".into(),
    },

    clean_up: "清理链接",
    undo: "撤销清理",
    look: "查看详情",
    options: "此链接的清理选项",
    open_as_is: "原样打开",
    use_clipboard: "改用剪贴板",
    use_primary: "改用选中的文本",
    back: "返回浏览器列表",

    rows_open: "1–9 / 字母：打开",
    rows_select: "1–9 / 字母：选择",
    rows_tick: "1–9 或空格：勾选",
    scroll: "Page Up/Down、Home/End：滚动列表",
    to_open: "打开",
    to_cancel: "取消",
    to_go_back: "返回",
    to_copy: "复制链接",
    to_copy_cleaned: "复制清理后的链接",
    to_read_again: "重新读取剪贴板",
    to_show_link: "显示或隐藏完整链接",
    // Chinese keyboards have the English names on them.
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

    recommended: "推荐",
    fixed: "已清理：",
    cleaned: "这是清理后的链接，将按此打开。",
    as_received: "这是收到的原始链接。",
    scheme_added: "已添加 https://，因为复制的文本中没有。",
    has: |what| format!("此链接存在以下问题：{what}。"),
    malformed: |what| format!("警告：此链接格式不正确：{what}。"),
    not_opened: |key| match key {
        Some(k) => format!("尚未打开：请清理链接，或按 {k} 原样打开。"),
        None => "尚未打开：请清理链接，或使用按钮原样打开。".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("未打开：链接开头需要有 https:// ({k})。"),
        None => "未打开：链接开头需要有 https://。".into(),
    },
    too_long: |size, most| format!("警告：内容过长，无法打开：共 {size} 字节，上限为 {most} 字节。"),
    can_shorten: "清理后，链接的长度就可以打开了。",
    cannot_shorten: "即使清理，链接仍然过长。",
    copy_instead: "仍可复制链接，再用其他方式打开。",
    fix: |f| match f {
        Fix::Scheme => "在开头加上 https://",
        Fix::EscapeBytes => "将损坏的字符写成 %XX",
        Fix::ReplaceBytes => "将损坏的字符替换为 U+FFFD",
        Fix::Breaks => "删除换行符和制表符",
        Fix::Controls => "删除控制字符",
        Fix::Invisible => "删除不可见字符",
        Fix::Ends => "删除首尾空格",
        Fix::Tracking => "删除跟踪参数",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "开头没有 https://".into(),
        Problem::BadBytes => format!("{n} 个损坏的字符 (无效的 UTF-8)"),
        Problem::Wrapped => format!("{n} 处带有空格的换行"),
        Problem::Breaks => format!("{n} 个换行符或制表符"),
        Problem::Controls => format!("{n} 个控制字符"),
        Problem::Invisible => format!("{n} 个不可见字符"),
        Problem::Ends => format!("{places}有空格或类似字符"),
        Problem::Tracking => format!("{n} 个跟踪参数"),
    },
    about: |p| match p {
        Problem::NoScheme => "许多程序会省略它，但没有它就无法打开链接。",
        Problem::BadBytes => "浏览器可能会将其替换为 U+FFFD (“未知字符”标记)，原有内容会因此丢失。",
        Problem::Wrapped => "链接被折行并缩进时会出现这种情况。浏览器会保留空格，使其变成另一个地址。",
        Problem::Breaks => "浏览器会忽略它们。",
        Problem::Controls => "链接中不应包含控制字符。",
        Problem::Invisible => "链接可能与看上去的不一样。",
        Problem::Ends => "浏览器通常会忽略它们。",
        Problem::Tracking => "网站可以借此得知链接是在哪里找到的。",
    },
    within: |what, places| format!("{what}，位于{places}"),
    place: |p| match p {
        Place::Start => "开头",
        Place::End => "末尾",
        Place::Address => "地址",
        Place::Query => "查询参数 (“?”之后)",
        Place::Fragment => "片段标识 (“#”之后)",
    },

    goes_to: |host| format!("警告：此链接实际指向 {host}。"),
    decoded: |name| format!("带 xn-- 的名称解码后看起来是“{name}”。"),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("“{name}”只是用户名，不是网站。"),
        Sign::UserName(None) => "@ 前面的是密码，不是网站。".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => {
            format!("“{c}”({u}) 是混在非西里尔字母中的西里尔字母。", u = code(*c))
        }
        Sign::Mixed(c, Some(Alphabet::Greek)) => {
            format!("“{c}”({u}) 是混在非希腊字母中的希腊字母。", u = code(*c))
        }
        Sign::Mixed(c, None) => format!("“{c}”({u}) 与前后的字母不属于同一种字母表。", u = code(*c)),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("“{part}”全部由形似拉丁字母 (a–z) 的西里尔字母组成。")
        }
        Sign::AllAlike(part, Alphabet::Greek) => format!("“{part}”全部由形似拉丁字母 (a–z) 的希腊字母组成。"),
        Sign::Mark(c) => format!("“{c}”({u}) 并不是它看上去的那个标点符号。", u = code(*c)),
    },
    lift_cover: "打开安全盖",
    shut_cover: "合上安全盖",
    open_in: |browser| format!("用 {browser} 打开"),
    cover_shut: |key| match key {
        Some(k) => format!("尚未打开：请先打开安全盖 ({k})。"),
        None => "尚未打开：请先用按钮打开安全盖。".into(),
    },
    cover_lifted: "安全盖已打开。链接尚未打开。",
    to_lift: "打开安全盖",
    to_shut: "合上安全盖",

    clipboard: "剪贴板",
    primary: "选中的文本",
    why: |w| match w {
        Why::Reading => "正在读取…",
        Why::Unread => "请点击此窗口以读取",
        Why::Empty => "空",
        Why::NotLink => "不是链接",
        Why::Secret => "已标记为机密，因此未读取",
        Why::NotText => "不是文本",
        Why::TooLong => "过长，无法打开",
        Why::NoAnswer => "来源程序没有响应",
        Why::Missing => "此桌面不提供",
    },
    nothing_here: "这里没有链接，但另一处有。",
    nothing_to_open: |key| match key {
        Some(k) => format!("还没有可打开的链接。请复制一个链接，回到这里再按 {k}。"),
        None => "没有可打开的链接。请复制一个链接，然后重新启动本程序。".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("未能复制：桌面拒绝了请求。请再按一次 {k}。"),
        None => "未能复制：桌面拒绝了请求。".into(),
    },
    already_copied: "无需复制：该链接已在剪贴板中。",

    not_web_link: "这不是网页链接，因此不会打开。",
    ignored: "已忽略 (不是网页链接)：",
    one_at_a_time: |tool| format!("{tool} 一次只能接收一个链接。"),
    one_line_only: |tool| format!("{tool} 无法接收含有换行符或控制字符的链接，也无法接收首尾有空格的链接。"),
    could_not_start: |command, error| format!("无法启动 {command}：{error}"),
    stopped: |browser, status| format!("{browser} 启动后立即退出 ({status})，链接可能没有打开。"),
    close: "关闭",

    entry: Entry {
        handler_comment: "选择用哪个浏览器配置文件打开链接",
        launcher: "打开复制的链接",
        launcher_comment: "选择用哪个浏览器配置文件打开复制的链接",
        keywords: "浏览器;剪贴板;链接;粘贴;url;",
        selected: "打开选中的文本",
        edit_rules: "编辑规则",
    },
};
