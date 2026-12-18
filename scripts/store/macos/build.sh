#!/usr/bin/env bash
# Build Quant's desktop app and quant CLI/daemon from a clean commit without any
# signing or notarization credentials.
#   unsigned: manual CI dry run; builds, checks the unsigned bundle, packages and
#             verifies an ad-hoc development ZIP in a private temporary directory.
#   prepare:  pre-secret build for the protected signed release; leaves the
#             unsigned app and CLI in place for sign.sh to copy and sign.
# This script never reads credentials, signs with Developer ID or uploads.
set -euo pipefail
umask 077

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/release-common.sh
source "$script_dir/../../release-common.sh"
bundle_id=dev.leptoskit.quant

mode=""
repo=""
commit=""
release_tag=""

usage() {
	printf 'usage: %s --mode unsigned|prepare --repo DIR --commit SHA [--release-tag TAG]\n' "$0" >&2
}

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

while [ "$#" -gt 0 ]; do
	case "$1" in
	--mode|--repo|--commit|--release-tag)
		[ "$#" -ge 2 ] || {
			usage
			exit 2
		}
		case "$1" in
		--mode) mode=$2 ;;
		--repo) repo=$2 ;;
		--commit) commit=$2 ;;
		--release-tag) release_tag=$2 ;;
		esac
		shift 2
		;;
	-h|--help)
		usage
		exit 0
		;;
	*)
		printf 'error: unknown argument %s\n' "$1" >&2
		usage
		exit 2
		;;
	esac
done

reject_multiline "--mode" "$mode"
reject_multiline "--repo" "$repo"
reject_multiline "--commit" "$commit"
reject_multiline "--release-tag" "$release_tag"

case "$mode" in
unsigned|prepare) ;;
*)
	printf 'error: --mode must be unsigned or prepare\n' >&2
	usage
	exit 2
	;;
esac
[ -n "$repo" ] || fail "--repo is required"
[ -n "$commit" ] || fail "--commit is required"
printf '%s' "$commit" | grep -Eq '^[0-9a-f]{40}$' || fail "commit must be a full lowercase SHA"
if [ "$mode" = unsigned ]; then
	[ -z "$release_tag" ] || fail "--release-tag is accepted only in prepare mode"
else
	[ -n "$release_tag" ] || fail "--release-tag is required in prepare mode"
	printf '%s' "$release_tag" |
		grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ||
		fail "--release-tag must be a stable vMAJOR.MINOR.PATCH tag"
fi

# Both build modes must run before any credentials exist in the environment.
for name in \
	OP_SERVICE_ACCOUNT_TOKEN \
	DEVELOPER_ID_APPLICATION_P12_BASE64 \
	DEVELOPER_ID_APPLICATION_P12_PASSWORD \
	DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 \
	NOTARY_APPLE_ID \
	NOTARY_APP_SPECIFIC_PASSWORD; do
	eval "value=\${$name:-}"
	[ -z "$value" ] || fail "credential-free $mode build must not receive $name"
done

host_arch=$(uname -m)
reject_multiline "host architecture" "$host_arch"
[ "$host_arch" = arm64 ] ||
	fail "macOS store builds require an Apple silicon arm64 host, got $host_arch"

[ -d "$repo" ] || fail "repository directory is missing"
repo=$(cd "$repo" && pwd -P) || fail "repository directory is missing"
[ -f "$repo/scripts/build-macos.sh" ] || fail "scripts/build-macos.sh is missing"
[ -x "$repo/scripts/package-macos.sh" ] || fail "scripts/package-macos.sh is missing"

head_sha=$(git -C "$repo" rev-parse --verify HEAD 2>/dev/null || true)
[ "$head_sha" = "$commit" ] || fail "checked-out HEAD does not match --commit"
[ -z "$(git -C "$repo" status --porcelain --untracked-files=all)" ] ||
	fail "working tree is not clean; refusing to build unrelated changes"

