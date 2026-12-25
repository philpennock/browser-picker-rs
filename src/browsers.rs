//! The dispatch table: which browsers to offer, which targets to hide, which
//! link wrappers to see through, and a few constants. Plain data only; edit
//! here and rebuild.
//!
//! Browser families:
//!   `Chromium`  profiles read from `Local State` in the first of
//!               `state_dirs` that has one (Opera, Brave and Chromium too)
//!   `Firefox`   profiles read from the first `profiles.ini` found
//!   `Plain`     no profiles; one target, named after the key
//!
//! Fields:
//!   `label`  shown in the picker, followed by the profile name
//!   `cmd`    argv prefix; if `cmd[0]` isn't on `$PATH` the browser is skipped
//!   `icon`   icon-theme name (looked up in hicolor) or a path to an image;
//!            empty for none
//!   `new_tab_url`  opened when there's no link, so a running browser adds a
//!            tab instead of a window. Test it by hand first: some browsers
//!            refuse internal pages given on the command line.
//!
//! Target ids are `"<key>/<profile display name>"`, e.g. `"vivaldi/Work"`,
//! or just `"<key>"` for `Plain`. Rules and styles use these ids.
//!
//! A new browser also goes in `rules.schema.json`; a test says where.

pub enum Kind {
    Chromium {
        state_dirs: &'static [&'static str],
    },
    Firefox {
        profiles_ini: &'static [&'static str],
    },
    #[allow(dead_code)] // for browsers without profiles
    Plain,
}

pub struct Browser {
    pub key: &'static str,
    pub kind: Kind,
    pub label: &'static str,
    pub cmd: &'static [&'static str],
    pub icon: &'static str,
    pub new_tab_url: Option<&'static str>,
}

pub static BROWSERS: &[Browser] = &[
    Browser {
        key: "vivaldi",
        kind: Kind::Chromium {
            state_dirs: &["~/.config/vivaldi"],
        },
        label: "Vivaldi",
        cmd: &["vivaldi"],
        icon: "vivaldi",
        new_tab_url: Some("vivaldi://startpage"),
    },
    Browser {
        key: "chrome",
        kind: Kind::Chromium {
            state_dirs: &["~/.config/google-chrome"],
        },
        label: "Chrome",
        cmd: &["google-chrome"],
        icon: "google-chrome",
        new_tab_url: None,
    },
    Browser {
        key: "chromium",
        kind: Kind::Chromium {
            // Debian and Arch; then Ubuntu's snap, whose `chromium` is on $PATH
            // but keeps its state under ~/snap.
            state_dirs: &["~/.config/chromium", "~/snap/chromium/common/chromium"],
        },
        label: "Chromium",
        cmd: &["chromium"],
        icon: "chromium",
        new_tab_url: None,
    },
    Browser {
        key: "brave",
        kind: Kind::Chromium {
            state_dirs: &["~/.config/BraveSoftware/Brave-Browser"],
        },
        label: "Brave",
        cmd: &["brave-browser"],
        icon: "brave-browser",
        new_tab_url: None,
    },
    Browser {
        // Opera keeps Chromium's layout (Default, Profile 1, ...) and takes
        // --profile-directory. Installs from before that keep one profile
        // directly in ~/.config/opera: see discover::flat_profile. Opera GX's
        // "side profiles" are a separate mechanism and aren't offered.
        key: "opera",
        kind: Kind::Chromium {
            state_dirs: &["~/.config/opera"],
        },
        label: "Opera",
        cmd: &["opera"],
        icon: "opera",
        new_tab_url: None,
    },
    Browser {
        key: "firefox",
        kind: Kind::Firefox {
            profiles_ini: &[
                "~/.mozilla/firefox/profiles.ini",
                "~/.config/mozilla/firefox/profiles.ini",
            ],
        },
        label: "Firefox",
        cmd: &["firefox"],
        icon: "firefox",
        new_tab_url: None, // Some("about:newtab")
    },
];

/// Targets not offered in the full picker; added to the config's `hide` list
/// and read the same way (see rules.toml): exact ids always hide, patterns
/// like `"chrome/*"` hide only targets the config doesn't mention.
pub static HIDE: &[&str] = &[];

/// A link wrapper to see through: host glob, path glob, and the query
/// parameters that hold the real URL. Used per the config's `unwrap` setting.
pub struct Redirector {
    pub host: &'static str,
    pub path: &'static str,
    pub params: &'static [&'static str],
}

#[rustfmt::skip]
pub static REDIRECTORS: &[Redirector] = &[
    Redirector { host: "google.com", path: "/url", params: &["q", "url"] },
    Redirector { host: "www.google.com", path: "/url", params: &["q", "url"] },
    Redirector { host: "*.safelinks.protection.outlook.com", path: "*", params: &["url"] },
    Redirector { host: "slack-redir.net", path: "/link", params: &["url"] },
    Redirector { host: "l.facebook.com", path: "/l.php", params: &["u"] },
    Redirector { host: "www.youtube.com", path: "/redirect", params: &["q"] },
];

/// Query parameters that only say where a click came from, offered for
/// removal in the picker (never removed unasked). In lowercase; a trailing
/// `*` matches any ending. Keep to names no site uses for anything else:
/// Firefox's own list (fbclid to vero_id), then the ad networks' click ids.
#[rustfmt::skip]
pub static TRACKING: &[&str] = &[
    "utm_*",
    "fbclid", "mc_eid", "mkt_tok", "oly_anon_id", "oly_enc_id", "__s", "_hsenc", "vero_id",
    "gclid", "dclid", "gbraid", "wbraid", "msclkid", "ttclid", "twclid", "yclid", "igshid",
];

/// Icon size in pixels, square.
pub const ICON_SIZE: i32 = 24;
/// Button colour when no style gives one.
pub const DEFAULT_BG: (u8, u8, u8) = (0xe6, 0xe6, 0xe6);
/// Frame round the highlighted button.
pub const SELECTED_BORDER: (u8, u8, u8) = (0x20, 0x20, 0x20);
/// Rotate the log to log.1 past this many bytes.
pub const LOG_MAX_BYTES: u64 = 1_000_000;
