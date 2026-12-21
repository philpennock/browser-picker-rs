---
name: hygiene-scan
description: Check the working tree, commit messages and patches for personal or private terms before pushing browser-picker. Use before every push, and when writing examples, fixtures, tests or commit messages that name profiles, organisations or people.
---

# Public-release hygiene scan

This repository is public. Nothing in it, or in its history, may name
real people, organisations, email addresses or private setups, or hint at
what a particular browser or profile is used for (finance, employer,
health and so on). The rule and the neutral names to use instead are in
[docs/MAINTAINING.md](../../../docs/MAINTAINING.md#hygiene).

## The terms list lives outside the repository

Listing the banned terms in the repo would publish them. They go in an
untracked file, one extended regular expression per line, matched
without regard to case:

- `.git/info/hygiene-terms` (default; inside `.git`, so never committed), or
- the file named by `HYGIENE_TERMS`.

If neither exists, the scan exits 2 and checks nothing. Get the list from
the maintainer, or from wherever your own instructions or memory keep it,
and write it to `.git/info/hygiene-terms`. Never copy it into a tracked
file, a commit message, a PR, or an issue.

## Run it

Before every push (`task hygiene RANGE=origin/main..HEAD`, or plain
`task hygiene` for all history, run the same script):

```sh
tools/hygiene-scan.sh origin/main..HEAD   # what this branch adds
tools/hygiene-scan.sh                     # everything reachable from HEAD
```

It checks tracked and untracked (not ignored) files, then every commit
message and patch in the range. Exit status: 0 clean, 1 matches (printed
with the file or commit), 2 no terms to check.

Run the full-history form at least once per branch: a term added and
then removed in a later commit is still in the history, and pushing it
publishes it. Fix that by rewriting your own branch (amend, or an
interactive rebase done non-interactively with `GIT_SEQUENCE_EDITOR`)
and then pushing with `--force-with-lease`. Never rewrite `main` or
someone else's branch; tell the maintainer instead.

Matches the maintainer has already accepted in old history are fine; the
list should be written so they don't match.

## Beyond the list

A regex can't catch everything. When you add test data or examples,
also read it for:

- names of real employers, clients, projects or colleagues;
- profile names that say what they hold ("Payroll", "Medical"), rather
  than the neutral set;
- real hostnames or internal domains instead of `example.*`;
- paths with real usernames in them.
