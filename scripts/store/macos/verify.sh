#!/usr/bin/env bash
# Inspect the built unsigned macOS app/CLI or the final accepted release ZIP
# using Bash, plutil, lipo, ditto, codesign, xcrun, spctl and shasum only.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/release-common.sh
source "$script_dir/../../release-common.sh"

BUNDLE_ID=dev.leptoskit.quant
FINAL_NAME=Quant-macos-arm64.zip

fail() {
	printf 'error: %s\n' "$*" >&2
	exit 1
}

reject_multiline() {
	local name=$1 value=$2
	case "$value" in
	*$'\n'*|*$'\r'*) fail "$name must be a single line" ;;
	esac
}

usage() {
	printf 'usage: %s --mode unsigned --repo DIR --app DIR --cli FILE --version V --commit SHA\n' "$0" >&2
	printf '       %s --mode release --repo DIR --artifact DIR --version V --commit SHA --release-tag TAG\n' "$0" >&2
	exit "${1:-2}"
}

mode=""
repo=""
app=""
cli=""
artifact=""
version=""
commit=""
release_tag=""

while [ "$#" -gt 0 ]; do
	case "$1" in
	--mode|--repo|--app|--cli|--artifact|--version|--commit|--release-tag)
		[ "$#" -ge 2 ] || usage
		case "$1" in
		--mode) mode=$2 ;;
		--repo) repo=$2 ;;
		--app) app=$2 ;;
		--cli) cli=$2 ;;
		--artifact) artifact=$2 ;;
		--version) version=$2 ;;
		--commit) commit=$2 ;;
		--release-tag) release_tag=$2 ;;
		esac
		shift 2
		;;
	-h|--help)
		usage 0
		;;
	*)
		printf 'error: unknown argument %s\n' "$1" >&2
		usage
		;;
	esac
done

for pair in "mode:$mode" "repo:$repo" "app:$app" "cli:$cli" "artifact:$artifact" \
	"version:$version" "commit:$commit" "release-tag:$release_tag"; do
	reject_multiline "--${pair%%:*}" "${pair#*:}"
done

case "$mode" in
unsigned|release) ;;
*)
	printf 'error: --mode must be unsigned or release\n' >&2
	usage
	;;
esac
[ -n "$repo" ] || fail "--repo is required"
repo=$(cd "$repo" && pwd -P) || fail "repository directory is missing"
build_number=$(read_build_number "$repo/build.json") ||
	fail "build.json must contain a single positive integer build"
[ -f "$repo/Cargo.toml" ] || fail "Cargo.toml is missing"
workspace_version=$(require_workspace_version "$repo/Cargo.toml" "$version") ||
	fail "requested version does not match Cargo.toml workspace.package.version"
reject_multiline "workspace.package.version" "$workspace_version"
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || fail "version must be major.minor.patch"
printf '%s' "$commit" | grep -Eq '^[0-9a-f]{40}$' || fail "commit must be a full lowercase SHA"

expect_plist() {
	local plist=$1 key=$2 type=$3 expected=$4 actual
	actual=$(plutil -extract "$key" raw -expect "$type" -o - "$plist" 2>/dev/null) ||
		fail "$plist is missing $key"
	[ "$actual" = "$expected" ] || fail "$plist $key is '$actual', expected '$expected'"
}

