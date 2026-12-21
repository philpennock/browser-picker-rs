#!/bin/sh
# Scan the working tree and history for terms that must not be published.
#
#   tools/hygiene-scan.sh [revision-range]
#
# The terms are not in the repository (listing them would publish them).
# Put them, one extended regex per line, in an untracked file:
#
#   .git/info/hygiene-terms        (default; never committed)
#   HYGIENE_TERMS=/path/to/file    (overrides it)
#
# Blank lines and lines starting with # are ignored; matching ignores case.
# Checked: tracked and untracked (not ignored) files in the working tree,
# then every commit message and patch reachable from HEAD, or in the
# revision range given (such as origin/main..HEAD). Author and committer
# fields are not checked. Exits 1 if anything matched, 2 if there are no
# terms to check.
set -eu

top=$(git rev-parse --show-toplevel)
cd "$top"
terms=${HYGIENE_TERMS:-$(git rev-parse --git-path info/hygiene-terms)}
range=${1:-HEAD}

if [ ! -s "$terms" ]; then
	echo "hygiene-scan: no terms in $terms; nothing checked" >&2
	exit 2
fi

patterns=$(mktemp)
trap 'rm -f "$patterns"' EXIT
grep -v -e '^[[:space:]]*#' -e '^[[:space:]]*$' "$terms" >"$patterns" || true
if [ ! -s "$patterns" ]; then
	echo "hygiene-scan: $terms has only comments; nothing checked" >&2
	exit 2
fi

found=0

echo "== working tree"
if git grep -n -I -i -E --untracked -f "$patterns" -- . ':!target*'; then
	found=1
fi

echo "== history ($range): messages and patches"
# One line per match, prefixed with the commit it came from.
if git log -p --no-color --format='commit %H%n%B' "$range" -- |
	awk -v pf="$patterns" '
		BEGIN { while ((getline p < pf) > 0) pats[++n] = tolower(p) }
		/^commit [0-9a-f]+$/ { c = substr($2, 1, 12) }
		{ l = tolower($0); for (i = 1; i <= n; i++) if (l ~ pats[i]) { print c ": " $0; hit = 1; break } }
		END { exit !hit }'; then
	found=1
fi

if [ "$found" -ne 0 ]; then
	echo "hygiene-scan: matches found (above)" >&2
	exit 1
fi
echo "hygiene-scan: clean ($(wc -l <"$patterns") terms)"
