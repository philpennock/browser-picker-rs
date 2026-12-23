//! How the picker looks: its palettes, and what the desktop and the
//! environment say about light, dark, high contrast and text size.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use fltk::app;
use fltk::enums::Color;

use super::display::Backend;
use crate::browsers::{DEFAULT_BG, SELECTED_BORDER};
use crate::colour::{self, Rgb};
use crate::config::Appearance;
use crate::dbus::Looks;
use crate::trace;

/// The picker's own colours. Rows styled in rules.toml keep their `bg`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub window: Rgb,
    pub text: Rgb,
    /// The unwrapped link.
    pub url_grey: Rgb,
    /// The reason and the hint.
    pub text_grey: Rgb,
    pub error: Rgb,
    /// The rim of a recommended clean-up: 3:1 or more on `window` and `row`.
    pub gold: Rgb,
    /// Rows without a `bg` style.
    pub row: Rgb,
    pub selected: Rgb,
    /// A line round every row (high contrast).
    pub outline: Option<Rgb>,
    /// A row's styled `fg` needs this contrast ratio with its `bg`, or the
    /// row gets black or white text instead.
    pub min_contrast: f64,
}

/// Every text colour keeps at least 4.5:1 contrast on `window`.
pub const LIGHT: Palette = Palette {
    window: (0xd9, 0xd9, 0xd9), // Tk's default background
    text: (0, 0, 0),
    url_grey: (0x50, 0x50, 0x50),
    text_grey: (0x59, 0x59, 0x59),
    error: (0xa0, 0x00, 0x1c),
    gold: (0x8a, 0x5a, 0x00),
    row: DEFAULT_BG,
    selected: SELECTED_BORDER,
    outline: None,
    min_contrast: 4.5, // WCAG AA
};

/// As `LIGHT`: at least 4.5:1.
pub const DARK: Palette = Palette {
    window: (0x24, 0x24, 0x24),
    text: (0xf2, 0xf2, 0xf2),
    url_grey: (0xa8, 0xa8, 0xa8),
    text_grey: (0x9c, 0x9c, 0x9c),
    error: (0xff, 0x7b, 0x72),
    gold: (0xff, 0xc8, 0x3d),
    row: (0x3a, 0x3a, 0x3a),
    selected: (0xe8, 0xe8, 0xe8),
    outline: None,
    min_contrast: 4.5,
};

/// High contrast: every text colour at least 7:1 (WCAG AAA), and rows
/// outlined so their edges don't depend on colour.
pub const HIGH_LIGHT: Palette = Palette {
    window: (0xff, 0xff, 0xff),
    text: (0, 0, 0),
    url_grey: (0x33, 0x33, 0x33),
    text_grey: (0x33, 0x33, 0x33),
    error: (0xa0, 0x00, 0x00),
    gold: (0x7a, 0x50, 0x00),
    row: (0xff, 0xff, 0xff),
    selected: (0, 0, 0),
    outline: Some((0, 0, 0)),
    min_contrast: 7.0,
};

pub const HIGH_DARK: Palette = Palette {
    window: (0, 0, 0),
    text: (0xff, 0xff, 0xff),
    url_grey: (0xd6, 0xd6, 0xd6),
    text_grey: (0xd6, 0xd6, 0xd6),
    error: (0xff, 0x80, 0x80),
    gold: (0xff, 0xd7, 0x00),
    row: (0, 0, 0),
    selected: (0xff, 0xff, 0xff),
    outline: Some((0xff, 0xff, 0xff)),
    min_contrast: 7.0,
};

/// A row's text colour: its styled `fg` if that reads on its `bg`, else
/// black or white, whichever reads better. So one `fg` serves light, dark
/// and high contrast, stepping aside where it wouldn't read.
pub fn row_fg(styled: Option<Rgb>, bg: Rgb, pal: &Palette) -> Rgb {
    match styled {
        Some(fg) if colour::ratio(fg, bg) >= pal.min_contrast => fg,
        _ => colour::contrast(bg),
    }
}

/// How long the picker waits for the desktop's answer before going with
/// the defaults: a portal that's running answers in a millisecond or two.
pub const DESKTOP_WAIT: Duration = Duration::from_millis(20);

