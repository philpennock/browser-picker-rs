# Releasing

Releases go to crates.io from GitHub Actions
([`.github/workflows/release.yml`](../.github/workflows/release.yml)) using
crates.io **Trusted Publishing**: the workflow proves who it is with
GitHub's OIDC token and gets a crates.io token that lasts only for the
job. No API token is stored in GitHub.

## One-time setup

1. **Check the actions are pinned and current.** The workflows pin each
   action to a commit hash, with its version in a comment. To update
   them, holding back releases less than 5 days old:

   ```bash
   pinact run --update --min-age 5
   ```

   Then `zizmor --offline --persona=pedantic .github/workflows/` should
   report nothing (see [MAINTAINING.md](MAINTAINING.md#github-actions-workflows)).

2. **Publish the first version by hand.** Trusted Publishing is configured
   per crate, so the crate has to exist first. On crates.io, under
   Account Settings → API Tokens, create a token with only the
   `publish-new` scope, limited to the crate name `browser-picker`, with a
   short expiry. Then, from a clean checkout of the release commit:

   ```bash
   cargo publish --locked
   ```

   (It asks for the token, or reads `CARGO_REGISTRY_TOKEN`.) Revoke the
   token straight afterwards.

3. **Trust the workflow on crates.io.** On the crate's page: Settings →
   Trusted Publishing → add a GitHub publisher with repository owner
   `philpennock`, repository `browser-picker-rs`, workflow filename
   `release.yml`, and environment `release`.

4. **Guard it on GitHub.** Under Settings → Environments, create `release`
   with yourself as a required reviewer, and limit its deployments to tags
   matching `v*`. Add a tag ruleset so only you can create `v*` tags.

With those, a publish needs a tag only you can push and an approval only
you can give, and nothing long-lived exists to leak.

## Each release

Between releases, `Cargo.toml` carries the next version with a `-dev`
suffix (such as `0.2.1-dev`), so a development build says so in
`--version`.

1. On an up-to-date `main` with a clean tree, already pushed and with CI
   green (the push in step 2 runs no CI), see which version a release
   would get:

   ```bash
   task version:show
   ```

   If that prints a reminder about the README images, see
   [README images](#readme-images) before going on. Then:

   ```bash
   task release:commits-and-tag
   ```

   That runs `task release:preflight` (hygiene scan over all history,
   formatting, lints, tests, `cargo publish --dry-run`), then sets the
   version in `Cargo.toml` and `Cargo.lock` and commits, makes a signed
   tag `vX.Y.Z` (your editor opens on the tag message), and commits the
   next `-dev` version, with `[ci skip]` in that commit's body. **It
   pushes nothing.** By default a `-dev`
   version releases without its suffix; add `BUMP=minor`, `BUMP=major` or
   `BUMP=1.2.3` to choose. `SIGN=false` makes an unsigned annotated tag.
   If this clone has no hygiene terms list, the scan checks nothing: it
   warns, and preflight warns again at the end, but goes on. Add
   `HYGIENE_STRICT=1` to stop there instead.

   Without Task: set `version` in `Cargo.toml`, run
   `cargo update --workspace --offline` so `Cargo.lock` follows, commit,
   and `git tag -s v0.2.0 -m "github.com/philpennock/browser-picker-rs Version 0.2.0"`.

2. Look it over, then push `main` and the tag, in separate pushes (the
   task prints these with the real version):

   ```bash
   git show --stat v0.2.0
   ```

   ```bash
   git push origin main
   ```

   ```bash
   git push origin v0.2.0
   ```

   The first push runs no CI, because its last commit says `[ci skip]`.
   That covers every commit in the push, the release commit included. The
   tag points at the release commit, which doesn't say it, so the second
   push starts the release workflow, and that tests before it publishes.

3. Approve the `release` deployment in the Actions tab. The workflow checks
   the tag matches `Cargo.toml`, runs the tests, and publishes.

### README images

The README shows the picker in [`picker-light.png`](picker-light.png) and
[`picker-dark.png`](picker-dark.png). `task version:show`, and
`task release:preflight` at its end, list the commits that touched the
picker's code since those were last committed. That is only a reminder:
if none of them changed how the picker looks (colours, contrast, hint
text, layout), carry on. If one did, retake both, look at them, and get
them onto `main` before the release:

```bash
task readme:images
```

It draws invented profiles on a private display, so nothing of yours is in
the pictures, then shrinks them with `oxipng -o max`
(`cargo install --locked oxipng`). The browsers' icons come from the ones
installed on your machine, as packages or snaps; for any that aren't, it
downloads their package once (95 to 160 MB each) and keeps the icons in
`~/.cache/browser-picker/readme-icons`. crates.io shows the images from
`main`, so a fix after a release still reaches its page.

Agents: when the maintainer is about to release, run
`tools/readme-images.sh check` and pass on what it says before giving the
release commands.

### Looking before tagging

A version on crates.io can be yanked, but never replaced or deleted, so
look before tagging (`task release:preflight` runs these and more):

```bash
tools/hygiene-scan.sh
cargo package --locked --list --target-dir /tmp/pkg-target
cargo publish --locked --dry-run --target-dir /tmp/pkg-target
```

Give the packaging commands a `--target-dir` of their own: otherwise they
leave the packaged build at `target/debug/browser-picker`, where later
`cargo build` and `cargo test` won't replace it (see
[MAINTAINING.md](MAINTAINING.md#build-notes)).
