#!/usr/bin/env bash
# Verify the signed phone artifacts against the expected package, version,
# versionCode, SDK levels, ABI and upload certificate fingerprint.
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=scripts/store/android/common.sh
source "$script_dir/common.sh"

usage() {
	echo "usage: verify-artifacts.sh <aab|apk> <artifact> <version_code> <app_version> <cert_sha256>" >&2
	exit 64
}

[[ $# -eq 5 ]] || usage
kind=$1
artifact=$2
version_code=$(android_store_version_code "$3")
app_version=$4
[[ $app_version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] ||
	android_store_die "expected a stable X.Y.Z app version, got '$app_version'"
cert=$(android_store_normalize_sha256 "$5")

case "$kind" in
aab | apk) ;;
*) usage ;;
esac

android_store_regular_file "$artifact" "artifact"
bash "$script_dir/check-archive.sh" "$artifact"

root=$(android_store_root)

verify_aab() {
	local bundletool=${BUNDLETOOL_JAR:-} output status expected reported actual
	[[ -n $bundletool ]] || android_store_die "BUNDLETOOL_JAR is required to verify the AAB"
	android_store_regular_file "$bundletool" "bundletool jar"
	android_store_regular_file "$root/scripts/VerifyAndroidBundle.java" "AAB verifier"

	set +e
	output=$("${JAVA_BIN:-java}" -cp "$bundletool" "$root/scripts/VerifyAndroidBundle.java" \
		android "$artifact" "$version_code" "$cert" 2>&1)
	status=$?
	set -e
	[[ $status -eq 0 ]] || android_store_die "AAB verification failed: $output"

	expected="Verified android AAB: package=$ANDROID_STORE_PACKAGE version=$app_version code=$version_code minSdk=$ANDROID_STORE_MIN_SDK targetSdk=$ANDROID_STORE_TARGET_SDK debuggable=false abi=$ANDROID_STORE_ABI guest=app.wasm"
	grep -Fxq -- "$expected" <<<"$output" ||
		android_store_die "AAB verification did not report the expected package/version/SDK/ABI: $output"
	grep -Fxq -- "certificateSHA256=$cert" <<<"$output" ||
		android_store_die "AAB verification did not report the expected signing certificate"
	reported=$(sed -n 's/^artifactSHA256=//p' <<<"$output" | head -n 1 | tr 'A-F' 'a-f')
	[[ $reported =~ ^[0-9a-f]{64}$ ]] ||
		android_store_die "AAB verification did not report an artifact SHA-256"
	actual=$(android_store_sha256 "$artifact")
	[[ $actual == "$reported" ]] ||
		android_store_die "AAB SHA-256 $actual does not match the verified snapshot $reported"
	printf 'Verified signed phone AAB: package=%s version=%s versionCode=%s cert=%s sha256=%s\n' \
		"$ANDROID_STORE_PACKAGE" "$app_version" "$version_code" "$cert" "$actual"
}

verify_apk() {
	local build_tools=${ANDROID_HOME:-}/build-tools/36.0.0
	local apksigner=${APKSIGNER:-$build_tools/apksigner}
	local aapt2=${AAPT2:-$build_tools/aapt2}
	local signer_output signer_count signer_digest badging package_line
	local actual_name actual_code actual_version actual
	[[ -f $apksigner && ! -L $apksigner && -x $apksigner ]] ||
		android_store_die "apksigner is missing or not executable: $apksigner"
	[[ -f $aapt2 && ! -L $aapt2 && -x $aapt2 ]] ||
		android_store_die "aapt2 is missing or not executable: $aapt2"

	if ! signer_output=$("$apksigner" verify --verbose --print-certs "$artifact" 2>&1); then
		android_store_die "APK signature verification failed: $signer_output"
	fi
	grep -Eq '^Verified using v(2|3) scheme \(APK Signature Scheme v(2|3)\): true$' <<<"$signer_output" ||
		android_store_die "APK is not signed with APK Signature Scheme v2 or v3"
	signer_count=$(grep -Ec '^Signer #[0-9]+ certificate SHA-256 digest:' <<<"$signer_output" || true)
	[[ $signer_count -eq 1 ]] ||
		android_store_die "APK must have exactly one signer, found $signer_count"
	signer_digest=$(sed -n 's/^Signer #[0-9][0-9]* certificate SHA-256 digest: *//p' <<<"$signer_output" |
		head -n 1 | tr -d '[:space:]' | tr 'A-F' 'a-f')
	[[ $signer_digest == "$cert" ]] ||
		android_store_die "APK signing certificate mismatch: got $signer_digest, expected $cert"

	if ! badging=$("$aapt2" dump badging "$artifact" 2>&1); then
		android_store_die "aapt2 could not read the APK manifest: $badging"
	fi
	package_line=$(grep '^package: ' <<<"$badging" | head -n 1 || true)
	[[ -n $package_line ]] || android_store_die "APK badging has no package line"
	actual_name=""
	actual_code=""
	actual_version=""
	if [[ $package_line =~ name=\'([^\']*)\' ]]; then
		actual_name=${BASH_REMATCH[1]}
	fi
	if [[ $package_line =~ versionCode=\'([^\']*)\' ]]; then
		actual_code=${BASH_REMATCH[1]}
	fi
	if [[ $package_line =~ versionName=\'([^\']*)\' ]]; then
		actual_version=${BASH_REMATCH[1]}
	fi
	[[ $actual_name == "$ANDROID_STORE_PACKAGE" ]] ||
		android_store_die "APK package is '$actual_name', expected $ANDROID_STORE_PACKAGE"
	[[ $actual_code == "$version_code" ]] ||
		android_store_die "APK versionCode is '$actual_code', expected $version_code"
	[[ $actual_version == "$app_version" ]] ||
		android_store_die "APK versionName is '$actual_version', expected $app_version"
	grep -Fxq -- "sdkVersion:'$ANDROID_STORE_MIN_SDK'" <<<"$badging" ||
		android_store_die "APK minSdk is not $ANDROID_STORE_MIN_SDK"
	grep -Fxq -- "targetSdkVersion:'$ANDROID_STORE_TARGET_SDK'" <<<"$badging" ||
		android_store_die "APK targetSdk is not $ANDROID_STORE_TARGET_SDK"
	if grep -Fq -- 'application-debuggable' <<<"$badging"; then
		android_store_die "APK is debuggable"
	fi
	grep -Fxq -- "native-code: '$ANDROID_STORE_ABI'" <<<"$badging" ||
		android_store_die "APK native ABI is not limited to $ANDROID_STORE_ABI"

	actual=$(android_store_sha256 "$artifact")
	printf 'Verified signed phone APK: package=%s version=%s versionCode=%s cert=%s sha256=%s\n' \
		"$ANDROID_STORE_PACKAGE" "$app_version" "$version_code" "$cert" "$actual"
}

if [[ $kind == aab ]]; then
	verify_aab
else
	verify_apk
fi