/// Asks the desktop how apps should look, on a thread, so the answer
/// arrives while the display connection is being set up. High contrast
/// follows the desktop whatever `appearance` says, so this always asks.
///
/// The socket is connected here, on the calling thread (a few
/// microseconds), so the thread only talks over a descriptor it was given:
/// nothing it does needs more than the program keeps after start-up.
pub fn ask_desktop(knobs: &Knobs) -> mpsc::Receiver<Looks> {
    let (tx, rx) = mpsc::channel();
    if knobs.no_portal {
        // tx is dropped: the answer is "none", at once.
        return rx;
    }
    if let Some(bus) = crate::dbus::connect_session() {
        // If no thread can be had, tx is dropped and the answer is "none".
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = tx.send(crate::dbus::desktop_looks(bus, Duration::from_millis(250)));
        });
    }
    rx
}

/// The desktop's answer, waiting at most until `DESKTOP_WAIT` after `asked`.
pub fn desktop_answer(answer: &mpsc::Receiver<Looks>, asked: Instant) -> Option<Looks> {
    answer
        .recv_timeout(DESKTOP_WAIT.saturating_sub(asked.elapsed()))
        .ok()
}

/// Settings from the environment that override the desktop and rules.toml,
/// for testing and for desktops that answer wrongly or slowly.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Knobs {
    /// `BROWSER_PICKER_PORTAL=off`: don't ask the desktop portal at all.
    pub no_portal: bool,
    /// `BROWSER_PICKER_APPEARANCE=light|dark|auto`.
    pub appearance: Option<Appearance>,
    /// `BROWSER_PICKER_HIGH_CONTRAST=1|0`.
    pub high_contrast: Option<bool>,
    /// `BROWSER_PICKER_TEXT_SCALE=1.25`, in place of the desktop's.
    pub text_scale: Option<f64>,
}

