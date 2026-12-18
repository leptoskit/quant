#!/usr/bin/env bash
# Build and verify Quant's iOS release candidate.
#   unsigned: manual CI dry run with --unsigned, no signing material.
#   signed:   protected App Store IPA build with an ephemeral keychain/profile,
#             verified in place and cleaned up on success or failure.
# This script never uploads or submits anything.
set -euo pipefail
umask 077

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/release-common.sh
source "$script_dir/../../release-common.sh"
default_repo=$(cd "$script_dir/../../.." && pwd)
repo=$default_repo
mode=""
commit=""
release_tag=""

usage() {
	printf 'usage: %s --mode unsigned|signed --repo DIR --commit SHA [--release-tag TAG]\n' "$0" >&2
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
	--mode) mode=${2:-}; shift 2 ;;
	--repo) repo=${2:-}; shift 2 ;;
	--commit) commit=${2:-}; shift 2 ;;
	--release-tag) release_tag=${2:-}; shift 2 ;;
	-h|--help) usage; exit 0 ;;
	*) printf 'error: unknown argument %s\n' "$1" >&2; usage; exit 2 ;;
	esac
done

reject_multiline "--mode" "$mode"
reject_multiline "--repo" "$repo"
reject_multiline "--commit" "$commit"
reject_multiline "--release-tag" "$release_tag"

case "$mode" in
unsigned|signed) ;;
*) printf 'error: --mode must be unsigned or signed\n' >&2; usage; exit 2 ;;
esac
[ -n "$repo" ] || fail "--repo is required"
[ -n "$commit" ] || fail "--commit is required"

repo=$(cd "$repo" && pwd -P) || fail "repository directory is missing"
[ -d "$repo" ] || fail "repository directory is missing"
printf '%s' "$commit" | grep -Eq '^[0-9a-f]{40}$' || fail "commit must be a full lowercase SHA"
head_sha=$(git -C "$repo" rev-parse HEAD 2>/dev/null || true)
[ "$head_sha" = "$commit" ] || fail "checked-out HEAD does not match --commit"

config="$repo/leptoskit.toml"
[ -f "$config" ] || fail "leptoskit.toml is missing"
[ -f "$repo/Cargo.toml" ] || fail "Cargo.toml is missing"
app_name=$(awk -F'"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*name[[:space:]]*=/{print $2; exit}' "$config")
app_version=$(awk -F'"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*version[[:space:]]*=/{print $2; exit}' "$config")
bundle_id=$(awk -F'"' '/^\[targets\.ios\.native\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*package_id[[:space:]]*=/{print $2; exit}' "$config")
if [ -z "$bundle_id" ]; then
	bundle_id=$(awk -F'"' '/^\[native\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*package_id[[:space:]]*=/{print $2; exit}' "$config")
fi
reject_multiline "app.name" "$app_name"
reject_multiline "app.version" "$app_version"
reject_multiline "bundle id" "$bundle_id"
[ -n "$app_name" ] || fail "app.name is missing from leptoskit.toml"
printf '%s' "$app_version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' ||
	fail "app.version must be major.minor.patch"
workspace_version=$(require_workspace_version "$repo/Cargo.toml" "$app_version") ||
	fail "app.version must match Cargo.toml workspace.package.version"
reject_multiline "workspace.package.version" "$workspace_version"
[ "$bundle_id" = "dev.leptoskit.quant" ] || fail "iOS bundle id must be dev.leptoskit.quant"
build_number=$(read_build_number "$repo/build.json") ||
	fail "build.json must contain a single positive integer build"
if [ -n "${BUILD_NUMBER:-}" ] && [ "$BUILD_NUMBER" != "$build_number" ]; then
	fail "BUILD_NUMBER $BUILD_NUMBER does not match build.json build $build_number"
fi
version=$app_version
if [ "$mode" = signed ]; then
	[ "$release_tag" = "v$version" ] ||
		fail "--release-tag must be the stable tag v$version for this candidate"
