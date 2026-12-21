# Releasing

Releases go to crates.io from GitHub Actions
([`.github/workflows/release.yml`](.github/workflows/release.yml)) using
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

   Then `zizmor --offline .github/workflows` should report nothing.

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

1. Update `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock`
   follows, and commit.
2. Tag the commit and push the tag:

   ```bash
   git tag -s v0.2.0 -m v0.2.0
   ```

   ```bash
   git push origin v0.2.0
   ```

3. Approve the `release` deployment in the Actions tab. The workflow checks
   the tag matches `Cargo.toml`, runs the tests, and publishes.

A version on crates.io can be yanked, but never replaced or deleted, so
look before tagging:

```bash
tools/hygiene-scan.sh
cargo package --locked --list --target-dir /tmp/pkg-target
cargo publish --locked --dry-run --target-dir /tmp/pkg-target
```

Give the packaging commands a `--target-dir` of their own: otherwise they
leave the packaged build at `target/debug/browser-picker`, where later
`cargo build` and `cargo test` won't replace it (see
[docs/MAINTAINING.md](docs/MAINTAINING.md#build-notes)).