impl Knobs {
    pub fn from_env() -> Knobs {
        Knobs::read(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
    }

    /// Unknown values are reported and ignored.
    pub fn read(get: impl Fn(&str) -> Option<String>) -> Knobs {
        let bad = |k: &str, v: &str, want: &str| {
            eprintln!(
                "browser-picker: ignoring {k}={}: expected {want}",
                crate::quote::repr(v)
            );
        };
        let mut knobs = Knobs::default();
        if let Some(v) = get("BROWSER_PICKER_PORTAL") {
            match v.as_str() {
                "off" | "0" => knobs.no_portal = true,
                "on" | "1" => {}
                _ => bad("BROWSER_PICKER_PORTAL", &v, "on or off"),
            }
        }
        if let Some(v) = get("BROWSER_PICKER_APPEARANCE") {
            knobs.appearance = match v.as_str() {
                "auto" => Some(Appearance::Auto),
                "light" => Some(Appearance::Light),
                "dark" => Some(Appearance::Dark),
                _ => {
                    bad("BROWSER_PICKER_APPEARANCE", &v, "auto, light or dark");
                    None
                }
            };
        }
        if let Some(v) = get("BROWSER_PICKER_HIGH_CONTRAST") {
            knobs.high_contrast = match v.as_str() {
                "1" | "on" => Some(true),
                "0" | "off" => Some(false),
                _ => {
                    bad("BROWSER_PICKER_HIGH_CONTRAST", &v, "1 or 0");
                    None
                }
            };
        }
        if let Some(v) = get("BROWSER_PICKER_TEXT_SCALE") {
            knobs.text_scale = v.parse::<f64>().ok().filter(|f| f.is_finite() && *f > 0.0);
            if knobs.text_scale.is_none() {
                bad("BROWSER_PICKER_TEXT_SCALE", &v, "a number such as 1.25");
            }
        }
        knobs
    }

    /// The desktop's answer with the knobs laid over it.
    pub fn over(&self, looks: Option<Looks>) -> Option<Looks> {
        if self.high_contrast.is_none() && self.text_scale.is_none() {
            return looks;
        }
        let mut l = looks.unwrap_or_default();
        if let Some(h) = self.high_contrast {
            l.high_contrast = h;
        }
        if self.text_scale.is_some() {
            l.text_scale = self.text_scale;
        }
        Some(l)
    }
}

pub fn choose_palette(appearance: Appearance, looks: Option<Looks>) -> Palette {
    choose_palette_from(appearance, "rules.toml", looks)
}

pub fn choose_palette_from(appearance: Appearance, source: &str, looks: Option<Looks>) -> Palette {
    let desktop = looks.unwrap_or_default();
    let (dark, why) = match (appearance, desktop.colour_scheme) {
        (Appearance::Light, _) => (false, source),
        (Appearance::Dark, _) => (true, source),
        (Appearance::Auto, None) => (false, "desktop didn't say"),
        (Appearance::Auto, Some(c)) => (c == 1, "desktop"),
    };
    let pal = match (dark, desktop.high_contrast) {
        (false, false) => LIGHT,
        (true, false) => DARK,
        (false, true) => HIGH_LIGHT,
        (true, true) => HIGH_DARK,
    };
    trace::mark(&format!(
        "appearance: {} ({why}){}",
        if dark { "dark" } else { "light" },
        if desktop.high_contrast {
            ", high contrast"
        } else {
            ""
        }
    ));
    pal
}

/// The scale for the desktop's text-scaling factor, with the rounding
/// FLTK gives `Xft.dpi / 96` on X11, so that the picker is the same size
/// either way: under 1.1 is 1 (`None`), 1.8 to 2.2 is 2, at most 10.
pub fn text_scale(factor: Option<f64>) -> Option<f32> {
    let f = factor? as f32;
    if f < 1.1 {
        None
    } else if f > 1.8 && f < 2.2 {
        Some(2.0)
    } else {
        Some(f.min(10.0))
    }
}

/// Under native Wayland, FLTK uses only the display's whole-number scale
/// and ignores the desktop's text size (on X11 it reads it from
/// `Xft.dpi`), so scale the picker by it here. FLTK_SCALING_FACTOR still
/// multiplies on top.
pub fn apply_text_scale(backend: Backend, looks: Option<Looks>) {
    let desktop = looks.and_then(|l| l.text_scale);
    if backend != Backend::Wayland {
        trace::mark(&format!(
            "text scale: desktop {desktop:?}, left to Xft.dpi on X11"
        ));
        return;
    }
    let Some(f) = text_scale(desktop) else {
        trace::mark(&format!("text scale: desktop {desktop:?}, none to apply"));
        return;
    };
    let screens = app::screen_count();
    for n in 0..screens {
        app::set_screen_scale(n, app::screen_scale(n) * f);
    }
    trace::mark(&format!(
        "text scale {f} on {screens} screen(s), now {:?}",
        (0..screens).map(app::screen_scale).collect::<Vec<_>>()
    ));
}

/// Half way between two colours.
pub fn blend(a: Rgb, b: Rgb) -> Rgb {
    let mid = |a: u8, b: u8| a.midpoint(b);
    (mid(a.0, b.0), mid(a.1, b.1), mid(a.2, b.2))
}

pub fn col(c: Rgb) -> Color {
    Color::from_rgb(c.0, c.1, c.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_text_is_readable() {
        for (pal, min) in [(LIGHT, 4.5), (DARK, 4.5), (HIGH_LIGHT, 7.0), (HIGH_DARK, 7.0)] {
            for (name, c) in [
                ("text", pal.text),
                ("url_grey", pal.url_grey),
                ("text_grey", pal.text_grey),
                ("error", pal.error),
            ] {
                let r = colour::ratio(c, pal.window);
                assert!(r >= min, "{name}: {r:.2}:1 on {:?}", pal.window);
            }
            for beside in [pal.window, pal.row] {
                assert!(colour::ratio(pal.gold, beside) >= 3.0, "gold rim on {beside:?}");
            }
            assert!(colour::ratio(colour::contrast(pal.row), pal.row) >= min);
        }
    }

    fn answer(looks: Option<Looks>) -> mpsc::Receiver<Looks> {
        let (tx, rx) = mpsc::channel();
        if let Some(l) = looks {
            tx.send(l).unwrap();
        } else {
            // A desktop that doesn't answer in time.
            std::mem::forget(tx);
        }
        rx
    }

    fn looks(colour_scheme: Option<u32>, high_contrast: bool) -> Option<Looks> {
        Some(Looks {
            colour_scheme,
            high_contrast,
            text_scale: None,
        })
    }

    #[test]
    fn appearance_follows_rules_toml_then_the_desktop() {
        use Appearance::*;
        let now = Instant::now;
        let cases = [
            (Auto, looks(Some(1), false), DARK),
            (Auto, looks(Some(2), false), LIGHT),
            (Auto, looks(Some(0), false), LIGHT),
            (Auto, looks(None, false), LIGHT),
            (Auto, None, LIGHT),
            // rules.toml beats the desktop's light or dark...
            (Light, looks(Some(1), false), LIGHT),
            (Dark, looks(Some(2), false), DARK),
            (Dark, None, DARK),
            // ...but high contrast always follows the desktop.
            (Auto, looks(Some(1), true), HIGH_DARK),
            (Auto, looks(None, true), HIGH_LIGHT),
            (Light, looks(Some(1), true), HIGH_LIGHT),
            (Dark, looks(Some(2), true), HIGH_DARK),
        ];
        for (appearance, desktop, want) in cases {
            let got = choose_palette(appearance, desktop_answer(&answer(desktop), now()));
            assert_eq!(got, want, "{appearance:?} with {desktop:?}");
        }
        let t = Instant::now();
        assert_eq!(desktop_answer(&answer(None), t), None);
        assert!(t.elapsed() < DESKTOP_WAIT + Duration::from_millis(50));
    }

    #[test]
    fn knobs_come_from_the_environment_and_override_the_desktop() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
        };
        assert_eq!(Knobs::read(env(&[])), Knobs::default());
        let k = Knobs::read(env(&[
            ("BROWSER_PICKER_PORTAL", "off"),
            ("BROWSER_PICKER_APPEARANCE", "dark"),
            ("BROWSER_PICKER_HIGH_CONTRAST", "1"),
            ("BROWSER_PICKER_TEXT_SCALE", "1.25"),
        ]));
        let want = Knobs {
            no_portal: true,
            appearance: Some(Appearance::Dark),
            high_contrast: Some(true),
            text_scale: Some(1.25),
        };
        assert_eq!(k, want);
        // Nonsense is ignored, not half-applied.
        let k = Knobs::read(env(&[
            ("BROWSER_PICKER_PORTAL", "maybe"),
            ("BROWSER_PICKER_APPEARANCE", "purple"),
            ("BROWSER_PICKER_HIGH_CONTRAST", "yes please"),
            ("BROWSER_PICKER_TEXT_SCALE", "-2"),
        ]));
        assert_eq!(k, Knobs::default());

        // Laid over the desktop's answer, or over no answer.
        let desktop = looks(Some(1), true).map(|mut l| {
            l.text_scale = Some(1.5);
            l
        });
        let k = Knobs {
            high_contrast: Some(false),
            text_scale: Some(1.0),
            ..Knobs::default()
        };
        let got = k.over(desktop).unwrap();
        assert_eq!(
            (got.colour_scheme, got.high_contrast, got.text_scale),
            (Some(1), false, Some(1.0))
        );
        let got = Knobs {
            high_contrast: Some(true),
            ..Knobs::default()
        }
        .over(None)
        .unwrap();
        assert!(got.high_contrast);
        assert_eq!(Knobs::default().over(None), None);
        // The environment's appearance beats the desktop's.
        assert_eq!(
            choose_palette_from(Appearance::Light, "env", looks(Some(1), false)),
            LIGHT
        );
    }

