#!/usr/bin/env bash
# Install the pinned LeptosKit CLI release only after checking its SHA-256.
#
# Both production deployment jobs invoke this script so the pinned release URL,
# checksum, archive entry, and repository SDK pin check stay in one place.
set -euo pipefail

fail() {
	printf 'install-leptoskit-cli: %s\n' "$*" >&2
	exit 1
}

if [ "$#" -ne 1 ]; then
	printf 'usage: %s <install-directory>\n' "$0" >&2
	exit 64
fi

destination=$1
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
expected_version=0.5.1
release_url=https://github.com/leptoskit/leptoskit/releases/download/v0.5.1/leptoskit-x86_64-unknown-linux-musl-v0.5.1.tar.gz
release_sha256=436c4c0e5c511fc51cf9bb742703c5672de77754ed1ab204b417b64f3664d36f

version=$(cd "$repo" && python3 scripts/leptoskit_sdk.py version)
if [ "$version" != "$expected_version" ]; then
	fail "repository SDK pin is $version, but the checked CLI release is $expected_version; update the release URL and SHA-256 in $0"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
archive="$tmp/leptoskit.tar.gz"

curl --fail --location --silent --show-error --retry 5 --retry-all-errors \
	--output "$archive" "$release_url"
printf '%s  %s\n' "$release_sha256" "$archive" | sha256sum --check --strict

if ! tar -tzf "$archive" | grep -Fxq 'lk'; then
	fail "release archive does not contain the top-level entry lk"
fi

mkdir -p "$tmp/extract" "$destination"
tar -xzf "$archive" -C "$tmp/extract" lk
install -m 0755 "$tmp/extract/lk" "$destination/lk"

actual=$("$destination/lk" --version)
if [ "$actual" != "leptoskit $version" ]; then
	fail "installed lk reported '$actual', expected 'leptoskit $version'"
fi
printf 'LeptosKit CLI %s verified\n' "$version"
