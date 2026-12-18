#!/usr/bin/env bash
# Inspect the generated Xcode project, app bundle, archive, provisioning
# profile and signed IPA using Bash, plutil, codesign and security only.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/release-common.sh
source "$script_dir/../../release-common.sh"

BUNDLE_ID=dev.leptoskit.quant
MINIMUM_IOS=17.0
ALLOWED_SIGNED_ENTITLEMENTS="application-identifier com.apple.developer.team-identifier get-task-allow keychain-access-groups com.apple.developer.healthkit beta-reports-active"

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
	printf 'usage: %s --mode unsigned --repo DIR --generated DIR --app DIR --commit SHA --version V\n' "$0" >&2
	printf '       %s --mode signed --repo DIR --generated DIR --archive DIR --ipa FILE --profile FILE --team-id ID --commit SHA --version V\n' "$0" >&2
	exit 2
}

mode=""
repo=""
generated=""
app=""
archive=""
ipa=""
profile=""
team_id=""
version=""
build_number=""
commit=""

while [ "$#" -gt 0 ]; do
	case "$1" in
	--mode) mode=${2:-}; shift 2 ;;
	--repo) repo=${2:-}; shift 2 ;;
	--generated) generated=${2:-}; shift 2 ;;
	--app) app=${2:-}; shift 2 ;;
	--archive) archive=${2:-}; shift 2 ;;
	--ipa) ipa=${2:-}; shift 2 ;;
	--profile) profile=${2:-}; shift 2 ;;
	--team-id) team_id=${2:-}; shift 2 ;;
	--version) version=${2:-}; shift 2 ;;
	--commit) commit=${2:-}; shift 2 ;;
	-h|--help) usage ;;
	*) printf 'error: unknown argument %s\n' "$1" >&2; usage ;;
	esac
done

for name in mode repo generated app archive ipa profile team_id version commit; do
	eval "value=\${$name:-}"
	reject_multiline "--${name//_/-}" "$value"
done

case "$mode" in
unsigned|signed) ;;
*) printf 'error: --mode must be unsigned or signed\n' >&2; usage ;;
esac

for name in repo generated commit version; do
	eval "value=\${$name:-}"
	[ -n "$value" ] || fail "--${name//_/-} is required"
done

repo=$(cd "$repo" && pwd -P) || fail "repository directory is missing"
generated=$(cd "$generated" && pwd -P) || fail "generated directory is missing"
printf '%s' "$commit" | grep -Eq '^[0-9a-f]{40}$' || fail "commit must be a full lowercase SHA"
printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || fail "version must be major.minor.patch"

verify_tmp=$(mktemp -d "${TMPDIR:-/tmp}/quant-ios-verify.XXXXXX")
trap 'rm -rf "$verify_tmp"' EXIT INT TERM

convert_plist() {
	local source=$1 destination=$2
	if ! plutil -convert xml1 -o - "$source" 2>/dev/null |
		awk '{ gsub(/></, ">\n<", $0); print }' >"$destination"; then
		fail "could not read property list $source"
	fi
	[ -s "$destination" ] || fail "property list $source is empty"
}

xml_scalar() {
	local file=$1 key=$2
	awk -v key="$key" '
		BEGIN { keytag = "<key>" key "</key>"; found = 0 }
		{
			line = $0
			sub(/^[[:space:]]+/, "", line)
			if (line == keytag) {
				while ((getline line) > 0) {
					sub(/^[[:space:]]+/, "", line)
					if (line == "") continue
					if (line ~ /^<string>.*<\/string>$/) {
						sub(/^<string>/, "", line); sub(/<\/string>$/, "", line)
						print line; found = 1; exit
					}
					if (line ~ /^<integer>.*<\/integer>$/) {
						sub(/^<integer>/, "", line); sub(/<\/integer>$/, "", line)
						print line; found = 1; exit
					}
					if (line ~ /^<date>.*<\/date>$/) {
						sub(/^<date>/, "", line); sub(/<\/date>$/, "", line)
						print line; found = 1; exit
					}
					if (line == "<true/>") { print "true"; found = 1; exit }
					if (line == "<false/>") { print "false"; found = 1; exit }
					exit
				}
			}
		}
		END { if (!found) exit 1 }
	' "$file"
}