    #[test]
    fn text_scale_rounds_as_fltk_does_for_xft_dpi() {
        let cases = [
            (None, None),
            (Some(0.8), None),
            (Some(1.0), None),
            (Some(1.05), None),
            (Some(1.25), Some(1.25)),
            (Some(1.5), Some(1.5)),
            (Some(1.9), Some(2.0)),
            (Some(2.5), Some(2.5)),
            (Some(40.0), Some(10.0)),
        ];
        for (factor, want) in cases {
            assert_eq!(text_scale(factor), want, "{factor:?}");
        }
    }

    #[test]
    fn styled_fg_is_kept_where_it_reads() {
        let (black, white) = ((0, 0, 0), (255, 255, 255));
        let green = (0x10, 0xb9, 0x81); // black 8.3:1, white 2.5:1
        let (firebrick, pink) = ((0xb2, 0x22, 0x22), (0xff, 0xcc, 0xcc)); // 4.7:1
        assert_eq!(row_fg(Some(black), LIGHT.row, &LIGHT), black);
        // Set for the light row, unreadable on the dark one.
        assert_eq!(row_fg(Some(black), DARK.row, &DARK), white);
        assert_eq!(row_fg(Some(white), green, &LIGHT), black);
        assert_eq!(row_fg(Some(pink), firebrick, &LIGHT), pink);
        // High contrast asks more of it.
        assert_eq!(row_fg(Some(pink), firebrick, &HIGH_LIGHT), white);
        assert_eq!(row_fg(None, DARK.row, &DARK), white);
    }
}
