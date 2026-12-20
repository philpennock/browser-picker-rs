# Extra settings for the FLTK build, passed in by .cargo/config.toml as a
# CMake "toolchain file" (fltk-sys's only hook for FLTK's own options).
# It sets no toolchain: the build stays native.

# The Wayland backend uses D-Bus for one thing: reading the cursor theme
# and size from the desktop portal. Without it, libdecor falls back to
# $XCURSOR_THEME and $XCURSOR_SIZE (both needed), else the default theme
# at size 24. Off: libdbus and its dependencies are left out, and so are
# two blocking D-Bus calls at start-up. (The X11 build never used it.)
set(FLTK_USE_DBUS OFF CACHE BOOL "D-Bus for the cursor theme" FORCE)
