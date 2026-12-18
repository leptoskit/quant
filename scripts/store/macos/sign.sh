#!/usr/bin/env bash
# Sign, notarize, staple, Gatekeeper-check and repackage the already-built
# Quant desktop app and quant CLI from a verified stable release commit.
# Credentials arrive only from the isolated MonoSecret `build` scope; they are
# consumed into an ephemeral keychain, scrubbed from the environment and never
# written to logs, the repository or any uploaded artifact. Raw signing,
# packaging, verification and notarization command output is never echoed; only
# the notarization submission ID and final ZIP SHA-256 are printed as safe
# evidence. The verified ZIP stays on the runner through verification and is
# removed unconditionally by the workflow's always() cleanup step. This script
# never uploads to a public release, Actions artifact or store.
set -euo pipefail
umask 077

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/release-common.sh
source "$script_dir/../../release-common.sh"
team_id=3DM9TGDHP3
bundle_id=dev.leptoskit.quant
daemon_id=dev.leptoskit.quant.daemon
notary_profile=quant-notary
final_name=Quant-macos-arm64.zip
final_sha_name="$final_name.sha256"

repo=""
commit=""
release_tag=""
output=""

usage() {
	printf 'usage: %s --repo DIR --commit SHA --release-tag TAG --output DIR\n' "$0" >&2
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
	--repo|--commit|--release-tag|--output)
		[ "$#" -ge 2 ] || {
			usage
			exit 2
		}
		case "$1" in
		--repo) repo=$2 ;;
		--commit) commit=$2 ;;
		--release-tag) release_tag=$2 ;;
		--output) output=$2 ;;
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

reject_multiline "--repo" "$repo"
reject_multiline "--commit" "$commit"
reject_multiline "--release-tag" "$release_tag"
reject_multiline "--output" "$output"
[ -n "$repo" ] || fail "--repo is required"
[ -n "$commit" ] || fail "--commit is required"
[ -n "$release_tag" ] || fail "--release-tag is required"
[ -n "$output" ] || fail "--output is required"
printf '%s' "$commit" | grep -Eq '^[0-9a-f]{40}$' || fail "commit must be a full lowercase SHA"
printf '%s' "$release_tag" |
	grep -Eq '^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' ||
	fail "--release-tag must be a stable vMAJOR.MINOR.PATCH tag"

# The env-only service account token is scrubbed from Monosecret's build scope.
# Refuse it if it is ever present, then take only the intended fields and unset
# them before any helper process runs.
if [ -n "${OP_SERVICE_ACCOUNT_TOKEN:-}" ]; then
	fail "refusing to run with OP_SERVICE_ACCOUNT_TOKEN present in the signing environment"
fi
p12_b64=${DEVELOPER_ID_APPLICATION_P12_BASE64:-}
p12_password=${DEVELOPER_ID_APPLICATION_P12_PASSWORD:-}
profile_b64=${DEVELOPER_ID_PROVISIONING_PROFILE_BASE64:-}
notary_apple_id=${NOTARY_APPLE_ID:-}
notary_password=${NOTARY_APP_SPECIFIC_PASSWORD:-}
unset OP_SERVICE_ACCOUNT_TOKEN
unset DEVELOPER_ID_APPLICATION_P12_BASE64 DEVELOPER_ID_APPLICATION_P12_PASSWORD
unset DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD

for pair in \
	"DEVELOPER_ID_APPLICATION_P12_BASE64:$p12_b64" \
	"DEVELOPER_ID_APPLICATION_P12_PASSWORD:$p12_password" \
	"DEVELOPER_ID_PROVISIONING_PROFILE_BASE64:$profile_b64" \
	"NOTARY_APPLE_ID:$notary_apple_id" \
	"NOTARY_APP_SPECIFIC_PASSWORD:$notary_password"; do
	reject_multiline "${pair%%:*}" "${pair#*:}"