xml_dict() {
	local file=$1 key=$2 destination=$3
	awk -v key="$key" '
		BEGIN { keytag = "<key>" key "</key>"; found = 0 }
		{
			line = $0
			sub(/^[[:space:]]+/, "", line)
			if (line == keytag) { looking = 1; next }
			if (looking && line == "<dict>") {
				started = 1; depth = 1; looking = 0; next
			}
			if (looking && line != "") exit 1
			if (started) {
				if (line == "<dict>") depth++
				if (line == "</dict>") {
					depth--
					if (depth == 0) { found = 1; exit }
				}
				print line
			}
		}
		END { if (!found) exit 1 }
	' "$file" > "$destination"
}

xml_array_has() {
	local file=$1 key=$2 wanted=$3
	awk -v key="$key" -v wanted="$wanted" '
		BEGIN { keytag = "<key>" key "</key>"; found = 0 }
		{
			line = $0
			sub(/^[[:space:]]+/, "", line)
			if (line == keytag) { looking = 1; next }
			if (looking && line == "<array>") { started = 1; looking = 0; next }
			if (looking && line != "") exit 1
			if (started) {
				if (line == "</array>") exit
				if (line ~ /^<string>.*<\/string>$/) {
					sub(/^<string>/, "", line); sub(/<\/string>$/, "", line)
					if (line == wanted) { found = 1; exit }
				}
			}
		}
		END { exit !found }
	' "$file"
}

xml_keys() {
	sed -n 's/.*<key>\(.*\)<\/key>.*/\1/p' "$1" | sort -u
}

expect_scalar() {
	local file=$1 key=$2 expected=$3 label=$4 actual
	if ! actual=$(xml_scalar "$file" "$key"); then
		fail "$label is missing $key"
	fi
	[ "$actual" = "$expected" ] || fail "$label $key is unexpected"
}

check_usage_background_url() {
	local xml=$1 label=$2 key value
	for key in \
		NSLocationWhenInUseUsageDescription \
		NSLocationAlwaysAndWhenInUseUsageDescription \
		NSHealthShareUsageDescription \
		NSMotionUsageDescription \
		NSBluetoothAlwaysUsageDescription; do
		if ! value=$(xml_scalar "$xml" "$key"); then
			fail "$label is missing $key"
		fi
		[ -n "$value" ] || fail "$label has an empty $key"
	done
	xml_array_has "$xml" UIBackgroundModes location ||
		fail "$label does not declare background mode location"
	xml_array_has "$xml" UIBackgroundModes bluetooth-central ||
		fail "$label does not declare background mode bluetooth-central"
	grep -Fq '<key>CFBundleURLSchemes</key>' "$xml" ||
		fail "$label lacks CFBundleURLSchemes"
	grep -Fq '<string>quant</string>' "$xml" ||
		fail "$label does not declare the quant URL scheme"
}

read_repo_config() {
	local config="$repo/leptoskit.toml" manifest="$repo/Cargo.toml" workspace_version
	[ -f "$config" ] || fail "leptoskit.toml is missing"
	[ -f "$manifest" ] || fail "Cargo.toml is missing"
	app_name=$(awk -F'"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*name[[:space:]]*=/{print $2; exit}' "$config")
	app_version=$(awk -F'"' '/^\[app\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*version[[:space:]]*=/{print $2; exit}' "$config")
	bundle_id=$(awk -F'"' '/^\[targets\.ios\.native\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*package_id[[:space:]]*=/{print $2; exit}' "$config")
	if [ -z "$bundle_id" ]; then
		bundle_id=$(awk -F'"' '/^\[native\]$/{s=1;next} /^\[/{s=0} s && $0 ~ /^[[:space:]]*package_id[[:space:]]*=/{print $2; exit}' "$config")
	fi
	reject_multiline "app.name" "$app_name"
	reject_multiline "app.version" "$app_version"
	reject_multiline "bundle id" "$bundle_id"
	[ -n "$app_name" ] || fail "leptoskit.toml is missing app.name"
	workspace_version=$(require_workspace_version "$manifest" "$app_version") ||
		fail "app.version must match Cargo.toml workspace.package.version"
	reject_multiline "workspace.package.version" "$workspace_version"
	[ "$bundle_id" = "$BUNDLE_ID" ] || fail "iOS bundle id must be $BUNDLE_ID"
	[ "$app_version" = "$version" ] || fail "requested version does not match app.version"
	build_number=$(read_build_number "$repo/build.json") ||
		fail "build.json must contain a single positive integer build"
}

