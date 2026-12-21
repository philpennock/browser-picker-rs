---
name: package-check
description: Check what browser-picker would publish to crates.io (cargo package, cargo publish --dry-run, the include list, FLTK options for cargo install) without clobbering the development binary. Use when touching Cargo.toml, the include list, cmake/, .cargo/config.toml, or before a release.
---

# Packaging without breaking the dev build

## The trap

`cargo package` and `cargo publish --dry-run` build the packaged copy in
`target/package/browser-picker-X.Y.Z/` but share `target/`, and write
their binary to `target/debug/browser-picker`: the same path as the real
build. The real crate's own unit is still "fresh", so later `cargo build`
and `cargo test` report `Finished` and **don't re-link it**. Every test
using `env!("CARGO_BIN_EXE_browser-picker")` then runs old packaged code.
Touching sources doesn't help.

So always give packaging its own target directory (`task package:check`
does, for the file list and the dry run):

```sh
T=${SCRATCH:-$(mktemp -d)}/pkg-target
cargo package --locked --target-dir "$T"
cargo package --locked --list --target-dir "$T"
cargo publish --locked --dry-run --target-dir "$T"
```

Never run `cargo publish` without `--dry-run`: publishing is the
maintainer's (see docs/release.md).

## Is my binary the packaged one?

Signs: a new feature "doesn't work" by hand while tests seem to pass.

Quickest: build with a fresh stamp and look at it (see CLAUDE.md):

```sh
export BROWSER_PICKER_BUILD_STAMP="pkg-$(date +%s)"
cargo build --locked && target/debug/browser-picker --version
```

A stamp other than the one you just set means a stale binary. Without a
stamp, or to dig further:

```sh
head -c 300 target/debug/browser-picker.d     # paths into target/package/... = packaged
ls -l --time-style=+%T target/debug/browser-picker
nm -C target/debug/browser-picker | grep 'browser_picker::some_new_fn'
```

Fix: `cargo clean -p browser-picker && cargo build`.

CI runs `cargo package` as its last step, so it doesn't hit this.

## What goes in the crate

`Cargo.toml` has an explicit `include` list: sources, the FLTK cmake
options, the example rules, README, licences, `Cargo.lock`. Keep it.
Without it, gitignored build directories such as `target-*` get packed.
Check `cargo package --list` after any change to the layout. Tests and
screenshots deliberately stay out.

## FLTK options and `cargo install`

`.cargo/config.toml` points `CFLTK_TOOLCHAIN` at
`cmake/fltk-options.cmake`, which, among other things, builds FLTK
without libdbus. Cargo reads config from the current directory, not from
the package, so `cargo install browser-picker` from crates.io doesn't get
these options. The README tells users to set `CFLTK_TOOLCHAIN` when
installing the default build from crates.io. To verify a change here, build the unpacked `.crate` from
outside the repository, with and without the variable:

```sh
cd "$(mktemp -d)" && tar xf "$T/package/browser-picker-"*.crate && cd browser-picker-*/
CFLTK_TOOLCHAIN=$PWD/cmake/fltk-options.cmake \
  cargo build --release --target-dir "$T/wl"
ldd "$T/wl/release/browser-picker" | grep -c dbus    # expect 0
```

CMake reads the toolchain file only when FLTK's build directory is first
configured. After editing it, run `cargo clean -p fltk-sys`.

## Checking the library count

The attack-surface rule is "no new shared libraries". After any
dependency or feature change, compare `ldd target/release/browser-picker |
wc -l` (and `| grep dbus` for the default build) against `main`, for
both builds.