done
[ -n "$p12_b64" ] || fail "missing required MonoSecret scope build value DEVELOPER_ID_APPLICATION_P12_BASE64"
[ -n "$p12_password" ] || fail "missing required MonoSecret scope build value DEVELOPER_ID_APPLICATION_P12_PASSWORD"
[ -n "$profile_b64" ] || fail "missing required MonoSecret scope build value DEVELOPER_ID_PROVISIONING_PROFILE_BASE64"
[ -n "$notary_apple_id" ] || fail "missing required MonoSecret scope build value NOTARY_APPLE_ID"
[ -n "$notary_password" ] || fail "missing required MonoSecret scope build value NOTARY_APP_SPECIFIC_PASSWORD"

host_arch=$(uname -m)
reject_multiline "host architecture" "$host_arch"
[ "$host_arch" = arm64 ] ||
	fail "macOS store builds require an Apple silicon arm64 host, got $host_arch"

[ -d "$repo" ] || fail "repository directory is missing"
repo=$(cd "$repo" && pwd -P) || fail "repository directory is missing"
head_sha=$(git -C "$repo" rev-parse --verify HEAD 2>/dev/null || true)
[ "$head_sha" = "$commit" ] || fail "checked-out HEAD does not match --commit"
[ -z "$(git -C "$repo" status --porcelain --untracked-files=all)" ] ||
	fail "working tree is not clean; refusing to sign unrelated changes"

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
[ "$release_tag" = "v$version" ] ||
	fail "--release-tag must be the stable tag v$version for this candidate"

source_app="$repo/.leptoskit/macos/App.app"
source_cli="$repo/target/release/quant"
[ -d "$source_app" ] && [ ! -L "$source_app" ] ||
	fail "prepared desktop app is missing; run build.sh --mode prepare before signing"
[ -f "$source_cli" ] && [ -x "$source_cli" ] && [ ! -L "$source_cli" ] ||
	fail "prepared quant CLI is missing; run build.sh --mode prepare before signing"
prepared_version=$(plutil -extract CFBundleShortVersionString raw -expect string -o - "$source_app/Contents/Info.plist" 2>/dev/null || true)
prepared_build=$(plutil -extract CFBundleVersion raw -expect string -o - "$source_app/Contents/Info.plist" 2>/dev/null || true)
reject_multiline "prepared bundle version" "$prepared_version"
reject_multiline "prepared bundle build" "$prepared_build"
[ "$prepared_version" = "$version" ] ||
	fail "prepared desktop app version ${prepared_version:-missing} does not match $version"
[ "$prepared_build" = "$build_number" ] ||
	fail "prepared desktop app build ${prepared_build:-missing} does not match build.json build $build_number"
[ ! -e "$source_app/Contents/embedded.provisionprofile" ] ||
	fail "prepared app already contains embedded.provisionprofile"
[ ! -e "$source_app/Contents/MacOS/quant" ] ||
	fail "prepared app already contains quant"
[ -f "$repo/platforms/macos/App.entitlements" ] || fail "platforms/macos/App.entitlements is missing"
[ -f "$repo/platforms/macos/Daemon.entitlements" ] || fail "platforms/macos/Daemon.entitlements is missing"
[ -f "$repo/scripts/package-macos.sh" ] || fail "scripts/package-macos.sh is missing"
[ -f "$script_dir/verify.sh" ] || fail "scripts/store/macos/verify.sh is missing"