verify_bundle_files() {
	local label=$2 contents=$1/Contents info=$1/Contents/Info.plist
	local host=$contents/MacOS/App quant=$contents/MacOS/quant guest=$contents/Resources/app.wasm
	local item
	for item in "$info" "$guest" "$host" "$quant"; do
		[ -s "$item" ] && [ -f "$item" ] && [ ! -L "$item" ] ||
			fail "$label is missing regular bundle file $item"
	done
	[ -x "$host" ] && [ -x "$quant" ] || fail "$label App and quant must be executable"
	[ "$(lipo -archs "$host" | tr -d '[:space:]')" = arm64 ] ||
		fail "$label App must be Apple silicon arm64 only"
	[ "$(lipo -archs "$quant" | tr -d '[:space:]')" = arm64 ] ||
		fail "$label quant must be Apple silicon arm64 only"
	case "$(file -b "$guest")" in
	WebAssembly*) ;;
	*) fail "$label app.wasm must be a WebAssembly guest" ;;
	esac
	expect_plist "$info" CFBundleIdentifier string "$BUNDLE_ID" "$label"
	expect_plist "$info" CFBundleName string whelmo "$label"
	expect_plist "$info" CFBundleDisplayName string whelmo "$label"
	expect_plist "$info" CFBundleExecutable string App "$label"
	expect_plist "$info" CFBundlePackageType string APPL "$label"
	expect_plist "$info" LSUIElement bool true "$label"
	expect_plist "$info" CFBundleShortVersionString string "$version" "$label"
	expect_plist "$info" CFBundleVersion string "$build_number" "$label"
}

if [ "$mode" = unsigned ]; then
	[ -n "$version" ] || fail "--version is required"
	[ -n "$commit" ] || fail "--commit is required"
	[ -n "$app" ] || fail "--app is required"
	[ -n "$cli" ] || fail "--cli is required"
	[ -z "$release_tag" ] || fail "--release-tag is accepted only in release mode"
	[ -d "$app" ] && [ ! -L "$app" ] || fail "built app bundle is missing: $app"
	app=$(cd "$app" && pwd -P) || fail "built app bundle is missing"
	[ -f "$cli" ] && [ -x "$cli" ] && [ ! -L "$cli" ] || fail "built quant CLI is missing: $cli"
	for item in "$app/Contents/Info.plist" "$app/Contents/MacOS/App" \
		"$app/Contents/Resources/app.wasm"; do
		[ -e "$item" ] || fail "unsigned source app is missing $item"
	done
	[ ! -e "$app/Contents/embedded.provisionprofile" ] ||
		fail "unsigned source app must not already contain embedded.provisionprofile"
	[ ! -e "$app/Contents/MacOS/quant" ] ||
		fail "unsigned source app must not already contain quant"
	[ "$(lipo -archs "$app/Contents/MacOS/App" | tr -d '[:space:]')" = arm64 ] ||
		fail "built App must be Apple silicon arm64 only"
	[ "$(lipo -archs "$cli" | tr -d '[:space:]')" = arm64 ] ||
		fail "built quant must be Apple silicon arm64 only"
	expect_plist "$app/Contents/Info.plist" CFBundleIdentifier string "$BUNDLE_ID" "built app"
	expect_plist "$app/Contents/Info.plist" CFBundleName string whelmo "built app"
	expect_plist "$app/Contents/Info.plist" CFBundleDisplayName string whelmo "built app"
	expect_plist "$app/Contents/Info.plist" CFBundleExecutable string App "built app"
	expect_plist "$app/Contents/Info.plist" CFBundlePackageType string APPL "built app"
	expect_plist "$app/Contents/Info.plist" LSUIElement bool true "built app"
	expect_plist "$app/Contents/Info.plist" CFBundleShortVersionString string "$version" "built app"
	expect_plist "$app/Contents/Info.plist" CFBundleVersion string "$build_number" "built app"
	case "$(file -b "$app/Contents/Resources/app.wasm")" in
	WebAssembly*) ;;
	*) fail "built app.wasm must be a WebAssembly guest" ;;
	esac
	cli_version=$("$cli" --version 2>/dev/null || true)
	[ "$cli_version" = "quant $version" ] || fail "quant --version does not match $version"
	printf 'Verified unsigned macOS bundle %s %s at %s (arm64)\n' "$BUNDLE_ID" "$version" "$commit"
	exit 0
fi

