//! Colours as Tk on X11 reads them: `#rgb`, `#rrggbb`, `#rrrgggbbb`,
//! `#rrrrggggbbbb`, or an X11 colour name (case-insensitive).

use crate::x11_colours::X11_COLOURS;

pub type Rgb = (u8, u8, u8);

pub fn parse(s: &str) -> Option<Rgb> {
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let n = match hex.len() {
            3 | 6 | 9 | 12 => hex.len() / 3,
            _ => return None,
        };
        let chan = |i: usize| {
            let v = u32::from_str_radix(&hex[i * n..(i + 1) * n], 16).ok()?;
            // Scale to 8 bits the way X does: the top bits, or a 1-digit
            // value repeated.
            Some(match n {
                1 => (v * 0x11) as u8,
                _ => (v >> (4 * (n - 2))) as u8,
            })
        };
        return Some((chan(0)?, chan(1)?, chan(2)?));
    }
    let name = s.to_lowercase();
    X11_COLOURS
        .binary_search_by(|(n, ..)| (*n).cmp(name.as_str()))
        .ok()
        .map(|i| {
            let (_, r, g, b) = X11_COLOURS[i];
            (r, g, b)
        })
}

/// WCAG relative luminance, 0 (black) to 1 (white).
fn luminance(c: Rgb) -> f64 {
    fn lin(c: u8) -> f64 {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// Black or white, whichever reads better on `bg` (luminance above 0.179
/// gives black).
pub fn contrast(bg: Rgb) -> Rgb {
    if luminance(bg) > 0.179 {
        (0, 0, 0)
    } else {
        (255, 255, 255)
    }
}

/// WCAG contrast ratio, 1 (none) to 21 (black on white).
pub fn ratio(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing() {
        assert_eq!(parse("#10B981"), Some((0x10, 0xb9, 0x81)));
        assert_eq!(parse("#fff"), Some((255, 255, 255)));
        assert_eq!(parse("#123456789"), Some((0x12, 0x45, 0x78)));
        assert_eq!(parse("White"), Some((255, 255, 255)));
        assert_eq!(parse("light blue"), Some((173, 216, 230)));
        assert_eq!(parse("LightBlue"), Some((173, 216, 230)));
        assert_eq!(parse("gray45"), Some((115, 115, 115)));
        assert_eq!(parse("#12345"), None);
        assert_eq!(parse("blu"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn contrast_picks_readable() {
        assert_eq!(contrast((0x10, 0xb9, 0x81)), (0, 0, 0));
        assert_eq!(contrast((0xc6, 0x28, 0x28)), (255, 255, 255));
        assert_eq!(contrast((0xe6, 0xe6, 0xe6)), (0, 0, 0));
    }

    #[test]
    fn contrast_ratios() {
        assert!((ratio((0, 0, 0), (255, 255, 255)) - 21.0).abs() < 1e-9);
        assert_eq!(ratio((9, 9, 9), (9, 9, 9)), 1.0);
        assert!(ratio((0, 0, 0), (0x3a, 0x3a, 0x3a)) < 2.0);
    }
}
