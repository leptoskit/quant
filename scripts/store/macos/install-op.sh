#!/usr/bin/env bash
# Install the pinned 1Password CLI release only after verifying its SHA-256.
# The archive is allowed to contribute only the `op` binary and `op.sig`.
set -euo pipefail
umask 077

OP_VERSION=2.43.0
OP_SHA256_ARM64=daa3d58fd20852a40607c1f0f7b4e1cc982c266e0894568d7ac3fdc8e70b9a3e
OP_SHA256_AMD64=6ca833956fc1a7f87e957f94285557205f97e0cd741bc0bd8e3cc9e60f24ea7e

fail() {
	printf 'install-op: %s\n' "$*" >&2
	exit 1
}

usage() {
	printf 'usage: %s --bin-dir DIR\n' "$0" >&2
}

reject_multiline() {
	local name=$1 value=$2
	case "$value" in
	*$'\n'*|*$'\r'*) fail "$name must be a single line" ;;
	esac
}

bin_dir=""
while [ "$#" -gt 0 ]; do
	case "$1" in
	--bin-dir)
		[ "$#" -ge 2 ] || {
			usage
			exit 2
		}
		bin_dir=$2
		shift 2
		;;
	-h | --help)
		usage
		exit 0
		;;
	*)
		printf 'install-op: unknown argument %s\n' "$1" >&2
		usage
		exit 2
		;;
	esac
done
reject_multiline "--bin-dir" "$bin_dir"
[ -n "$bin_dir" ] || {
	usage
	exit 2
}

for tool in curl unzip install; do
	command -v "$tool" >/dev/null 2>&1 || fail "required tool $tool is missing"
done

host_arch=$(uname -m)
reject_multiline "host architecture" "$host_arch"
case "$host_arch" in
arm64 | aarch64)
	asset_arch=arm64
	expected_sha256=$OP_SHA256_ARM64
	;;
x86_64 | amd64)
	asset_arch=amd64
	expected_sha256=$OP_SHA256_AMD64
	;;
*)
	fail "unsupported host architecture: $host_arch"
	;;
esac

archive_url="https://cache.agilebits.com/dist/1P/op2/pkg/v${OP_VERSION}/op_darwin_${asset_arch}_v${OP_VERSION}.zip"
tmp=$(mktemp -d "${RUNNER_TEMP:-/tmp}/quant-macos-op.XXXXXX")
trap 'rm -rf "$tmp"' EXIT INT TERM
chmod 700 "$tmp"

archive="$tmp/op.zip"
curl --fail --location --silent --show-error --retry 5 --retry-all-errors \
	--proto '=https' --tlsv1.2 \
	--output "$archive" "$archive_url" ||
	fail "could not download pinned 1Password CLI $OP_VERSION"

verify_sha256() {
	local label=$1 file=$2 expected=$3 actual
	if command -v shasum >/dev/null 2>&1; then
		if ! actual=$(shasum -a 256 "$file" 2>/dev/null); then
			fail "could not compute SHA-256 for $label"
		fi
	elif command -v sha256sum >/dev/null 2>&1; then
		if ! actual=$(sha256sum "$file" 2>/dev/null); then
			fail "could not compute SHA-256 for $label"
		fi
	else
		fail "shasum or sha256sum is required to verify $label"
	fi
	reject_multiline "SHA-256 output for $label" "$actual"
	actual=${actual%%[[:space:]]*}
	printf '%s' "$actual" | grep -Eq '^[0-9a-f]{64}$' ||
		fail "unexpected SHA-256 output for $label"
	[ "$actual" = "$expected" ] ||
		fail "SHA-256 verification failed for $label (expected $expected, got $actual)"
}
verify_sha256 "1Password CLI $OP_VERSION $asset_arch archive" "$archive" "$expected_sha256"

entries="$tmp/entries"
if ! unzip -Z1 "$archive" >"$entries" 2>/dev/null; then
	fail "1Password CLI archive is not a readable zip"
fi
while IFS= read -r entry; do
	case "$entry" in
	op | op.sig) ;;
	"") fail "1Password CLI archive contains an empty entry" ;;
	*) fail "1Password CLI archive contains unexpected entry: $entry" ;;
	esac
done <"$entries"
[ "$(wc -l <"$entries" | tr -d ' ')" = 2 ] ||
	fail "1Password CLI archive must contain exactly op and op.sig"
grep -Fxq 'op' "$entries" || fail "1Password CLI archive is missing op"
grep -Fxq 'op.sig' "$entries" || fail "1Password CLI archive is missing op.sig"

extract="$tmp/extract"
mkdir -p "$extract"
if ! unzip -qq "$archive" op op.sig -d "$extract" >/dev/null 2>&1; then
	fail "could not extract op and op.sig from 1Password CLI archive"
fi
for entry in op op.sig; do
	[ -f "$extract/$entry" ] && [ ! -L "$extract/$entry" ] && [ -s "$extract/$entry" ] ||
		fail "1Password CLI archive did not provide regular file $entry"
done

stage="$tmp/stage"
mkdir -p "$stage"
install -m 0755 "$extract/op" "$stage/op" || fail "could not stage op"
install -m 0644 "$extract/op.sig" "$stage/op.sig" || fail "could not stage op.sig"
if ! staged_version=$("$stage/op" --version 2>/dev/null); then
	fail "could not run the extracted 1Password CLI"
fi
reject_multiline "1Password CLI version" "$staged_version"
[ "$staged_version" = "$OP_VERSION" ] ||
	fail "extracted 1Password CLI reported '$staged_version', expected '$OP_VERSION'"

mkdir -p "$bin_dir" || fail "could not create installation directory $bin_dir"
install -m 0755 "$stage/op" "$bin_dir/op" || fail "could not install op"
install -m 0644 "$stage/op.sig" "$bin_dir/op.sig" || fail "could not install op.sig"
if ! installed_version=$("$bin_dir/op" --version 2>/dev/null); then
	fail "could not run the installed 1Password CLI"
fi
reject_multiline "installed 1Password CLI version" "$installed_version"
[ "$installed_version" = "$OP_VERSION" ] ||
	fail "installed 1Password CLI reported '$installed_version', expected '$OP_VERSION'"

printf 'Installed pinned 1Password CLI %s (%s) to %s\n' \
	"$OP_VERSION" "$asset_arch" "$bin_dir"