else
	[ -z "$release_tag" ] || fail "--release-tag is accepted only in signed mode"
fi

minimum_ios=17.0
check_minimum="$repo/scripts/check-ios-minimum.sh"
[ -x "$check_minimum" ] || fail "scripts/check-ios-minimum.sh is missing"

set_deployment_target_environment() {
	export IPHONEOS_DEPLOYMENT_TARGET=17.0
	deployment_flag="--cfg=quant_ios_deployment_target=\"$IPHONEOS_DEPLOYMENT_TARGET\""
	if [ "${CARGO_ENCODED_RUSTFLAGS+x}" ]; then
		export CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS:+$CARGO_ENCODED_RUSTFLAGS$'\x1f'}$deployment_flag"
	elif [ "${RUSTFLAGS+x}" ]; then
		export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }$deployment_flag"
	else
		export CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS="${CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS:+$CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS }$deployment_flag"
	fi
}

if [ "$mode" = unsigned ]; then
	unset OP_SERVICE_ACCOUNT_TOKEN APPLE_TEAM_ID
	unset IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 IOS_DISTRIBUTION_CERTIFICATE_PASSWORD
	unset IOS_APP_STORE_PROVISIONING_PROFILE_BASE64
	unset LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID LEPTOSKIT_PUBLISH_APPLE_KEY_ID LEPTOSKIT_PUBLISH_APPLE_KEY
	set_deployment_target_environment
	build_log=$(mktemp "${TMPDIR:-/tmp}/quant-ios-unsigned.XXXXXX")
	trap 'rm -f "$build_log"' EXIT INT TERM
	if ! (
		cd "$repo"
		env -u LD -u LDPLUSPLUS -u OP_SERVICE_ACCOUNT_TOKEN \
			leptoskit --app-target ios build --release --unsigned \
			--build-number "$build_number"
	) >"$build_log" 2>&1; then
		cat "$build_log" >&2
		fail "unsigned iOS release build failed"
	fi
	rm -f "$build_log"
	trap - EXIT INT TERM

	app="$repo/.leptoskit/ios/build/Build/Products/Release-iphoneos/App.app"
	archive_lib="$repo/.leptoskit/ios/lib/libleptoskit_bridge_ffi.a"
	[ -d "$app" ] || fail "unsigned release app was not written to .leptoskit/ios/build"
	[ -f "$archive_lib" ] || fail "native iOS archive was not written to .leptoskit/ios/lib"
	"$check_minimum" iphoneos "$minimum_ios" "$archive_lib" "$app/App" ||
		fail "iOS $minimum_ios minimum deployment verification failed"
	bash "$script_dir/verify.sh" \
		--mode unsigned \
		--repo "$repo" \
		--generated "$repo/.leptoskit/ios" \
		--app "$app" \
		--commit "$commit" \
		--version "$version"
	printf 'Verified unsigned iOS release candidate %s %s build %s at %s; no signing or upload was performed.\n' \
		"$bundle_id" "$version" "$build_number" "$commit"
	exit 0
fi

# Signed mode: credentials arrive only from the isolated MonoSecret scope.
team_id=${APPLE_TEAM_ID:-}
p12_b64=${IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64:-}
p12_password=${IOS_DISTRIBUTION_CERTIFICATE_PASSWORD:-}
profile_b64=${IOS_APP_STORE_PROVISIONING_PROFILE_BASE64:-}
unset OP_SERVICE_ACCOUNT_TOKEN
unset APPLE_TEAM_ID
unset IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64
unset IOS_DISTRIBUTION_CERTIFICATE_PASSWORD
unset IOS_APP_STORE_PROVISIONING_PROFILE_BASE64