# Resolve the output directory outside the checkout before creating anything.
case "$output" in
/*) ;;
*) output="$PWD/$output" ;;
esac
output_base=$(basename "$output")
output_parent=$(dirname "$output")
[ "$output_base" != "." ] && [ "$output_base" != ".." ] && [ "$output_base" != "/" ] ||
	fail "output directory is invalid: $output"
if [ ! -d "$output_parent" ]; then
	output_parent_created=1
	mkdir -p "$output_parent" || fail "could not create output parent directory"
else
	output_parent_created=0
fi
output_parent=$(cd "$output_parent" && pwd -P) || fail "output directory is invalid"
output_dir="$output_parent/$output_base"
case "$output_dir" in
"$repo"|"$repo"/*)
	fail "output directory must be outside the repository checkout: $output_dir"
	;;
esac
[ ! -e "$output_dir" ] && [ ! -L "$output_dir" ] ||
	fail "output directory must not already exist: $output_dir"

stage=""
output_created=0
committed=0
keychain=""
keychain_created=0
list_changed=0
default_changed=0
old_default=""
old_keychains=()
cleanup_failed=0

cleanup() {
	local status=$?
	trap - EXIT INT TERM
	set +e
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
	if [ -n "$stage" ]; then
		rm -rf "$stage" 2>/dev/null
		[ ! -e "$stage" ] || cleanup_failed=1
	fi
	if [ "$output_created" = 1 ] && [ "$committed" != 1 ] && [ -n "$output_dir" ]; then
		rm -rf "$output_dir" 2>/dev/null
		[ ! -e "$output_dir" ] || cleanup_failed=1
	fi
	if [ "${output_parent_created:-0}" = 1 ] && [ -n "$output_parent" ] && [ "$committed" != 1 ]; then
		rmdir "$output_parent" 2>/dev/null
	fi
	unset OP_SERVICE_ACCOUNT_TOKEN
	unset DEVELOPER_ID_APPLICATION_P12_BASE64 DEVELOPER_ID_APPLICATION_P12_PASSWORD
	unset DEVELOPER_ID_PROVISIONING_PROFILE_BASE64 NOTARY_APPLE_ID NOTARY_APP_SPECIFIC_PASSWORD
	unset p12_b64 p12_password profile_b64 notary_apple_id notary_password keychain_pass
	if [ "$cleanup_failed" = 1 ]; then
		printf 'error: signing cleanup did not complete cleanly\n' >&2
		if [ "$status" = 0 ]; then status=1; fi
	fi
	exit "$status"
}

trap cleanup EXIT INT TERM
mkdir "$output_dir" || fail "could not create output directory $output_dir"
output_created=1

stage=$(mktemp -d "${TMPDIR:-/tmp}/quant-macos-signing.XXXXXX")
case "$stage" in
"$repo"/*) fail "temporary signing directory must be outside the repository" ;;
esac
chmod 700 "$stage"

decode_base64() {
	local value=$1 output_file=$2 label=$3 encoded="$stage/encoded"
	rm -f "$encoded"
	(umask 077; printf '%s' "$value" | tr -d '[:space:]' >"$encoded")
	[ -s "$encoded" ] || fail "$label is empty"
	grep -Eq '^[A-Za-z0-9+/]+={0,2}$' "$encoded" || fail "$label is not valid base64"
	if ! openssl base64 -d -A -in "$encoded" -out "$output_file" 2>/dev/null; then
		fail "$label is not valid base64"
	fi
	rm -f "$encoded"
	chmod 600 "$output_file"
	[ -s "$output_file" ] || fail "$label decoded to an empty value"
}

decode_base64 "$p12_b64" "$stage/developer-id.p12" "DEVELOPER_ID_APPLICATION_P12_BASE64"
decode_base64 "$profile_b64" "$stage/developer-id.provisionprofile" "DEVELOPER_ID_PROVISIONING_PROFILE_BASE64"
unset p12_b64 profile_b64

p12="$stage/developer-id.p12"
profile="$stage/developer-id.provisionprofile"

security list-keychains -d user >"$stage/old-keychains" 2>/dev/null ||
	fail "could not read the current keychain search list"

while IFS= read -r line; do
	line=$(printf '%s' "$line" | sed -e 's/^[[:space:]]*"//' -e 's/"[[:space:]]*$//')
	[ -n "$line" ] && old_keychains+=("$line")
done <"$stage/old-keychains"
old_default=$(security default-keychain -d user 2>/dev/null |
	sed -e 's/^[[:space:]]*"//' -e 's/"[[:space:]]*$//' | head -n 1 || true)

keychain="$stage/signing.keychain-db"
if ! keychain_pass=$(openssl rand -hex 24 2>/dev/null); then
	fail "could not generate an ephemeral keychain password"
fi
printf '%s' "$keychain_pass" | grep -Eq '^[0-9a-f]{48}$' ||
	fail "could not generate an ephemeral keychain password"
keychain_created=1
security create-keychain -p "$keychain_pass" "$keychain" >/dev/null 2>&1 ||
	fail "could not create an ephemeral signing keychain"
security set-keychain-settings -lut 21600 "$keychain" >/dev/null 2>&1 ||
	fail "could not configure the ephemeral signing keychain"
security unlock-keychain -p "$keychain_pass" "$keychain" >/dev/null 2>&1 ||
	fail "could not unlock the ephemeral signing keychain"
security import "$p12" -k "$keychain" -P "$p12_password" \
	-T /usr/bin/codesign -T /usr/bin/security >/dev/null 2>&1 ||
	fail "could not import the Developer ID Application certificate"
rm -f "$p12"
unset p12_password
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_pass" \
	"$keychain" >/dev/null 2>&1 ||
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
	"Developer ID Application:"*"($team_id)")
		identity_count=$((identity_count + 1))
		identity_hash=$hash_part
		;;
	"Developer ID Application:"*)
		fail "Developer ID Application identity does not belong to team $team_id"
		;;
	esac
done <<EOF
$identity_output
EOF
[ "$identity_count" -eq 1 ] ||
	fail "p12 must contain exactly one Developer ID Application signing identity for team $team_id with its private key"

keychain_search_list=("$keychain")
if [ "${#old_keychains[@]}" -gt 0 ]; then
	keychain_search_list+=("${old_keychains[@]}")
fi
security list-keychains -d user -s "${keychain_search_list[@]}" >/dev/null 2>&1 ||
	fail "could not add the ephemeral keychain to the search list"
list_changed=1
if [ -n "$old_default" ]; then
	security default-keychain -d user -s "$keychain" >/dev/null 2>&1 ||
		fail "could not select the ephemeral default keychain"
	default_changed=1
fi

app="$stage/Quant.app"
ditto "$source_app" "$app" || fail "could not copy the prepared app into the signing stage"
install -m 0755 "$source_cli" "$app/Contents/MacOS/quant" || fail "could not install quant into the signing stage"
cp "$profile" "$app/Contents/embedded.provisionprofile" || fail "could not embed the Developer ID provisioning profile"
chmod 0644 "$app/Contents/embedded.provisionprofile" || fail "could not protect embedded.provisionprofile"
sed "s/@TEAM_ID@/$team_id/g" "$repo/platforms/macos/App.entitlements" >"$stage/App.entitlements" ||
	fail "could not render App.entitlements"
if grep -Fq '@TEAM_ID@' "$stage/App.entitlements"; then
	fail "App.entitlements still contains the @TEAM_ID@ placeholder"
fi

if ! codesign --force --sign "$identity_hash" --options runtime --timestamp \
	--identifier "$daemon_id" --entitlements "$repo/platforms/macos/Daemon.entitlements" \
	"$app/Contents/MacOS/quant" >"$stage/codesign-quant.log" 2>&1; then
	fail "failed to sign the quant daemon CLI with Developer ID Application and hardened runtime"
fi
if ! codesign --force --sign "$identity_hash" --options runtime --timestamp \
	--entitlements "$stage/App.entitlements" "$app" >"$stage/codesign-app.log" 2>&1; then
	fail "failed to sign Quant.app with Developer ID Application and hardened runtime"
fi

# package-macos.sh release verifies the menu-bar bundle, embedded CLI metadata,
# both Developer ID signatures, hardened runtime, secure timestamps, reviewed
# entitlements and profile identifiers, and a disposable expansion of the ZIP.
notary_zip="$stage/Quant-notary.zip"
if ! bash "$repo/scripts/package-macos.sh" release "$team_id" "$app" "$notary_zip" \
	>"$stage/package-notary.log" 2>&1; then
	fail "package-macos.sh release verification failed before notarization"
fi

if ! xcrun notarytool store-credentials "$notary_profile" \
	--apple-id "$notary_apple_id" --team-id "$team_id" \
	--password "$notary_password" --keychain "$keychain" >"$stage/notary-store.log" 2>&1; then
	fail "could not store notarization credentials in the ephemeral keychain"
fi
unset notary_apple_id notary_password

submit_json="$stage/notary-submit.json"
if ! xcrun notarytool submit "$notary_zip" --keychain-profile "$notary_profile" \
	--keychain "$keychain" --wait --output-format json >"$submit_json" 2>"$stage/notary-submit.err"; then
	fail "notarytool submit failed or timed out"
fi
submission_id=$(plutil -extract id raw -o - "$submit_json" 2>/dev/null || true)
submission_status=$(plutil -extract status raw -o - "$submit_json" 2>/dev/null || true)
reject_multiline "notarization submission id" "$submission_id"
reject_multiline "notarization status" "$submission_status"
printf '%s' "$submission_id" | grep -Eq '^[A-Za-z0-9][A-Za-z0-9-]{7,}$' ||
	fail "notarization response did not include a valid submission id"
log_json="$stage/notary-log.json"
if ! xcrun notarytool log "$submission_id" --keychain-profile "$notary_profile" \
	--keychain "$keychain" "$log_json" >"$stage/notary-log.err" 2>&1; then
	fail "could not retrieve notarization log for submission $submission_id"
fi
[ -s "$log_json" ] || fail "notarization log is empty"
[ "$submission_status" = "Accepted" ] ||
	fail "notarization submission $submission_id was not accepted (status: ${submission_status:-unknown})"
printf 'Notarization submission ID: %s\n' "$submission_id"

if ! xcrun stapler staple "$app" >"$stage/staple.log" 2>&1; then
	fail "could not staple the notarization ticket to Quant.app"
fi
if ! xcrun stapler validate "$app" >"$stage/staple-validate.log" 2>&1; then
	fail "stapled notarization ticket did not validate"
fi
if ! spctl --assess --type execute --verbose=2 "$app" >"$stage/spctl.log" 2>&1; then
	fail "Gatekeeper assessment rejected the stapled Quant.app"
fi

final_zip="$output_dir/$final_name"
if ! bash "$repo/scripts/package-macos.sh" release "$team_id" "$app" "$final_zip" \
	>"$stage/package-final.log" 2>&1; then
	fail "package-macos.sh release verification failed for the accepted app"
fi
if ! final_sha_output=$(shasum -a 256 "$final_zip" 2>/dev/null); then
	fail "could not compute final ZIP SHA-256"
fi
final_sha=${final_sha_output%%[[:space:]]*}
reject_multiline "final ZIP SHA-256" "$final_sha"
printf '%s' "$final_sha" | grep -Eq '^[0-9a-f]{64}$' || fail "could not compute final ZIP SHA-256"
printf '%s  %s\n' "$final_sha" "$final_name" >"$output_dir/$final_sha_name" ||
	fail "could not write final SHA-256 file"
chmod 0644 "$final_zip" "$output_dir/$final_sha_name" || fail "could not set artifact permissions"

if ! bash "$script_dir/verify.sh" \
	--mode release \
	--repo "$repo" \
	--artifact "$output_dir" \
	--version "$version" \
	--commit "$commit" \
	--release-tag "$release_tag" \
	>"$stage/verify.log" 2>&1; then
	fail "final accepted archive verification failed"
fi
# Keep the verified ZIP on the runner through verification. On success the
# workflow's unconditional if: always() cleanup step removes output_dir; on
# any failure cleanup() below removes it immediately.
committed=1
printf 'Verified accepted macOS release ZIP SHA-256: %s\n' "$final_sha"