project_values() {
	local project=$1 key=$2
	grep -oE "${key}[[:space:]]*=[[:space:]]*(\"[^\"]+\"|[^;[:space:]]+)[[:space:]]*;" "$project" |
		sed -E 's/^[^=]*=[[:space:]]*//; s/[[:space:]]*;$//; s/^"//; s/"$//'
}

check_generated_project() {
	local project="$generated/Host.xcodeproj/project.pbxproj"
	local values value count app_count uitest_count expected raw candidate canonical_candidate count_entitlements
	[ -f "$project" ] || fail "generated Xcode project is missing"

	app_count=0
	uitest_count=0
	values=$(project_values "$project" PRODUCT_BUNDLE_IDENTIFIER || true)
	[ -n "$values" ] || fail "generated project has no PRODUCT_BUNDLE_IDENTIFIER"
	while IFS= read -r value; do
		[ -n "$value" ] || continue
		case "$value" in
		"$BUNDLE_ID") app_count=$((app_count + 1)) ;;
		"$BUNDLE_ID.uitests") uitest_count=$((uitest_count + 1)) ;;
		*) fail "generated project has unexpected PRODUCT_BUNDLE_IDENTIFIER '$value'" ;;
		esac
	done <<EOF
$values
EOF
	[ "$app_count" -ge 2 ] || fail "generated project must assign the app bundle id to both configurations"
	[ "$uitest_count" -ge 1 ] || fail "generated project must keep the UI test bundle id separate"

	count=0
	values=$(project_values "$project" IPHONEOS_DEPLOYMENT_TARGET || true)
	[ -n "$values" ] || fail "generated project has no IPHONEOS_DEPLOYMENT_TARGET"
	while IFS= read -r value; do
		[ -n "$value" ] || continue
		[ "$value" = "$MINIMUM_IOS" ] ||
			fail "generated project deployment target must stay $MINIMUM_IOS (found $value)"
		count=$((count + 1))
	done <<EOF
$values
EOF
	[ "$count" -ge 1 ] || fail "generated project deployment target is missing"

	count=0
	values=$(project_values "$project" MARKETING_VERSION || true)
	[ -n "$values" ] || fail "generated project has no MARKETING_VERSION"
	while IFS= read -r value; do
		[ -n "$value" ] || continue
		[ "$value" = "$version" ] || fail "generated project MARKETING_VERSION must be $version"
		count=$((count + 1))
	done <<EOF