[ -n "$team_id" ] || fail "missing required MonoSecret scope build value APPLE_TEAM_ID"
[ -n "$p12_b64" ] || fail "missing required MonoSecret scope build value IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64"
[ -n "$p12_password" ] || fail "missing required MonoSecret scope build value IOS_DISTRIBUTION_CERTIFICATE_PASSWORD"
[ -n "$profile_b64" ] || fail "missing required MonoSecret scope build value IOS_APP_STORE_PROVISIONING_PROFILE_BASE64"
reject_multiline "APPLE_TEAM_ID" "$team_id"
printf '%s' "$team_id" | grep -Eq '^[A-Z0-9]{10}$' ||
	fail "APPLE_TEAM_ID must be 10 uppercase letters or digits"

stage=$(mktemp -d "${TMPDIR:-/tmp}/quant-ios-signing.XXXXXX")
case "$stage" in
"$repo"/*) rm -rf "$stage"; fail "temporary signing directory must be outside the repository" ;;
esac
chmod 700 "$stage"

p12="$stage/distribution.p12"
profile="$stage/profile.mobileprovision"
profile_plist="$stage/profile.plist"
profile_dir="$HOME/Library/MobileDevice/Provisioning Profiles"
profile_uuid=""
installed_profile=""
profile_backup="$stage/profile.backup"
profile_existed=0
profile_installed=0
keychain="$stage/signing.keychain-db"
keychain_pass=""
keychain_created=0
old_keychains=()
old_default=""
list_changed=0
default_changed=0
cleanup_failed=0

cleanup() {
	local status=$?
	trap - EXIT INT TERM
	set +e
	if [ "$profile_installed" = 1 ]; then
		if [ "$profile_existed" = 1 ]; then
			cp -p "$profile_backup" "$installed_profile" || cleanup_failed=1
			cmp -s "$profile_backup" "$installed_profile" || cleanup_failed=1
		else
			rm -f "$installed_profile" || cleanup_failed=1
			[ ! -e "$installed_profile" ] || cleanup_failed=1
		fi
	fi
	if [ "$default_changed" = 1 ] && [ -n "$old_default" ]; then
		security default-keychain -d user -s "$old_default" >/dev/null 2>&1 || cleanup_failed=1
	fi
	if [ "$list_changed" = 1 ]; then
		if [ "${#old_keychains[@]}" -gt 0 ]; then
			security list-keychains -d user -s "${old_keychains[@]}" >/dev/null 2>&1 || cleanup_failed=1
		else
			security list-keychains -d user -s >/dev/null 2>&1 || cleanup_failed=1
		fi
		if security list-keychains -d user 2>/dev/null | grep -Fq -- "$keychain"; then
			cleanup_failed=1
		fi
	fi
	if [ "$keychain_created" = 1 ]; then
		security delete-keychain "$keychain" >/dev/null 2>&1
		[ -e "$keychain" ] && rm -f "$keychain" 2>/dev/null
		[ ! -e "$keychain" ] || cleanup_failed=1
	fi
	if [ -n "$repo" ]; then
		rm -rf "$repo/.leptoskit/release/ios" 2>/dev/null
	fi
	if [ -n "$stage" ]; then
		rm -rf "$stage" 2>/dev/null
	fi
	unset OP_SERVICE_ACCOUNT_TOKEN APPLE_TEAM_ID
	unset IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 IOS_DISTRIBUTION_CERTIFICATE_PASSWORD
	unset IOS_APP_STORE_PROVISIONING_PROFILE_BASE64
	unset p12_password keychain_pass p12_b64 profile_b64
	if [ "$cleanup_failed" = 1 ]; then
		printf 'error: signing cleanup did not complete cleanly\n' >&2
		if [ "$status" = 0 ]; then status=1; fi
	fi
	exit "$status"
}
trap cleanup EXIT INT TERM

decode_base64() {
	local value=$1 output=$2 label=$3 encoded="$stage/encoded"
	rm -f "$encoded"
	(umask 077; printf '%s' "$value" | tr -d '[:space:]' >"$encoded")
	[ -s "$encoded" ] || fail "$label is empty"
	grep -Eq '^[A-Za-z0-9+/]+={0,2}$' "$encoded" || fail "$label is not valid base64"
	if ! openssl base64 -d -A -in "$encoded" -out "$output" 2>/dev/null; then
		fail "$label is not valid base64"
	fi
	rm -f "$encoded"
	chmod 600 "$output"
	[ -s "$output" ] || fail "$label decoded to an empty value"
}

decode_base64 "$p12_b64" "$p12" "IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64" ||
	fail "could not decode the distribution certificate"
decode_base64 "$profile_b64" "$profile" "IOS_APP_STORE_PROVISIONING_PROFILE_BASE64" ||
	fail "could not decode the provisioning profile"
unset p12_b64 profile_b64

if ! security cms -D -i "$profile" >"$profile_plist" 2>/dev/null; then
	fail "could not decode the provisioning profile"
fi
profile_uuid=$(plutil -convert xml1 -o - "$profile_plist" 2>/dev/null | awk '
	{
		line = $0
		sub(/^[[:space:]]+/, "", line)
		if (line == "<key>UUID</key>") {
			if ((getline line) > 0) {
				sub(/^[[:space:]]+/, "", line)
				sub(/^<string>/, "", line)
				sub(/<\/string>.*/, "", line)
				print line
				exit
			}
		}
	}
