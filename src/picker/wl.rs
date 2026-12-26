//! Activation tokens on native Wayland, so the browser's window can come
//! forward, and which key was pressed. On X11, and in the X11-only build, there are none to handle.

#[cfg(feature = "wayland")]
use std::ffi::c_void;

#[cfg(feature = "wayland")]
use fltk::app;
#[cfg(feature = "wayland")]
use fltk::prelude::*;
use fltk::window::Window;

use crate::launch::TokenEnv;

/// Activation on native Wayland: set up after the first frame.
#[derive(Default)]
pub struct Wl {
    #[cfg(feature = "wayland")]
    pub activation: Option<&'static crate::activation::Activation>,
    /// Whether we presented the token we were started with.
    used_token: bool,
}

impl Wl {
    /// The evdev code of the key that FLTK is telling us about, `back` if
    /// for the second time.
    #[cfg_attr(not(feature = "wayland"), allow(unused_variables))]
    pub fn key_code(&self, back: bool) -> Option<u32> {
        #[cfg(feature = "wayland")]
        return self.activation?.key_code(back);
        #[cfg(not(feature = "wayland"))]
        None
    }

    #[cfg_attr(not(feature = "wayland"), allow(unused_variables))]
    pub fn token_for(&self, win: &Window) -> TokenEnv {
        #[cfg(feature = "wayland")]
        if let Some(a) = self.activation
            && let Some(t) = a.new_token(wl_surface(win))
        {
            return TokenEnv::Token(t);
        }
        if self.used_token {
            TokenEnv::Clear
        } else {
            TokenEnv::Inherit
        }
    }
}

#[cfg(feature = "wayland")]
fn wl_surface(win: &Window) -> *mut c_void {
    unsafe extern "C" {
        /// cfltk: a window's handle to its `wl_surface` under Wayland.
        fn resolve_raw_handle(handle: *mut c_void) -> *mut c_void;
    }
    // SAFETY: the window is shown, so its handle is a live wld_window.
    unsafe { resolve_raw_handle(win.raw_handle()) }
}

/// Presents any token we were started with, and gets ready to make new ones.
#[cfg(feature = "wayland")]
pub fn wayland_activation(win: &Window) -> Wl {
    let Some(a) = crate::activation::Activation::connect(app::display()) else {
        return Wl::default();
    };
    let inbound = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    Wl {
        activation: Some(a),
        used_token: !inbound.is_empty() && a.activate(&inbound, wl_surface(win)),
    }
}