[ -n "$version" ] || fail "--version is required"
[ -n "$commit" ] || fail "--commit is required"
[ -n "$release_tag" ] || fail "--release-tag is required"
[ -n "$artifact" ] || fail "--artifact is required"
[ -z "$app" ] && [ -z "$cli" ] || fail "--app and --cli are accepted only in unsigned mode"
[ "$release_tag" = "v$version" ] || fail "--release-tag must be v$version"
[ -d "$artifact" ] && [ ! -L "$artifact" ] || fail "artifact directory is missing: $artifact"
artifact=$(cd "$artifact" && pwd -P) || fail "artifact directory is missing"
zip="$artifact/$FINAL_NAME"
sha_file="$artifact/$FINAL_NAME.sha256"
[ -s "$zip" ] && [ -f "$zip" ] && [ ! -L "$zip" ] || fail "release ZIP is missing: $zip"
[ -s "$sha_file" ] && [ -f "$sha_file" ] && [ ! -L "$sha_file" ] || fail "release SHA-256 file is missing: $sha_file"
[ "$(wc -l < "$sha_file" | tr -d ' ')" = 1 ] || fail "release SHA-256 file must have one line"
expected_line=$(cat "$sha_file")
printf '%s' "$expected_line" | grep -Eq "^[0-9a-f]{64}  $FINAL_NAME$" ||
	fail "release SHA-256 file has an unexpected format"
expected_sha=${expected_line%%  *}
actual_sha=$(shasum -a 256 "$zip" | awk '{print $1}')
reject_multiline "computed SHA-256" "$actual_sha"
printf '%s' "$actual_sha" | grep -Eq '^[0-9a-f]{64}$' || fail "could not compute release SHA-256"
[ "$actual_sha" = "$expected_sha" ] ||
	fail "release ZIP SHA-256 $actual_sha does not match $expected_sha"

verify_tmp=$(mktemp -d "${TMPDIR:-/tmp}/quant-macos-verify.XXXXXX")
trap 'rm -rf "$verify_tmp"' EXIT INT TERM
extract="$verify_tmp/extract"
if ! ditto -x -k "$zip" "$extract" >/dev/null 2>&1; then
	fail "release ZIP could not be expanded"
fi
[ -d "$extract/Quant.app" ] && [ ! -L "$extract/Quant.app" ] ||
	fail "release ZIP must extract Quant.app"
top_entries=$(find "$extract" -mindepth 1 -maxdepth 1 -print)
[ "$top_entries" = "$extract/Quant.app" ] ||
	fail "release ZIP must contain only Quant.app at its top level"
if find "$extract" -type l -print | grep -q .; then
	fail "release ZIP contains a symbolic link"
fi
find "$extract" -type f -print | while IFS= read -r file; do
	lower=$(printf '%s' "$file" | tr '[:upper:]' '[:lower:]')
	case "$lower" in
	*.p12|*.pfx|*.p8|*.key|*.cer|*.keychain|*.keychain-db|*/private_keys/*|*keychain*)
		fail "release ZIP contains credential-looking file $file"
		;;
	esac
done
expanded_app="$extract/Quant.app"
[ -s "$expanded_app/Contents/embedded.provisionprofile" ] &&
	[ -f "$expanded_app/Contents/embedded.provisionprofile" ] &&
	[ ! -L "$expanded_app/Contents/embedded.provisionprofile" ] ||
	fail "expanded Quant.app is missing embedded.provisionprofile"
verify_bundle_files "$expanded_app" "expanded Quant.app"

if ! xcrun stapler validate "$expanded_app" >/dev/null 2>&1; then
	fail "expanded Quant.app does not carry a valid stapled notarization ticket"
fi
if ! spctl --assess --type execute --verbose=2 "$expanded_app" >/dev/null 2>&1; then
	fail "Gatekeeper assessment rejected expanded Quant.app"
fi
if ! codesign --verify --deep --strict --verbose=2 "$expanded_app" >/dev/null 2>&1; then
	fail "expanded Quant.app failed nested code signature verification"
fi

printf 'Verified accepted macOS release ZIP SHA-256: %s\n' "$actual_sha"
