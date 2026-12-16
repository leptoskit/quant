#!/usr/bin/env bash
# Enforce the macOS runner's Xcode and iOS SDK floors and the pinned CLI
# versions. Xcode 26 and iOS SDK 26 are both required even though the app's
# deployment target stays at iOS 17.0.
set -euo pipefail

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

mode=${1:-}
reject_multiline "--mode" "$mode"
case "$mode" in
--unsigned) require_monosecret=0 ;;
--signed) require_monosecret=1 ;;
*)
	printf 'usage: %s --unsigned|--signed\n' "$0" >&2
	exit 2
	;;
esac

min_xcode=${XCODE_MIN_MAJOR:-26}
min_sdk=${IOS_SDK_MIN_MAJOR:-26}
expected_leptoskit=${LEPTOSKIT_VERSION:-0.5.1}
expected_monosecret=${MONOSECRET_VERSION:-0.5.4}
expected_op=${OP_VERSION:-2.43.0}
reject_multiline "XCODE_MIN_MAJOR" "$min_xcode"
reject_multiline "IOS_SDK_MIN_MAJOR" "$min_sdk"
reject_multiline "LEPTOSKIT_VERSION" "$expected_leptoskit"
reject_multiline "MONOSECRET_VERSION" "$expected_monosecret"
reject_multiline "OP_VERSION" "$expected_op"

printf '%s' "$min_xcode" | grep -Eq '^[0-9]+$' || fail "XCODE_MIN_MAJOR must be a number"
printf '%s' "$min_sdk" | grep -Eq '^[0-9]+$' || fail "IOS_SDK_MIN_MAJOR must be a number"

for tool in xcodebuild xcrun codesign security plutil openssl leptoskit rustup cargo; do
	command -v "$tool" >/dev/null 2>&1 || fail "required tool $tool is missing"
done

if ! xcode_version_output=$(xcodebuild -version 2>/dev/null); then
	fail "could not read the installed Xcode version"
fi
xcode_line=$(printf '%s\n' "$xcode_version_output" | sed -n '1p')
printf '%s' "$xcode_line" | grep -Eq '^Xcode [0-9]+(\.[0-9]+)*' ||
	fail "unexpected xcodebuild version output"
xcode_major=$(printf '%s' "$xcode_line" | sed -E 's/^Xcode ([0-9]+)\..*/\1/')
[ "$xcode_major" -ge "$min_xcode" ] ||
	fail "Xcode $xcode_line is below the required minimum Xcode $min_xcode"

if ! sdk_version=$(xcrun --sdk iphoneos --show-sdk-version 2>/dev/null); then
	fail "the iOS device SDK is not installed"
fi
printf '%s' "$sdk_version" | grep -Eq '^[0-9]+(\.[0-9]+)*$' ||
	fail "unexpected iOS SDK version '$sdk_version'"
sdk_major=$(printf '%s' "$sdk_version" | sed -E 's/^([0-9]+).*/\1/')
[ "$sdk_major" -ge "$min_sdk" ] ||
	fail "iOS SDK $sdk_version is below the required minimum iOS SDK $min_sdk"

if ! sdk_path=$(xcrun --sdk iphoneos --show-sdk-path 2>/dev/null); then
	fail "could not locate the iOS device SDK"
fi
[ -d "$sdk_path" ] || fail "the iOS device SDK path does not exist: $sdk_path"

actual_leptoskit=$(leptoskit --version 2>/dev/null || true)
[ "$actual_leptoskit" = "leptoskit $expected_leptoskit" ] ||
	fail "expected leptoskit $expected_leptoskit, found '${actual_leptoskit:-missing}'"

if ! installed_targets=$(rustup target list --installed 2>/dev/null); then
	fail "could not list installed Rust targets"
fi
printf '%s\n' "$installed_targets" | grep -Fxq 'aarch64-apple-ios' ||
	fail "Rust target aarch64-apple-ios is not installed"

if [ "$require_monosecret" = 1 ]; then
	command -v op >/dev/null 2>&1 || fail "required 1Password CLI op is missing"
	if ! op_version=$(op --version 2>/dev/null); then
		fail "could not read the installed 1Password CLI version"
	fi
	reject_multiline "1Password CLI version" "$op_version"
	printf '%s' "$op_version" | grep -Eq '^[0-9]+(\.[0-9]+)*' ||
		fail "unexpected 1Password CLI version output"
	[ "$op_version" = "$expected_op" ] ||
		fail "expected 1Password CLI $expected_op, found '${op_version:-missing}'"
	actual_monosecret=$(monosecret --version 2>/dev/null || true)
	[ "$actual_monosecret" = "monosecret $expected_monosecret" ] ||
		fail "expected monosecret $expected_monosecret, found '${actual_monosecret:-missing}'"
fi

printf 'verified %s (>= Xcode %s), iOS SDK %s (>= %s), leptoskit %s\n' \
	"$xcode_line" "$min_xcode" "$sdk_version" "$min_sdk" "$expected_leptoskit"
