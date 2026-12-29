//! Vietnamese. Without "bạn" where a plain imperative will do. Nouns stay the
//! same after a number. Each letter is one character with its marks in it
//! (NFC), which fonts draw better than separate marks.

use super::{Entry, KeyName, Place, Text, Why, code};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static VI: Text = Text {
    code: "vi",
    letters: "ăĐđơưạảấầẩẫậắằặẻẽếềểệỉịọỏốồổỗộớờỞởợụủứừửữự",

    comma: ", ",
    and: " và ",
    or: " hoặc ",
    colon: ": ",
    stop: ". ",

    title: "Mở liên kết bằng…",
    no_link: "(không có liên kết: chỉ mở trình duyệt)",
    no_browsers: "Không tìm thấy trình duyệt nào mà browser-picker hỗ trợ.",
    more: |n| format!("(+{n} liên kết khác)"),
    warning: "Cảnh báo: ",
    opening: |browser| format!("Đang mở bằng {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "không có liên kết nào được cung cấp".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("quy tắc {n}"),
        Reason::Rule { n, note } => format!("quy tắc {n}: {note}"),
        Reason::Fallback => "không có quy tắc nào khớp (lựa chọn mặc định)".into(),
        Reason::NoMatch => "không có quy tắc nào khớp".into(),
        Reason::Differ => "các liên kết này khớp với những quy tắc khác nhau".into(),
    },

    clean_up: "Làm sạch",
    undo: "Hoàn tác làm sạch",
    look: "Xem chi tiết",
    options: "Các cách làm sạch liên kết này",
    open_as_is: "Mở nguyên trạng",
    use_clipboard: "Dùng bộ nhớ tạm",
    use_primary: "Dùng văn bản đã chọn",
    back: "Quay lại danh sách trình duyệt",

    rows_open: "1–9 / chữ cái: mở",
    rows_select: "1–9 / chữ cái: chọn",
    rows_tick: "1–9 hoặc phím cách: đánh dấu",
    scroll: "Page Up/Down, Home/End: cuộn danh sách",
    to_open: "mở",
    to_cancel: "hủy",
    to_go_back: "quay lại",
    to_copy: "sao chép liên kết",
    to_copy_cleaned: "sao chép liên kết đã làm sạch",
    to_read_again: "đọc lại bộ nhớ tạm",
    to_show_link: "hiện hoặc ẩn toàn bộ liên kết",
    // Vietnamese keyboards have the English names on them.
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Shift",
        KeyName::Enter => "Enter",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Delete",
        KeyName::Backspace => "Backspace",
        KeyName::Left => "Trái",
        KeyName::Right => "Phải",
        KeyName::Up => "Lên",
        KeyName::Down => "Xuống",
    },

    recommended: "Nên dùng",
    fixed: "Đã làm sạch: ",
    cleaned: "Đây là liên kết đã làm sạch, đúng như sẽ được mở.",
    as_received: "Đây là liên kết đúng như khi nhận được.",
    scheme_added: "Đã thêm https:// vì văn bản được sao chép không có.",
    has: |what| format!("Liên kết này cần được làm sạch: {what}."),
    malformed: |what| format!("Cảnh báo: liên kết này sai định dạng: {what}."),
    not_opened: |key| match key {
        Some(k) => format!("Chưa mở: hãy làm sạch liên kết, hoặc nhấn {k} để mở nguyên trạng."),
        None => "Chưa mở: hãy làm sạch liên kết, hoặc dùng nút để mở nguyên trạng.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("Không mở được: cần có https:// ở đầu ({k})."),
        None => "Không mở được: cần có https:// ở đầu.".into(),
    },
    too_long: |size, most| format!("Cảnh báo: quá dài để mở: {size} byte, trong khi tối đa là {most}."),
    can_shorten: "Sau khi làm sạch, liên kết sẽ đủ ngắn để mở.",
    cannot_shorten: "Ngay cả khi đã làm sạch, liên kết vẫn quá dài.",
    copy_instead: "Vẫn có thể sao chép liên kết để mở bằng cách khác.",
    fix: |f| match f {
        Fix::Scheme => "Thêm https:// vào đầu",
        Fix::EscapeBytes => "Viết các ký tự bị hỏng dưới dạng %XX",
        Fix::ReplaceBytes => "Thay các ký tự bị hỏng bằng U+FFFD",
        Fix::Breaks => "Xóa dấu ngắt dòng và tab",
        Fix::Controls => "Xóa ký tự điều khiển",
        Fix::Invisible => "Xóa ký tự vô hình",
        Fix::Ends => "Xóa khoảng trắng ở hai đầu",
        Fix::Tracking => "Xóa tham số theo dõi",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "không có https:// ở đầu".into(),
        Problem::BadBytes => format!("{n} ký tự bị hỏng (UTF-8 không hợp lệ)"),
        Problem::Wrapped => format!("{n} dấu ngắt dòng có khoảng trắng bên cạnh"),
        Problem::Breaks => format!("{n} dấu ngắt dòng hoặc tab"),
        Problem::Controls => format!("{n} ký tự điều khiển"),
        Problem::Invisible => format!("{n} ký tự vô hình"),
        Problem::Ends => format!("khoảng trắng hoặc ký tự tương tự {places}"),
        Problem::Tracking => format!("{n} tham số theo dõi"),
    },
    about: |p| match p {
        Problem::NoScheme => "Nhiều chương trình bỏ phần này đi, nhưng thiếu nó thì không mở được liên kết.",
        Problem::BadBytes => {
            "Trình duyệt có thể thay chúng bằng U+FFFD, dấu “ký tự không xác định”, làm mất nội dung ban đầu."
        }
        Problem::Wrapped => {
            "Điều này xảy ra khi liên kết bị ngắt dòng và thụt lề. Trình duyệt giữ lại các khoảng trắng, nên liên kết trở thành một địa chỉ khác."
        }
        Problem::Breaks => "Trình duyệt sẽ bỏ qua chúng.",
        Problem::Controls => "Liên kết không nên có ký tự điều khiển.",
        Problem::Invisible => "Liên kết có thể không giống như vẻ ngoài của nó.",
        Problem::Ends => "Trình duyệt thường bỏ qua chúng.",
        Problem::Tracking => "Chúng cho trang web biết liên kết được tìm thấy ở đâu.",
    },
    within: |what, places| format!("{what}, {places}"),
    place: |p| match p {
        Place::Start => "ở đầu",
        Place::End => "ở cuối",
        Place::Address => "trong địa chỉ",
        Place::Query => "trong phần truy vấn (sau “?”)",
        Place::Fragment => "trong phần phân đoạn (sau “#”)",
    },

    goes_to: |host| format!("Cảnh báo: liên kết này dẫn đến {host}."),
    decoded: |name| format!("Khi giải mã, tên có xn-- trông như sau: “{name}”."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("“{name}” chỉ là tên người dùng, không phải trang web."),
        Sign::UserName(None) => "Phần đứng trước @ là mật khẩu, không phải trang web.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => format!(
            "“{c}” ({u}) là chữ cái Kirin lẫn giữa các chữ cái không phải Kirin.",
            u = code(*c)
        ),
        Sign::Mixed(c, Some(Alphabet::Greek)) => format!(
            "“{c}” ({u}) là chữ cái Hy Lạp lẫn giữa các chữ cái không phải Hy Lạp.",
            u = code(*c)
        ),
        Sign::Mixed(c, None) => format!(
            "“{c}” ({u}) thuộc bảng chữ cái khác với các chữ cái xung quanh.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("“{part}” chỉ gồm các chữ cái Kirin trông giống chữ Latinh (a–z).")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("“{part}” chỉ gồm các chữ cái Hy Lạp trông giống chữ Latinh (a–z).")
        }
        Sign::Mark(c) => format!(
            "“{c}” ({u}) không phải là dấu câu mà nó trông giống.",
            u = code(*c)
        ),
    },
    lift_cover: "Mở nắp an toàn",
    shut_cover: "Đóng nắp an toàn",
    open_in: |browser| format!("Mở bằng {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Chưa mở: trước hết hãy mở nắp an toàn ({k})."),
        None => "Chưa mở: trước hết hãy dùng nút để mở nắp an toàn.".into(),
    },
    cover_lifted: "Nắp an toàn đang mở. Liên kết vẫn chưa được mở.",
    to_lift: "mở nắp an toàn",
    to_shut: "đóng nắp an toàn",

    clipboard: "Bộ nhớ tạm",
    primary: "Văn bản đã chọn",
    why: |w| match w {
        Why::Reading => "đang đọc…",
        Why::Unread => "hãy nhấp vào cửa sổ này để đọc",
        Why::Empty => "trống",
        Why::NotLink => "không phải liên kết",
        Why::Secret => "được đánh dấu là bí mật nên không đọc",
        Why::NotText => "không phải văn bản",
        Why::TooLong => "quá dài để mở",
        Why::NoAnswer => "chương trình nguồn không trả lời",
        Why::Missing => "không có trên môi trường này",
    },
    nothing_here: "Ở đây không có liên kết, nhưng nguồn kia thì có.",
    nothing_to_open: |key| match key {
        Some(k) => format!("Chưa có gì để mở. Hãy sao chép một liên kết, quay lại đây và nhấn {k}."),
        None => "Không có gì để mở. Hãy sao chép một liên kết rồi chạy lại chương trình này.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Chưa sao chép được: môi trường làm việc đã từ chối. Hãy nhấn lại {k}."),
        None => "Chưa sao chép được: môi trường làm việc đã từ chối.".into(),
    },
    already_copied: "Không cần sao chép: liên kết đó đã có trong bộ nhớ tạm.",

    not_web_link: "Đây không phải liên kết web nên sẽ không được mở.",
    ignored: "đã bỏ qua (không phải liên kết web): ",
    one_at_a_time: |tool| format!("{tool} chỉ nhận mỗi lần một liên kết."),
    one_line_only: |tool| {
        format!(
            "{tool} không nhận liên kết có dấu xuống dòng hoặc ký tự điều khiển, hoặc có dấu cách ở đầu hay cuối."
        )
    },
    could_not_start: |command, error| format!("Không thể khởi chạy {command}: {error}"),
    stopped: |browser, status| {
        format!("{browser} đã dừng ngay sau khi khởi chạy ({status}), nên có thể chưa mở được gì.")
    },
    close: "Đóng",

    entry: Entry {
        handler_comment: "Chọn hồ sơ trình duyệt để mở liên kết",
        launcher: "Mở liên kết đã sao chép",
        launcher_comment: "Chọn hồ sơ trình duyệt để mở liên kết đã sao chép",
        keywords: "trình duyệt;bộ nhớ tạm;liên kết;dán;url;",
        selected: "Mở văn bản đã chọn",
        edit_rules: "Sửa quy tắc",
    },
};