')
printf '%s' "$profile_uuid" |
	grep -Eq '^[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}$' ||
	fail "could not read a valid UUID from the provisioning profile"
rm -f "$profile_plist"

security list-keychains -d user >"$stage/old-keychains" 2>/dev/null ||
	fail "could not read the current keychain search list"
while IFS= read -r line; do
	line=$(printf '%s' "$line" | sed -e 's/^[[:space:]]*"//' -e 's/"[[:space:]]*$//')
	[ -n "$line" ] && old_keychains+=("$line")
done <"$stage/old-keychains"
old_default=$(security default-keychain -d user 2>/dev/null |
	sed -e 's/^[[:space:]]*"//' -e 's/"[[:space:]]*$//' | head -n 1 || true)

keychain_pass=$(openssl rand -hex 24)
keychain_created=1
security create-keychain -p "$keychain_pass" "$keychain" >/dev/null ||
	fail "could not create an ephemeral signing keychain"
security set-keychain-settings -lut 21600 "$keychain" >/dev/null ||
	fail "could not configure the ephemeral signing keychain"
security unlock-keychain -p "$keychain_pass" "$keychain" >/dev/null ||
	fail "could not unlock the ephemeral signing keychain"
security import "$p12" -k "$keychain" -P "$p12_password" \
	-T /usr/bin/codesign -T /usr/bin/security >/dev/null ||
	fail "could not import the distribution certificate"
rm -f "$p12"
unset p12_password
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_pass" \
	"$keychain" >/dev/null ||
	fail "could not set the ephemeral keychain partition list"
unset keychain_pass

if ! identity_output=$(security find-identity -v -p codesigning "$keychain" 2>/dev/null); then
	fail "could not list code signing identities in the ephemeral keychain"
fi
identity_hash=""
identity_count=0
while IFS= read -r line; do
	hash_part=$(printf '%s\n' "$line" | sed -nE 's/^[[:space:]]*[0-9]+\)[[:space:]]+([0-9A-Fa-f]{40})[[:space:]]+"(.*)"$/\1/p')
	[ -n "$hash_part" ] || continue
	name_part=$(printf '%s\n' "$line" | sed -nE 's/^[[:space:]]*[0-9]+\)[[:space:]]+[0-9A-Fa-f]{40}[[:space:]]+"(.*)"$/\1/p')
	case "$name_part" in
	"Apple Distribution"*|"iPhone Distribution"*)
		identity_count=$((identity_count + 1))
		identity_hash=$hash_part
		;;
	esac
done <<EOF
$identity_output
EOF
[ "$identity_count" -eq 1 ] ||
	fail "p12 must contain exactly one Apple Distribution signing identity with its private key"

