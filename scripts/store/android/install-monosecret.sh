#!/usr/bin/env bash
# Install pinned Monosecret and 1Password CLI binaries for CI without printing
# any credential. The installer verifies the release archive checksum published
# beside the pinned release asset; no vault value is read here.
set -euo pipefail

if [[ $# -ne 1 ]]; then
	echo "usage: install-monosecret.sh <install-directory>" >&2
	exit 64
fi
install_dir=$1
[[ -n $install_dir ]] || {
	echo "install-monosecret: install directory is required" >&2
	exit 64
}

monosecret_version=0.5.4
monosecret_commit=3412d329b0fa1faa3fd2ef9f2866da2924404c21
installer_sha256=714551a685e0e6a44cd5691be71b1c463e5f7a9831949941f68ce1ee1bea2c05
op_version=2.41.1
installer=$(mktemp "${TMPDIR:-/tmp}/quant-monosecret-installer.XXXXXX")
trap 'rm -f "$installer"' EXIT

curl --fail --location --silent --show-error --retry 3 \
	--output "$installer" \
	"https://raw.githubusercontent.com/ifiokjr/monosecret/${monosecret_commit}/scripts/install.sh"
if command -v sha256sum >/dev/null 2>&1; then
	actual_sha256=$(sha256sum "$installer" | awk '{print $1}')
elif command -v shasum >/dev/null 2>&1; then
	actual_sha256=$(shasum -a 256 "$installer" | awk '{print $1}')
else
	actual_sha256=$(openssl dgst -sha256 "$installer" | awk '{print $NF}')
fi
[[ $actual_sha256 == "$installer_sha256" ]] || {
	echo "install-monosecret: installer checksum mismatch" >&2
	exit 1
}
sh "$installer" \
	--version "v$monosecret_version" \
	--install-dir "$install_dir" \
	--with-op \
	--op-version "$op_version"

actual=$("$install_dir/monosecret" --version)
[[ $actual == "monosecret $monosecret_version" ]] || {
	echo "install-monosecret: installed '$actual', expected monosecret $monosecret_version" >&2
	exit 1
}

op_dir="${XDG_DATA_HOME:-$HOME/.local/share}/monosecret/bin"
[[ -x $op_dir/op ]] || {
	echo "install-monosecret: 1Password CLI was not installed at $op_dir/op" >&2
	exit 1
}
"$op_dir/op" --version | grep -Eq "^${op_version}([.+ -]|$)" || {
	echo "install-monosecret: 1Password CLI is not version $op_version" >&2
	exit 1
}

if [[ -n ${GITHUB_PATH:-} ]]; then
	printf '%s\n%s\n' "$install_dir" "$op_dir" >>"$GITHUB_PATH"
fi
printf 'Installed Monosecret %s and 1Password CLI %s\n' "$monosecret_version" "$op_version"
