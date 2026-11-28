#!/bin/sh
# Builds the Flatpak bundle of a Linux release archive, for the architecture it
# runs on, into a single .flatpak file that installs with `flatpak install`.
#
#   scripts/build-flatpak.sh <release archive> <bundle>
#
# Wraps the archive's binary and licences with the desktop file, metainfo, and
# icon in packaging/, on the Freedesktop runtime from Flathub, which the bundle
# names so flatpak can fetch it on install. Used by the release-flatpak jobs in
# .github/workflows/ci.yml. Needs flatpak and flatpak-builder.
set -eu

archive=$1
bundle=$2
app=com.andreashdez.golbevy
flathub=https://dl.flathub.org/repo/flathub.flatpakrepo

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "packaging/$app.yml" "packaging/$app.desktop" "packaging/$app.metainfo.xml" \
	"packaging/$app.svg" "$work/"
cp "$archive" "$work/gol-bevy-linux.tar.gz"

flatpak remote-add --user --if-not-exists flathub "$flathub"
flatpak-builder --user --install-deps-from=flathub --force-clean \
	--state-dir="$work/state" --repo="$work/repo" "$work/build" "$work/$app.yml"
flatpak build-bundle --runtime-repo="$flathub" "$work/repo" "$bundle" "$app"
echo "$bundle"
