//! Finding and loading the rows' icons.

use std::path::{Path, PathBuf};

use fltk::image::SharedImage;
use fltk::prelude::*;

use crate::browsers::ICON_SIZE;
use crate::discover::expand_user;

pub const ICON_BASES: &[&str] = &[
    "~/.local/share/icons",
    "~/.icons",
    "/usr/local/share/icons",
    "/usr/share/icons",
    "~/.local/share/flatpak/exports/share/icons",
    "/var/lib/flatpak/exports/share/icons",
];

/// An icon-theme name looked up in hicolor (PNG sizes nearest first, then
/// scalable SVG), then in a snap of the same name, then /usr/share/pixmaps;
/// or a path to an image file.
pub fn find_icon(spec: &str) -> Option<PathBuf> {
    lookup_icon(spec, ICON_BASES, Path::new("/snap"))
}

pub fn lookup_icon(spec: &str, bases: &[&str], snaps: &Path) -> Option<PathBuf> {
    if spec.contains('/') || spec.starts_with('~') {
        let p = expand_user(spec);
        return p.is_file().then_some(p);
    }
    let mut sizes = vec![ICON_SIZE];
    for s in [32, 48, 64, 128, 256, 22, 16] {
        if !sizes.contains(&s) {
            sizes.push(s);
        }
    }
    let in_hicolor = |root: PathBuf| {
        for sz in &sizes {
            let p = root
                .join(format!("{sz}x{sz}"))
                .join("apps")
                .join(format!("{spec}.png"));
            if p.is_file() {
                return Some(p);
            }
        }
        let p = root.join("scalable").join("apps").join(format!("{spec}.svg"));
        p.is_file().then_some(p)
    };
    // A snap's icons stay inside the snap; its desktop entry names them by
    // path. Only looked at when nothing else matched.
    let snap = snaps.join(spec).join("current/usr/share/icons/hicolor");
    if let Some(p) = bases
        .iter()
        .map(|base| expand_user(base).join("hicolor"))
        .chain([snap])
        .find_map(in_hicolor)
    {
        return Some(p);
    }
    let p = Path::new("/usr/share/pixmaps").join(format!("{spec}.png"));
    p.is_file().then_some(p)
}

pub fn load_icon(spec: &str) -> Option<SharedImage> {
    let path = find_icon(spec)?;
    let mut img = SharedImage::load(&path).ok()?;
    if img.w() <= 0 || img.h() <= 0 {
        return None;
    }
    img.scale(ICON_SIZE, ICON_SIZE, true, true);
    Some(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_from_the_theme_then_a_snap_of_the_same_name() {
        let d = tempfile::tempdir().unwrap();
        let put = |rel: &str| {
            let p = d.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
            p
        };
        let theme = d.path().join("icons");
        let snaps = d.path().join("snap");
        let bases = [theme.to_str().unwrap()];
        let in_snap = put("snap/alpha/current/usr/share/icons/hicolor/48x48/apps/alpha.png");
        let small = put("snap/alpha/current/usr/share/icons/hicolor/32x32/apps/alpha.png");
        assert_eq!(
            lookup_icon("alpha", &bases, &snaps),
            Some(small),
            "nearest size first"
        );
        std::fs::remove_file(
            d.path()
                .join("snap/alpha/current/usr/share/icons/hicolor/32x32/apps/alpha.png"),
        )
        .unwrap();
        assert_eq!(lookup_icon("alpha", &bases, &snaps), Some(in_snap));
        let themed = put("icons/hicolor/128x128/apps/alpha.png");
        assert_eq!(
            lookup_icon("alpha", &bases, &snaps),
            Some(themed),
            "the theme wins"
        );
        assert_eq!(lookup_icon("beta", &bases, &snaps), None);
    }
}
