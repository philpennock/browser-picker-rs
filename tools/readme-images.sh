#!/bin/bash
# The README's pictures of the picker, docs/picker-light.png and -dark.png.
#
#   tools/readme-images.sh check        list picker changes since they were taken
#   tools/readme-images.sh take [BIN]   take both again, with BIN
#                                       (default target/release/browser-picker)
#
# check is a reminder, not a test: it can't tell whether a change shows, so
# it always exits 0.
#
# take shows a made-up set of browsers from a throwaway home directory, on
# a private display, so nothing of yours gets into the pictures except the
# browsers' own icons, which aren't ours to keep in this repository. They
# come from the browsers installed here; for each one that isn't, its Debian
# package is downloaded (95 to 160 MB) and only the icons kept, in
# ~/.cache/browser-picker/readme-icons (or under $XDG_CACHE_HOME), so that
# `cargo clean` or a new clone doesn't mean downloading them again. Delete
# that directory to fetch newer ones.
# Needs Xvfb, openbox, xdotool, xprop, ImageMagick and oxipng, and to
# download, curl and dpkg-deb.
set -euo pipefail

top=$(git rev-parse --show-toplevel)
cd "$top"
images=(docs/picker-light.png docs/picker-dark.png)
case ${XDG_CACHE_HOME:-} in
/*) cache=$XDG_CACHE_HOME ;;
*) cache=$HOME/.cache ;; # the XDG spec says to ignore a relative path
esac
downloads=$cache/browser-picker/readme-icons

check() {
	local taken changes
	taken=$(git log -1 --format=%H -- "${images[@]}")
	changes=$(git log --format='    %h %s' "$taken..HEAD" -- src/picker.rs src/picker)
	[ -n "$changes" ] || return 0
	cat >&2 <<-END
		REMINDER: the picker's code has changed since the README images were taken:
		$changes
		  If any of that shows (colours, contrast, hint text, layout), retake them
		  before releasing: task readme:images (docs/release.md).
	END
}

# newest_deb PACKAGES_URL PACKAGE: the newest version's path in an apt index
newest_deb() {
	curl -fsS --compressed "$1" | { case $1 in *.gz) gunzip ;; *) cat ;; esac; } |
		awk -v p="$2" '/^Package:/ { k = ($2 == p) } k && /^Filename:/ { print $2 }' |
		sort -V | tail -n 1
}

# copy_icons ICON ROOT PATTERN THEME_DIR: into a hicolor theme directory.
# SIZE in the pattern stands for the size. Fails if there's none worth using.
copy_icons() {
	local icon=$1 root=$2 pattern=$3 theme=$4 size file found=""
	for size in 16 24 32 48 64 128 256; do
		file=$root/${pattern//SIZE/$size}
		[ -s "$file" ] || continue # not every browser has every size
		mkdir -p "$theme/${size}x$size/apps"
		cp "$file" "$theme/${size}x$size/apps/$icon.png"
		[ "$size" -lt 24 ] || found=1 # the picker draws at 24
	done
	[ -n "$found" ]
}

# get_icons ICON REPO_URL INDEX PACKAGE PATTERN: from the browser installed
# here (as a package or a snap), else from its Debian package.
get_icons() {
	local icon=$1 repo=$2 index=$3 package=$4 pattern=$5 root from file
	local in_theme=icons/hicolor/SIZExSIZE/apps/$icon.png
	for root in / "/snap/$icon/current"; do
		for from in "$pattern" "usr/local/share/$in_theme" "usr/share/$in_theme"; do
			if copy_icons "$icon" "${root%/}" "$from" "$theme"; then
				echo "$icon: icons from ${root%/}/${from//SIZE/*}" >&2
				return
			fi
		done
	done
	if copy_icons "$icon" "$downloads/$icon" "$pattern" "$theme"; then
		echo "$icon: icons downloaded earlier, from $downloads/$icon" >&2
		return
	fi
	echo "$icon: not installed here, downloading its package for the icons" >&2
	file=$(newest_deb "$repo/$index" "$package")
	[ -n "$file" ] || { echo "readme-images: no $package in $repo" >&2; return 1; }
	curl -fsS -o "$work/$icon.deb" "$repo/$file"
	mkdir "$work/$icon"
	dpkg-deb --fsys-tarfile "$work/$icon.deb" |
		tar -x -C "$work/$icon" --wildcards "./${pattern//SIZE/*}"
	copy_icons "$icon" "$work/$icon" "$pattern" "$theme" ||
		{ echo "readme-images: no usable icon in $package" >&2; return 1; }
	# Only now, so that a failed download never leaves a half-filled cache.
	mkdir -p "$downloads"
	cp -R "$work/$icon" "$downloads/"
}

get_all_icons() {
	local pids=() pid
	local logo=product_logo_SIZE.png
	theme=$home/.local/share/icons/hicolor
	get_icons vivaldi https://repo.vivaldi.com/archive/deb \
		dists/stable/main/binary-amd64/Packages.gz vivaldi-stable "opt/vivaldi/$logo" & pids+=($!)
	get_icons google-chrome https://dl.google.com/linux/chrome/deb \
		dists/stable/main/binary-amd64/Packages.gz google-chrome-stable "opt/google/chrome/$logo" & pids+=($!)
	get_icons brave-browser https://brave-browser-apt-release.s3.brave.com \
		dists/stable/main/binary-amd64/Packages.gz brave-browser "opt/brave.com/brave/$logo" & pids+=($!)
	get_icons opera https://deb.opera.com/opera-stable \
		dists/stable/non-free/binary-amd64/Packages.gz opera-stable \
		usr/share/icons/hicolor/SIZExSIZE/apps/opera.png & pids+=($!)
	# Its hicolor icons are links to these.
	get_icons firefox https://packages.mozilla.org/apt \
		dists/mozilla/main/binary-amd64/Packages firefox \
		usr/lib/firefox/browser/chrome/icons/default/defaultSIZE.png & pids+=($!)
	for pid in "${pids[@]}"; do wait "$pid"; done
}

# chromium_profiles CONFIG_DIR DIR=NAME...
chromium_profiles() {
	local dir=$home/.config/$1 pair json=""
	shift
	for pair in "$@"; do
		mkdir -p "$dir/${pair%%=*}"
		json="$json${json:+, }\"${pair%%=*}\": {\"name\": \"${pair#*=}\"}"
	done
	echo "{\"profile\": {\"info_cache\": {$json}}}" >"$dir/Local State"
}

make_home() {
	local command
	home=$work/home
	mkdir -p "$home/bin" "$home/.config/browser-picker"
	for command in vivaldi google-chrome brave-browser opera firefox; do
		printf '#!/bin/sh\nexit 0\n' >"$home/bin/$command"
		chmod +x "$home/bin/$command"
	done
	chromium_profiles vivaldi Default=Work "Profile 1=Personal"
	chromium_profiles google-chrome Default=Consulting "Profile 1=Guest"
	chromium_profiles BraveSoftware/Brave-Browser Default=Personal
	chromium_profiles opera Default=
	mkdir -p "$home/.mozilla/firefox/social"
	printf '[Profile0]\nName=Social\nIsRelative=1\nPath=social\nDefault=1\n' >"$home/.mozilla/firefox/profiles.ini"
	cat >"$home/.config/browser-picker/rules.toml" <<-'END'
		order = ["vivaldi/Work", "chrome/Consulting", "vivaldi/Personal", "chrome/Guest", "brave/Personal", "opera/Default", "firefox/Social"]

		[style."vivaldi/Work"]
		bg = "#10B981"
		key = "w"

		[style."chrome/Consulting"]
		bg = "#0bd"
		key = "c"

		[style."firefox/Social"]
		bg = "firebrick"
		fg = "white"
		key = "x"
	END
}

# shoot BIN APPEARANCE: runs on the private display
shoot() {
	local pid window="" png=$work/$2.png
	env -i HOME="$home" PATH="$home/bin:/usr/bin:/bin" DISPLAY="$DISPLAY" LANG=C.UTF-8 \
		BROWSER_PICKER_FOREGROUND=1 BROWSER_PICKER_PORTAL=off BROWSER_PICKER_APPEARANCE="$2" \
		"$1" --ask https://example.org/some/page &
	pid=$!
	for _ in $(seq 300); do # the first run may build font caches
		window=$(xdotool search --onlyvisible --pid "$pid" 2>/dev/null | tail -n 1) || true
		[ -z "$window" ] || break
		sleep 0.1
	done
	[ -n "$window" ] || { echo "readme-images: no picker window appeared" >&2; kill "$pid"; return 1; }
	sleep 1 # let it finish drawing
	import -window "$window" "$png"
	kill "$pid"
	wait "$pid" 2>/dev/null || true
	convert "$png" -strip "$png"
	oxipng -q -o max --strip safe "$png"
	cp "$png" "docs/picker-$2.png"
}

take() {
	local bin tool
	bin=$(realpath "${1:-target/release/browser-picker}")
	for tool in "$bin" xdotool import convert oxipng; do
		command -v "$tool" >/dev/null || { echo "readme-images: missing: $tool" >&2; exit 69; }
	done
	"$bin" --version
	work=$(mktemp -d)
	trap 'rm -rf "$work"' EXIT
	make_home
	get_all_icons
	export work home
	export -f shoot
	# shellcheck disable=SC2016 # expanded by the inner shell
	tools/with-xvfb.sh bash -euc 'shoot "$1" light; shoot "$1" dark' - "$bin"
	ls -l "${images[@]}"
	echo "Look at both, then commit them."
}

case ${1:-} in
check) check ;;
take) shift; take "$@" ;;
*) echo "usage: $0 check | take [BIN]" >&2; exit 2 ;;
esac