config="$repo/leptoskit.toml"
[ -f "$config" ] || fail "leptoskit.toml is missing"
[ -f "$repo/Cargo.toml" ] || fail "Cargo.toml is missing"
read_string() {
	awk -F '"' -v table="$1" -v key="$2" '
		$0 == table { in_table = 1; next }
		/^[[:space:]]*\[/ { in_table = 0 }
		in_table && $0 ~ ("^[[:space:]]*" key "[[:space:]]*=[[:space:]]*") { print $2; exit }
	' "$config"
}
app_name=$(read_string "[app]" name)
app_version=$(read_string "[app]" version)
desktop_platform=$(read_string "[targets.desktop]" platform)
desktop_bundle_id=$(read_string "[targets.desktop.native]" package_id)
for pair in "app.name:$app_name" "app.version:$app_version" \
	"targets.desktop.platform:$desktop_platform" "targets.desktop.native.package_id:$desktop_bundle_id"; do
	reject_multiline "${pair%%:*}" "${pair#*:}"
done
[ "$app_name" = quant ] || fail "leptoskit.toml app.name must be quant"
printf '%s' "$app_version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' ||
	fail "leptoskit.toml app.version must be a stable X.Y.Z version"
workspace_version=$(require_workspace_version "$repo/Cargo.toml" "$app_version") ||
	fail "app.version must match Cargo.toml workspace.package.version"
reject_multiline "workspace.package.version" "$workspace_version"
[ "$desktop_platform" = macos ] || fail "leptoskit.toml targets.desktop.platform must be macos"
[ "$desktop_bundle_id" = "$bundle_id" ] ||
	fail "leptoskit.toml targets.desktop.native.package_id must be $bundle_id"
build_number=$(read_build_number "$repo/build.json") ||
	fail "build.json must contain a single positive integer build"
if [ -n "${BUILD_NUMBER:-}" ] && [ "$BUILD_NUMBER" != "$build_number" ]; then
	fail "BUILD_NUMBER $BUILD_NUMBER does not match build.json build $build_number"
fi
version=$app_version
if [ "$mode" = prepare ]; then
	[ "$release_tag" = "v$version" ] ||
		fail "--release-tag must be the stable tag v$version for this candidate"
fi

scratch=$(mktemp -d "${TMPDIR:-/tmp}/quant-macos-build.XXXXXX")
case "$scratch" in
"$repo"/*) rm -rf "$scratch"; fail "temporary build directory must be outside the repository" ;;
esac
chmod 700 "$scratch"
trap 'rm -rf "$scratch"' EXIT INT TERM

# Start from fresh outputs so neither stale SDK output nor a stale CLI can slip
# into the unsigned dry run or the protected signing step.
rm -rf "$repo/.leptoskit/macos"
rm -f "$repo/target/release/quant"

if ! (
	cd "$repo"
	bash "$repo/scripts/build-macos.sh" desktop --release
) >"$scratch/desktop.log" 2>&1; then
	fail "desktop release build failed; raw build output was not echoed"
fi
if ! (
	cd "$repo"
	cargo build --locked --release -p quant_cli --bin quant
) >"$scratch/cli.log" 2>&1; then
	fail "quant CLI release build failed; raw build output was not echoed"
fi

app="$repo/.leptoskit/macos/App.app"
cli="$repo/target/release/quant"
[ -d "$app" ] && [ ! -L "$app" ] || fail "desktop release app was not written to .leptoskit/macos/App.app"
[ -f "$cli" ] && [ -x "$cli" ] && [ ! -L "$cli" ] ||
	fail "quant CLI release binary was not written to target/release/quant"

bash "$script_dir/verify.sh" \
	--mode unsigned \
	--repo "$repo" \
	--app "$app" \
	--cli "$cli" \
	--version "$version" \
	--commit "$commit"

if [ "$mode" = unsigned ]; then
	dev_zip="$scratch/quant-desktop-macos-$host_arch-$commit-dev.zip"
	if ! bash "$repo/scripts/package-macos.sh" dev "$app" "$cli" "$dev_zip" \
		>"$scratch/package.log" 2>&1; then
		fail "ad-hoc development package verification failed; raw package output was not echoed"
	fi
	[ -f "$dev_zip" ] && [ -s "$dev_zip" ] || fail "ad-hoc development ZIP was not written"
	printf 'Verified unsigned macOS release candidate %s %s at %s (arm64); ad-hoc packaging only, no Developer ID signing, notarization or upload was performed.\n' \
		"$bundle_id" "$version" "$commit"
	exit 0
fi

printf 'Prepared unsigned macOS release candidate %s %s at %s (arm64) for Developer ID signing; no credentials were read.\n' \
	"$bundle_id" "$version" "$commit"