mkdir -p "$profile_dir" || fail "could not create the provisioning profile directory"
installed_profile="$profile_dir/$profile_uuid.mobileprovision"
if [ -e "$installed_profile" ]; then
	profile_existed=1
	cp -p "$installed_profile" "$profile_backup" || fail "could not back up existing profile"
fi
cp "$profile" "$installed_profile" || fail "could not install the provisioning profile"
profile_installed=1
chmod 600 "$installed_profile" || fail "could not protect the installed provisioning profile"

keychain_search_list=("$keychain")
if [ "${#old_keychains[@]}" -gt 0 ]; then
	keychain_search_list+=("${old_keychains[@]}")
fi
security list-keychains -d user -s "${keychain_search_list[@]}" >/dev/null ||
	fail "could not add the ephemeral keychain to the search list"
list_changed=1
if [ -n "$old_default" ]; then
	security default-keychain -d user -s "$keychain" >/dev/null ||
		fail "could not select the ephemeral default keychain"
	default_changed=1
fi

set_deployment_target_environment
unset LEPTOSKIT_PUBLISH_APPLE_ISSUER_ID LEPTOSKIT_PUBLISH_APPLE_KEY_ID LEPTOSKIT_PUBLISH_APPLE_KEY
unset IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 IOS_DISTRIBUTION_CERTIFICATE_PASSWORD
unset IOS_APP_STORE_PROVISIONING_PROFILE_BASE64 APPLE_TEAM_ID OP_SERVICE_ACCOUNT_TOKEN

if ! (
	cd "$repo"
	env -u LD -u LDPLUSPLUS \
		-u APPLE_TEAM_ID \
		-u IOS_DISTRIBUTION_CERTIFICATE_P12_BASE64 \
		-u IOS_DISTRIBUTION_CERTIFICATE_PASSWORD \
		-u IOS_APP_STORE_PROVISIONING_PROFILE_BASE64 \
		-u OP_SERVICE_ACCOUNT_TOKEN \
		LEPTOSKIT_IOS_TEAM_ID="$team_id" \
		LEPTOSKIT_IOS_SIGNING_STYLE=manual \
		LEPTOSKIT_IOS_CODE_SIGN_IDENTITY="$identity_hash" \
		LEPTOSKIT_IOS_PROVISIONING_PROFILE="$profile_uuid" \
		OTHER_CODE_SIGN_FLAGS="--keychain $keychain" \
		leptoskit --app-target ios build --release \
			--export-method app-store-connect \
			--build-number "$build_number"
) >"$stage/build.log" 2>&1; then
	fail "signed iOS release build failed; raw build output was not echoed"
fi

archive="$repo/.leptoskit/release/ios/App.xcarchive"
ipa="$repo/.leptoskit/release/ios/$app_name-$version.ipa"
[ -d "$archive" ] || fail "signed archive was not written to .leptoskit/release/ios"
[ -f "$ipa" ] || fail "signed IPA was not written to .leptoskit/release/ios"

if ! "$check_minimum" iphoneos "$minimum_ios" \
	"$repo/.leptoskit/ios/lib/libleptoskit_bridge_ffi.a" \
	"$archive/Products/Applications/App.app/App" >"$stage/minimum.log" 2>&1; then
	fail "iOS $minimum_ios minimum deployment verification failed"
fi

bash "$script_dir/verify.sh" \
	--mode signed \
	--repo "$repo" \
	--generated "$repo/.leptoskit/ios" \
	--archive "$archive" \
	--ipa "$ipa" \
	--profile "$profile" \
	--team-id "$team_id" \
	--commit "$commit" \
	--version "$version"

ipa_sha256=$(shasum -a 256 "$ipa" | awk '{print $1}')
printf 'Verified signed iOS IPA %s %s build %s at %s; IPA SHA-256 %s; nothing was uploaded or submitted.\n' \
	"$bundle_id" "$version" "$build_number" "$commit" "$ipa_sha256"