$values
EOF
	[ "$count" -ge 1 ] || fail "generated project MARKETING_VERSION is missing"

	expected=$(cd "$generated" && pwd -P)/App.entitlements
	[ -f "$expected" ] || fail "generated App.entitlements is missing"
	count_entitlements=0
	values=$(project_values "$project" CODE_SIGN_ENTITLEMENTS || true)
	while IFS= read -r raw; do
		[ -n "$raw" ] || continue
		case "$raw" in
		/*) candidate=$raw ;;
		*) candidate="$repo/$raw" ;;
		esac
		canonical_candidate=$(cd "$(dirname "$candidate")" 2>/dev/null && pwd -P)/$(basename "$candidate")
		[ "$canonical_candidate" = "$expected" ] ||
			fail "generated project CODE_SIGN_ENTITLEMENTS does not point at .leptoskit/ios/App.entitlements"
		count_entitlements=$((count_entitlements + 1))
	done <<EOF
$values
EOF
	[ "$count_entitlements" -ge 2 ] ||
		fail "generated project must set CODE_SIGN_ENTITLEMENTS for both configurations"

	convert_plist "$generated/Info.plist" "$verify_tmp/generated-info.xml"
	local gen_info="$verify_tmp/generated-info.xml"
	expect_scalar "$gen_info" CFBundleIdentifier "$BUNDLE_ID" "generated Info.plist"
	expect_scalar "$gen_info" CFBundleExecutable "App" "generated Info.plist"
	expect_scalar "$gen_info" CFBundlePackageType "APPL" "generated Info.plist"
	value=$(xml_scalar "$gen_info" CFBundleShortVersionString)
	[ "$value" = '$(MARKETING_VERSION)' ] || [ "$value" = "$version" ] ||
		fail "generated Info.plist version placeholder is unexpected"
	value=$(xml_scalar "$gen_info" CFBundleVersion)
	case "$value" in
	'$('*) ;;
	*) fail "generated Info.plist must take CFBundleVersion from build settings" ;;
	esac
	check_usage_background_url "$gen_info" "generated Info.plist"

	convert_plist "$generated/App.entitlements" "$verify_tmp/generated-entitlements.xml"
	local gen_ent="$verify_tmp/generated-entitlements.xml"
	[ "$(xml_keys "$gen_ent")" = "com.apple.developer.healthkit" ] ||
		fail "generated App.entitlements must contain exactly the HealthKit entitlement"
	expect_scalar "$gen_ent" com.apple.developer.healthkit true "generated App.entitlements"
}

check_built_app() {
	local app_dir=$1 label=$2
	local info="$app_dir/Info.plist"
	[ -d "$app_dir" ] || fail "$label app bundle is missing"
	[ -f "$info" ] || fail "$label Info.plist is missing"
	convert_plist "$info" "$verify_tmp/$label-info.xml"
	local xml="$verify_tmp/$label-info.xml"
	expect_scalar "$xml" CFBundleIdentifier "$BUNDLE_ID" "$label"
	expect_scalar "$xml" CFBundleShortVersionString "$version" "$label"
	expect_scalar "$xml" CFBundleVersion "$build_number" "$label"
	expect_scalar "$xml" MinimumOSVersion "$MINIMUM_IOS" "$label"
	expect_scalar "$xml" CFBundleExecutable "App" "$label"
	expect_scalar "$xml" CFBundlePackageType "APPL" "$label"
	expect_scalar "$xml" DTPlatformName "iphoneos" "$label"
	check_usage_background_url "$xml" "$label"
	[ -f "$app_dir/App" ] && [ -s "$app_dir/App" ] ||
		fail "$label executable is missing or empty"
}

check_profile_plist() {
	local xml=$1 expected_team=$2 label=$3
	local uuid name expiration now key keys allowed team_identifier
	if ! uuid=$(xml_scalar "$xml" UUID); then
		fail "$label provisioning profile lacks a UUID"
	fi
	printf '%s' "$uuid" | grep -Eq '^[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}$' ||
		fail "$label provisioning profile UUID is invalid"
	if ! name=$(xml_scalar "$xml" Name); then
		fail "$label provisioning profile lacks a Name"
	fi
	[ -n "$name" ] || fail "$label provisioning profile has an empty Name"
	xml_array_has "$xml" TeamIdentifier "$expected_team" ||
		fail "$label provisioning profile team does not match APPLE_TEAM_ID"
	if grep -Fq '<key>ProvisionedDevices</key>' "$xml"; then
		fail "$label provisioning profile is not an App Store distribution profile"
	fi
	if grep -Fq '<key>ProvisionsAllDevices</key>' "$xml"; then
		[ "$(xml_scalar "$xml" ProvisionsAllDevices || true)" = "false" ] ||
			fail "$label provisioning profile is not an App Store distribution profile"
	fi
	if ! expiration=$(xml_scalar "$xml" ExpirationDate); then
		fail "$label provisioning profile lacks ExpirationDate"
	fi
	printf '%s' "$expiration" | grep -Eq '^[0-9]{4}-[0-9]{2}-[0-9]{2}T' ||
		fail "$label provisioning profile expiration date is invalid"
	now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
	[[ "$expiration" > "$now" ]] || fail "$label provisioning profile is expired"

	xml_dict "$xml" Entitlements "$verify_tmp/$label-profile-entitlements.xml" ||
		fail "$label provisioning profile lacks Entitlements"
	local ent="$verify_tmp/$label-profile-entitlements.xml"
	keys=$(xml_keys "$ent")
	allowed="application-identifier com.apple.developer.team-identifier get-task-allow keychain-access-groups com.apple.developer.healthkit beta-reports-active"
	for key in $keys; do
		case " $allowed " in
		*" $key "*) ;;
		*) fail "$label provisioning profile contains unexpected entitlement $key" ;;
		esac
	done
	expect_scalar "$ent" application-identifier "$expected_team.$BUNDLE_ID" "$label profile"
	team_identifier=$(xml_scalar "$ent" com.apple.developer.team-identifier || true)
	if [ -n "$team_identifier" ] && [ "$team_identifier" != "$expected_team" ]; then
		fail "$label provisioning profile team identifier does not match"
	fi
	expect_scalar "$ent" get-task-allow false "$label profile"
	expect_scalar "$ent" com.apple.developer.healthkit true "$label profile"
	if grep -Fq '<key>keychain-access-groups</key>' "$ent"; then
		xml_array_has "$ent" keychain-access-groups "$expected_team.$BUNDLE_ID" ||
			fail "$label provisioning profile keychain group does not match"
	fi
}

check_signed_app() {
	local app_dir=$1 label=$2 profile_file=$3 expected_team=$4
	local embedded="$app_dir/embedded.mobileprovision"
	check_built_app "$app_dir" "$label"
	[ -f "$embedded" ] || fail "$label does not embed a provisioning profile"
	cmp -s "$profile_file" "$embedded" ||
		fail "$label embedded provisioning profile does not match the supplied profile"
	if ! security cms -D -i "$embedded" >"$verify_tmp/$label-profile-raw.plist" 2>/dev/null; then
		fail "$label provisioning profile could not be decoded"
	fi
	convert_plist "$verify_tmp/$label-profile-raw.plist" "$verify_tmp/$label-profile.xml"
	check_profile_plist "$verify_tmp/$label-profile.xml" "$expected_team" "$label"

	codesign --verify --deep --strict --verbose=2 "$app_dir" >/dev/null 2>&1 ||
		fail "$label failed codesign --verify"

	if ! codesign -d --entitlements :- "$app_dir" >"$verify_tmp/$label-entitlements-raw.txt" 2>&1; then
		fail "$label signed entitlements could not be read"
	fi
	awk '/<\?xml/{started=1} started{print} /<\/plist>/{if(started) exit}' \
		"$verify_tmp/$label-entitlements-raw.txt" >"$verify_tmp/$label-entitlements-raw.plist"
	[ -s "$verify_tmp/$label-entitlements-raw.plist" ] ||
		fail "$label did not expose an entitlements plist"
	convert_plist "$verify_tmp/$label-entitlements-raw.plist" "$verify_tmp/$label-entitlements.xml"
	local ent="$verify_tmp/$label-entitlements.xml"
	local key keys
	keys=$(xml_keys "$ent")
	for key in $keys; do
		case " $ALLOWED_SIGNED_ENTITLEMENTS " in
		*" $key "*) ;;
		*) fail "$label signature has unexpected entitlement $key" ;;
		esac
	done
	expect_scalar "$ent" com.apple.developer.healthkit true "$label signature"
	expect_scalar "$ent" get-task-allow false "$label signature"
	expect_scalar "$ent" application-identifier "$expected_team.$BUNDLE_ID" "$label signature"
	expect_scalar "$ent" com.apple.developer.team-identifier "$expected_team" "$label signature"
	if grep -Fq '<key>keychain-access-groups</key>' "$ent"; then
		xml_array_has "$ent" keychain-access-groups "$expected_team.$BUNDLE_ID" ||
			fail "$label signed keychain access group does not match"
	fi

	if ! codesign -dv --verbose=4 "$app_dir" >"$verify_tmp/$label-details.txt" 2>&1; then
		fail "$label signature details could not be read"
	fi
	local identifier team_line authorities count first_authority
	identifier=$(sed -n 's/^Identifier=//p' "$verify_tmp/$label-details.txt" | head -n 1)
	[ "$identifier" = "$BUNDLE_ID" ] || fail "$label signature identifier does not match"
	team_line=$(sed -n 's/^TeamIdentifier=//p' "$verify_tmp/$label-details.txt" | head -n 1)
	[ "$team_line" = "$expected_team" ] || fail "$label signature team does not match"
	if grep -Eq '^Signature=adhoc$' "$verify_tmp/$label-details.txt"; then
		fail "$label is ad-hoc signed"
	fi
	authorities=$(sed -n 's/^Authority=//p' "$verify_tmp/$label-details.txt")
	[ -n "$authorities" ] || fail "$label has no signing authority"
	first_authority=$(printf '%s\n' "$authorities" | head -n 1)
	case "$first_authority" in
	"Apple Distribution"*|"iPhone Distribution"*) ;;
	*) fail "$label is not signed with an Apple Distribution identity" ;;
	esac
	count=$(printf '%s\n' "$authorities" | grep -c .)
	[ "$count" -le 3 ] || fail "$label has an unexpected certificate chain"
}

check_archive() {
	[ -d "$archive" ] || fail "Xcode archive is missing: $archive"
	[ -f "$archive/Info.plist" ] || fail "archive Info.plist is missing"
	convert_plist "$archive/Info.plist" "$verify_tmp/archive-info.xml"
	xml_dict "$verify_tmp/archive-info.xml" ApplicationProperties "$verify_tmp/archive-properties.xml" ||
		fail "archive Info.plist lacks ApplicationProperties"
	local props="$verify_tmp/archive-properties.xml"
	local props_team signing_identity
	expect_scalar "$props" CFBundleIdentifier "$BUNDLE_ID" "archive application"
	expect_scalar "$props" CFBundleShortVersionString "$version" "archive application"
	expect_scalar "$props" CFBundleVersion "$build_number" "archive application"
	props_team=$(xml_scalar "$props" Team || true)
	if [ -n "$props_team" ] && [ "$props_team" != "$team_id" ]; then
		fail "archive team does not match APPLE_TEAM_ID"
	fi
	signing_identity=$(xml_scalar "$props" SigningIdentity || true)
	if [ -n "$signing_identity" ]; then
		case "$signing_identity" in
		"Apple Distribution"*|"iPhone Distribution"*) ;;
		*) fail "archive signing identity is not an Apple Distribution identity" ;;
		esac
	fi
	local archive_app="$archive/Products/Applications/App.app"
	[ -d "$archive_app" ] || fail "archive does not contain Products/Applications/App.app"
	check_signed_app "$archive_app" "archive" "$profile" "$team_id"
}

check_ipa() {
	[ -f "$ipa" ] && [ -s "$ipa" ] || fail "exported IPA is missing or empty"
	local entries="$verify_tmp/ipa-entries.txt"
	local entry norm lower
	if ! unzip -Z1 "$ipa" >"$entries" 2>/dev/null; then
		fail "IPA is not a readable zip archive"
	fi
	while IFS= read -r entry; do
		[ -n "$entry" ] || continue
		norm=${entry%/}
		case "$norm" in
		Payload|Payload/App.app) continue ;;
		Payload/App.app/*) ;;
		*) fail "IPA contains content outside Payload/App.app" ;;
		esac
		case "/$norm/" in
		*/../*) fail "IPA contains path traversal" ;;
		esac
		lower=$(printf '%s' "$norm" | tr '[:upper:]' '[:lower:]')
		case "$lower" in
		payload/app.app/embedded.mobileprovision) ;;
		*.mobileprovision) fail "IPA contains an unexpected provisioning profile" ;;
		*.p8|*.p12|*.pfx|*.key|*.keychain|*.keychain-db|*/private_keys/*|*keychain*)
			fail "IPA contains credential material" ;;
		esac
	done < "$entries"
	grep -Fxq 'Payload/App.app/Info.plist' "$entries" || fail "IPA is missing Info.plist"
	grep -Fxq 'Payload/App.app/App' "$entries" || fail "IPA is missing App executable"
	grep -Fxq 'Payload/App.app/embedded.mobileprovision' "$entries" ||
		fail "IPA is missing embedded.mobileprovision"

	local extract="$verify_tmp/ipa"
	mkdir -p "$extract"
	unzip -qq "$ipa" -d "$extract" >/dev/null 2>&1 || fail "IPA could not be extracted"
	if find "$extract" -type l | grep -q .; then
		fail "IPA contains a symbolic link"
	fi
	local ipa_app="$extract/Payload/App.app"
	[ -d "$ipa_app" ] || fail "IPA does not extract Payload/App.app"
	check_signed_app "$ipa_app" "ipa" "$profile" "$team_id"
}

read_repo_config
check_generated_project

case "$mode" in
unsigned)
	[ -n "$app" ] || fail "--app is required for unsigned verification"
	app=$(cd "$app" && pwd -P) || fail "built app bundle is missing"
	check_built_app "$app" "app"
	printf 'verified unsigned iOS app %s %s build %s (iOS %s)\n' \
		"$BUNDLE_ID" "$version" "$build_number" "$MINIMUM_IOS"
	;;
signed)
	for name in archive ipa profile team_id; do
		eval "value=\${$name:-}"
		[ -n "$value" ] || fail "--${name//_/-} is required for signed verification"
	done
	printf '%s' "$team_id" | grep -Eq '^[A-Z0-9]{10}$' || fail "team id is invalid"
	archive=$(cd "$archive" && pwd -P) || fail "Xcode archive is missing"
	ipa=$(cd "$(dirname "$ipa")" && pwd -P)/$(basename "$ipa") || fail "IPA path is invalid"
	profile=$(cd "$(dirname "$profile")" && pwd -P)/$(basename "$profile") || fail "profile path is invalid"
	[ -f "$profile" ] || fail "supplied provisioning profile is missing"
	check_archive
	check_ipa
	printf 'verified signed iOS archive and IPA %s %s build %s (iOS %s)\n' \
		"$BUNDLE_ID" "$version" "$build_number" "$MINIMUM_IOS"
	;;
esac
