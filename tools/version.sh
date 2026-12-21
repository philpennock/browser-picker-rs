#!/bin/bash
# The crate's version, for the release tasks in Taskfile.yaml.
#
#   tools/version.sh current            version in Cargo.toml
#   tools/version.sh next [BUMP]        version to release next
#   tools/version.sh dev VERSION        development version after VERSION
#   tools/version.sh write VERSION      set it in Cargo.toml and Cargo.lock
#
# BUMP is auto (default), patch, minor, major, or an explicit X.Y.Z.
# auto: a -dev version releases as itself without the suffix (0.1.1-dev
# gives 0.1.1); a version never tagged releases as it is (the first
# release); otherwise the patch number goes up.
# The release tags are vX.Y.Z, which .github/workflows/release.yml checks
# against Cargo.toml.
set -euo pipefail

top=$(git rev-parse --show-toplevel)
cd "$top"

current() {
	awk '/^\[/ { pkg = ($0 == "[package]") } pkg && /^version[[:space:]]*=/ {
		gsub(/^version[[:space:]]*=[[:space:]]*"|"[[:space:]]*$/, ""); print; exit }' Cargo.toml
}

semver='^([0-9]+)\.([0-9]+)\.([0-9]+)(-[0-9A-Za-z.-]+)?$'

split() { # sets major minor patch pre
	[[ $1 =~ $semver ]] || { echo "version.sh: not a version: '$1'" >&2; exit 1; }
	major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]} patch=${BASH_REMATCH[3]} pre=${BASH_REMATCH[4]}
}

tagged() { git rev-parse -q --verify "refs/tags/v$1" >/dev/null; }

next() {
	local cur bump
	cur=$(current)
	bump=${1:-auto}
	split "$cur"
	case $bump in
	auto)
		if [ -n "$pre" ]; then echo "$major.$minor.$patch"
		elif ! tagged "$cur"; then echo "$cur"
		else echo "$major.$minor.$((patch + 1))"; fi ;;
	patch)
		if [ -n "$pre" ]; then echo "$major.$minor.$patch"
		else echo "$major.$minor.$((patch + 1))"; fi ;;
	minor)
		if [ -n "$pre" ] && [ "$patch" = 0 ]; then echo "$major.$minor.0"
		else echo "$major.$((minor + 1)).0"; fi ;;
	major)
		if [ -n "$pre" ] && [ "$minor.$patch" = 0.0 ]; then echo "$major.0.0"
		else echo "$((major + 1)).0.0"; fi ;;
	*)
		split "$bump"
		[ -z "$pre" ] || { echo "version.sh: release versions have no suffix: '$bump'" >&2; exit 1; }
		echo "$bump" ;;
	esac
}

write() {
	split "$1"
	local cur locked
	cur=$(current)
	# Only the [package] table's version line.
	awk -v v="$1" '/^\[/ { pkg = ($0 == "[package]") }
		pkg && !done && /^version[[:space:]]*=/ { print "version = \"" v "\""; done = 1; next }
		{ print }' Cargo.toml >Cargo.toml.new
	mv Cargo.toml.new Cargo.toml
	# Moves only this crate's entry in Cargo.lock; dependencies stay put.
	cargo update --workspace --offline --quiet
	[ "$(current)" = "$1" ] || { echo "version.sh: Cargo.toml still says $(current)" >&2; exit 1; }
	locked=$(awk '/^name = "browser-picker"$/ { getline; gsub(/^version = "|"$/, ""); print }' Cargo.lock)
	[ "$locked" = "$1" ] || { echo "version.sh: Cargo.lock still says $locked" >&2; exit 1; }
	echo "version: $cur -> $1" >&2
}

case ${1:-} in
current) current ;;
next) next "${2:-}" ;;
dev) split "${2:?usage: $0 dev VERSION}"; echo "$major.$minor.$((patch + 1))-dev" ;;
write) write "${2:?usage: $0 write VERSION}" ;;
*) sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$0" >&2; exit 2 ;;
esac
