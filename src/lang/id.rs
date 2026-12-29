//! Indonesian. Plain imperatives, without "Anda". Nouns stay the same after
//! a number.

use super::{Entry, KeyName, Place, Text, Why, code};
use crate::cleanup::{Fix, Problem};
use crate::deception::{Alphabet, Sign};
use crate::matching::Reason;

pub static ID: Text = Text {
    code: "id",
    letters: "",

    comma: ", ",
    and: " dan ",
    or: " atau ",
    colon: ": ",
    stop: ". ",

    title: "Buka tautan dengan…",
    no_link: "(tidak ada tautan: hanya membuka peramban)",
    no_browsers: "Tidak ditemukan satu pun peramban yang dikenal browser-picker.",
    more: |n| format!("(+{n} lagi)"),
    warning: "Peringatan: ",
    opening: |browser| format!("Membuka di {browser}…"),
    reason: |r| match r {
        Reason::NoLink => "tidak ada tautan yang diberikan".into(),
        Reason::Rule { n, note } if note.is_empty() => format!("aturan {n}"),
        Reason::Rule { n, note } => format!("aturan {n}: {note}"),
        Reason::Fallback => "tidak ada aturan yang cocok (pilihan bawaan)".into(),
        Reason::NoMatch => "tidak ada aturan yang cocok".into(),
        Reason::Differ => "tautan-tautan ini cocok dengan aturan yang berbeda".into(),
    },

    clean_up: "Bersihkan",
    undo: "Batalkan pembersihan",
    look: "Lihat rincian",
    options: "Pembersihan untuk tautan ini",
    open_as_is: "Buka apa adanya",
    use_clipboard: "Gunakan papan klip",
    use_primary: "Gunakan teks yang dipilih",
    back: "Kembali ke daftar peramban",

    rows_open: "1–9 / huruf: buka",
    rows_select: "1–9 / huruf: pilih",
    rows_tick: "1–9 atau Spasi: centang",
    scroll: "Page Up/Down, Home/End: menggulir daftar",
    to_open: "buka",
    to_cancel: "batal",
    to_go_back: "kembali",
    to_copy: "salin tautan",
    to_copy_cleaned: "salin tautan yang sudah dibersihkan",
    to_read_again: "baca ulang papan klip",
    to_show_link: "tampilkan atau sembunyikan seluruh tautan",
    // Indonesian keyboards have the English names on them.
    key: |k| match k {
        KeyName::Ctrl => "Ctrl",
        KeyName::Alt => "Alt",
        KeyName::Shift => "Shift",
        KeyName::Enter => "Enter",
        KeyName::Escape => "Esc",
        KeyName::Insert => "Insert",
        KeyName::Delete => "Delete",
        KeyName::Backspace => "Backspace",
        KeyName::Left => "Kiri",
        KeyName::Right => "Kanan",
        KeyName::Up => "Atas",
        KeyName::Down => "Bawah",
    },

    recommended: "Disarankan",
    fixed: "Sudah dibersihkan: ",
    cleaned: "Ini tautan yang sudah dibersihkan, seperti yang akan dibuka.",
    as_received: "Ini tautan sebagaimana diterima.",
    scheme_added: "https:// ditambahkan karena tidak ada dalam teks yang disalin.",
    has: |what| format!("Tautan ini perlu dibersihkan: {what}."),
    malformed: |what| format!("Peringatan: bentuk tautan ini salah: {what}."),
    not_opened: |key| match key {
        Some(k) => format!("Belum dibuka: bersihkan tautan, atau tekan {k} untuk membukanya apa adanya."),
        None => "Belum dibuka: bersihkan tautan, atau gunakan tombol untuk membukanya apa adanya.".into(),
    },
    not_openable: |key| match key {
        Some(k) => format!("Tidak dibuka: perlu https:// di depannya ({k})."),
        None => "Tidak dibuka: perlu https:// di depannya.".into(),
    },
    too_long: |size, most| {
        format!("Peringatan: terlalu panjang untuk dibuka: {size} byte, sedangkan batasnya {most}.")
    },
    can_shorten: "Setelah dibersihkan, tautan cukup pendek untuk dibuka.",
    cannot_shorten: "Setelah dibersihkan pun, tautan masih terlalu panjang.",
    copy_instead: "Tautan masih bisa disalin untuk dibuka dengan cara lain.",
    fix: |f| match f {
        Fix::Scheme => "Tambahkan https:// di depan",
        Fix::EscapeBytes => "Tulis karakter rusak sebagai %XX",
        Fix::ReplaceBytes => "Ganti karakter rusak dengan U+FFFD",
        Fix::Breaks => "Hapus ganti baris dan tab",
        Fix::Controls => "Hapus karakter kontrol",
        Fix::Invisible => "Hapus karakter tak terlihat",
        Fix::Ends => "Hapus spasi di awal dan akhir",
        Fix::Tracking => "Hapus parameter pelacakan",
    },
    problem: |p, n, places| match p {
        Problem::NoScheme => "tidak ada https:// di awal".into(),
        Problem::BadBytes => format!("{n} karakter rusak (UTF-8 tidak valid)"),
        Problem::Wrapped => format!("{n} ganti baris dengan spasi di sebelahnya"),
        Problem::Breaks => format!("{n} ganti baris atau tab"),
        Problem::Controls => format!("{n} karakter kontrol"),
        Problem::Invisible => format!("{n} karakter tak terlihat"),
        Problem::Ends => format!("spasi atau sejenisnya {places}"),
        Problem::Tracking => format!("{n} parameter pelacakan"),
    },
    about: |p| match p {
        Problem::NoScheme => {
            "Banyak program menghilangkannya, tetapi tanpa https:// tautan tidak bisa dibuka."
        }
        Problem::BadBytes => {
            "Peramban mungkin menggantinya dengan U+FFFD, tanda “karakter tidak dikenal”, sehingga isi aslinya hilang."
        }
        Problem::Wrapped => {
            "Ini terjadi bila tautan dipotong menjadi beberapa baris yang menjorok. Peramban mempertahankan spasinya, sehingga menjadi alamat yang berbeda."
        }
        Problem::Breaks => "Peramban mengabaikannya.",
        Problem::Controls => "Seharusnya tidak ada dalam tautan.",
        Problem::Invisible => "Tautan ini mungkin tidak seperti kelihatannya.",
        Problem::Ends => "Peramban biasanya mengabaikannya.",
        Problem::Tracking => "Dengan ini situs mengetahui di mana tautan ditemukan.",
    },
    within: |what, places| format!("{what}, {places}"),
    place: |p| match p {
        Place::Start => "di awal",
        Place::End => "di akhir",
        Place::Address => "di alamat",
        Place::Query => "di kueri (setelah “?”)",
        Place::Fragment => "di fragmen (setelah “#”)",
    },

    goes_to: |host| format!("Peringatan: tautan ini menuju ke {host}."),
    decoded: |name| format!("Setelah didekode, nama dengan xn-- terlihat seperti “{name}”."),
    sign: |s| match s {
        Sign::UserName(Some(name)) => format!("“{name}” hanya nama pengguna, bukan situsnya."),
        Sign::UserName(None) => "Yang ada di depan @ adalah kata sandi, bukan situsnya.".into(),
        Sign::Mixed(c, Some(Alphabet::Cyrillic)) => format!(
            "“{c}” ({u}) adalah huruf Kiril yang tercampur dengan huruf bukan Kiril.",
            u = code(*c)
        ),
        Sign::Mixed(c, Some(Alphabet::Greek)) => format!(
            "“{c}” ({u}) adalah huruf Yunani yang tercampur dengan huruf bukan Yunani.",
            u = code(*c)
        ),
        Sign::Mixed(c, None) => format!(
            "“{c}” ({u}) berasal dari alfabet yang berbeda dengan huruf di sekitarnya.",
            u = code(*c)
        ),
        Sign::AllAlike(part, Alphabet::Cyrillic) => {
            format!("“{part}” seluruhnya huruf Kiril yang mirip huruf Latin (a–z).")
        }
        Sign::AllAlike(part, Alphabet::Greek) => {
            format!("“{part}” seluruhnya huruf Yunani yang mirip huruf Latin (a–z).")
        }
        Sign::Mark(c) => format!("“{c}” ({u}) bukan tanda baca seperti kelihatannya.", u = code(*c)),
    },
    lift_cover: "Buka tutup pengaman",
    shut_cover: "Pasang tutup pengaman",
    open_in: |browser| format!("Buka di {browser}"),
    cover_shut: |key| match key {
        Some(k) => format!("Belum dibuka: buka dulu tutup pengaman ({k})."),
        None => "Belum dibuka: buka dulu tutup pengaman dengan tombol.".into(),
    },
    cover_lifted: "Tutup pengaman sudah dibuka. Tautan belum dibuka.",
    to_lift: "buka tutup pengaman",
    to_shut: "pasang tutup pengaman",

    clipboard: "Papan klip",
    primary: "Teks yang dipilih",
    why: |w| match w {
        Why::Reading => "sedang membaca…",
        Why::Unread => "klik jendela ini untuk membacanya",
        Why::Empty => "kosong",
        Why::NotLink => "bukan tautan",
        Why::Secret => "ditandai rahasia, jadi tidak dibaca",
        Why::NotText => "bukan teks",
        Why::TooLong => "terlalu panjang untuk dibuka",
        Why::NoAnswer => "tidak ada jawaban dari program asalnya",
        Why::Missing => "tidak ada di desktop ini",
    },
    nothing_here: "Tidak ada tautan di sini, tetapi ada di sumber yang lain.",
    nothing_to_open: |key| match key {
        Some(k) => {
            format!("Belum ada yang bisa dibuka. Salin sebuah tautan, kembali ke sini, lalu tekan {k}.")
        }
        None => "Tidak ada yang bisa dibuka. Salin sebuah tautan, lalu jalankan program ini lagi.".into(),
    },
    not_copied: |key| match key {
        Some(k) => format!("Tidak tersalin: ditolak oleh desktop. Coba tekan {k} lagi."),
        None => "Tidak tersalin: ditolak oleh desktop.".into(),
    },
    already_copied: "Tidak perlu disalin: tautan itu sudah ada di papan klip.",

    not_web_link: "Ini bukan tautan web, jadi tidak dibuka.",
    ignored: "diabaikan (bukan tautan web): ",
    one_at_a_time: |tool| format!("{tool} hanya menerima satu tautan setiap kali."),
    one_line_only: |tool| {
        format!(
            "{tool} tidak dapat menerima tautan yang berisi ganti baris atau karakter kontrol, atau yang diawali atau diakhiri spasi."
        )
    },
    could_not_start: |command, error| format!("Tidak dapat menjalankan {command}: {error}"),
    stopped: |browser, status| {
        format!("{browser} berhenti sesaat setelah dimulai ({status}), jadi mungkin tidak ada yang terbuka.")
    },
    close: "Tutup",

    entry: Entry {
        handler_comment: "Pilih profil peramban untuk membuka tautan",
        launcher: "Buka Tautan yang Disalin",
        launcher_comment: "Pilih profil peramban untuk membuka tautan yang disalin",
        keywords: "peramban;browser;papan klip;tautan;tempel;url;",
        selected: "Buka Teks yang Dipilih",
        edit_rules: "Sunting Aturan",
    },
};
