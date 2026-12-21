# Contributing

Thanks for looking. browser-picker is small on purpose: fast to start,
few dependencies, careful with links. Read
[docs/MAINTAINING.md](docs/MAINTAINING.md) before changing start-up,
launching, logging or anything that handles a link; it explains the
constraints and the tests that hold them.

## Before you send a change

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo clippy --locked --no-default-features --features wayland --all-targets -- -D warnings
```

If you touched the window, input, launching or start-up, also run the
window tests (see "Development" in the [README](README.md#development));
they skip themselves unless asked for. If you touched start-up, include
before/after timings from `tools/bench.sh` on release builds.

- Add a test for each fix or feature, and check that it fails without
  your change.
- After an intended change to `--explain`, `--list` or error output,
  re-record the golden files with
  `BROWSER_PICKER_BLESS=1 cargo test --test golden` and include the diff.
- Use invented names in examples and tests (profiles Work, Personal,
  Social, Guest; `example.com` domains). Don't include real people,
  organisations or details of your own setup.
- British spelling in prose and identifiers; `cargo fmt` (width 110).
- New shared-library dependencies need a strong case: see
  docs/MAINTAINING.md.

## Licence

Unless you say otherwise, any contribution you submit for inclusion in
this work, as defined in the Apache-2.0 licence, is dual-licensed under
MIT OR Apache-2.0, without any additional terms or conditions.
