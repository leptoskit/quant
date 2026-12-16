#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
root=$PWD
generated="$root/.leptoskit/watchos"
project=platforms/watchos/WatchHost.xcodeproj
app_id=dev.leptoskit.quant.watchkitapp
minimum=10.0

fail() {
	printf 'error: %s\n' "$*" >&2
	exit 1
}

usage() {
	cat <<'USAGE'
Usage: scripts/watchos-device.sh [doctor|build|inspect] [device|simulator]

Build and inspect an unsigned Release package. The default is build device.
Both destinations are generic. These commands require no attached or booted device.
USAGE
}

configure_destination() {
	case "$1" in
		device)
			sdk=watchos
			destination="generic/platform=watchOS"
			arch=arm64_32
			platform=WATCHOS
			plist_platform=WatchOS
			;;
		simulator)
			sdk=watchsimulator
			destination="generic/platform=watchOS Simulator"
			arch=$(uname -m)
			platform=WATCHOSSIMULATOR
			plist_platform=WatchSimulator
			;;
		*) fail "unknown watchOS destination '$1' (use device or simulator)" ;;
	esac
	derived="$generated/build-$sdk"
	app="$derived/Build/Products/Release-$sdk/QuantWatch.app"
	archive="$derived/Build/Intermediates.noindex/WatchHost.build/Release-$sdk/QuantWatch.build/DerivedSources/libleptoskit_bridge_ffi.a"
}

doctor() {
	for tool in cargo rustc leptoskit xcodebuild jq perl rsync patch; do
		command -v "$tool" >/dev/null || fail "$tool is required (see platforms/watchos/README.md)"
	done
	xcodebuild -version
	xcrun --sdk "$sdk" --show-sdk-path
	leptoskit --version
	rustc --version
	local sysroot
	sysroot=$(rustc --print sysroot)
	[[ -f "$sysroot/lib/rustlib/src/rust/library/Cargo.lock" ]] ||
		fail "the pinned toolchain needs a complete rust-src component"
}

check_plist() {
	local plist=$1 key=$2 expected=$3 actual
	actual=$(plutil -extract "$key" raw "$plist")
	[[ "$actual" == "$expected" ]] ||
		fail "$plist has $key '$actual', expected '$expected'"
}

check_macho() {
	local file=$1 members=$2 actual
	[[ -s "$file" ]] || fail "missing Mach-O file $file"
	actual=$(xcrun lipo -archs "$file")
	[[ "$actual" == "$arch" ]] || fail "$file has architecture '$actual', expected '$arch'"

	# Each archive member must carry a watchOS build version. Compare its
	# count with ar so an object omitted by otool cannot pass the check.
	xcrun otool -lv "$file" | awk -v file="$file" -v platform="$platform" \
		-v minimum="$minimum" -v members="$members" '
		$NF == "LC_BUILD_VERSION" { build_versions++ }
		$1 == "platform" && $2 == platform { platforms++ }
		$1 == "minos" && $2 == minimum { minima++ }
		END {
			if (members < 1 || build_versions != members ||
			    platforms != members || minima != members) {
				printf "error: %s: expected %d %s %s build versions, found %d build versions, %d matching platforms and %d matching minima\n",
				    file, members, platform, minimum, build_versions, platforms, minima > "/dev/stderr"
				exit 1
			}
		}'
	printf '%s %s %s %s (%s Mach-O files)\n' "$file" "$arch" "$platform" "$minimum" "$members"
}

inspect() {
	local extension="$app/PlugIns/QuantComplication.appex"
	local plist bundle executable members

	for bundle in "$app" "$extension"; do
		executable=${bundle##*/}
		executable=${executable%.*}
		plist="$bundle/Info.plist"
		check_plist "$plist" CFBundleExecutable "$executable"
		check_plist "$plist" CFBundleSupportedPlatforms.0 "$plist_platform"
		check_plist "$plist" MinimumOSVersion "$minimum"
		[[ -x "$bundle/$executable" ]] || fail "missing executable $bundle/$executable"
		check_macho "$bundle/$executable" 1
	done
	check_plist "$app/Info.plist" CFBundleIdentifier "$app_id"
	check_plist "$extension/Info.plist" CFBundleIdentifier "$app_id.complication"
	check_plist "$extension/Info.plist" NSExtension.NSExtensionPointIdentifier com.apple.widgetkit-extension
	printf 'Bundle identifiers %s and %s.complication\n' "$app_id" "$app_id"

	local resource
	for resource in bundle/app.wasm bundle/runtime.json capabilities.json; do
		[[ -s "$app/$resource" ]] || fail "missing bundle resource $resource"
		cmp "$generated/$resource" "$app/$resource"
	done
	[[ "$(od -An -tx1 -N8 "$app/bundle/app.wasm" | tr -d ' \n')" == 0061736d01000000 ]] ||
		fail "invalid Wasm header in $app/bundle/app.wasm"
	jq -e '.shell == "mobile-v1/watchos"' "$app/bundle/runtime.json" >/dev/null
	jq -e '.platform == "watchos"' "$app/capabilities.json" >/dev/null
	diff -qr "$generated/assets" "$app/assets"
	[[ -s "$app/assets/tray/icon.png" ]] || fail "missing whelmo tray icon"
	printf 'Bundle resources match the generated guest and assets\n'

	members=$(xcrun llvm-ar t "$archive" | awk 'END { print NR }')
	check_macho "$archive" "$members"
}

build() {
	doctor
	# This SDK pin prepares an arm64 device archive at its Rust minimum of
	# watchOS 26. Xcode links its own archive for the selected destination.
	env -u SDKROOT CARGO_UNSTABLE_BUILD_STD=std,panic_abort WATCHOS_DEPLOYMENT_TARGET=26.0 \
		leptoskit --app-target watchos native prepare watchos --release
	sh platforms/watchos/prepare-xcode.sh
	env -u LD -u LDPLUSPLUS xcodebuild -project "$project" -scheme WatchHost \
		-configuration Release -sdk "$sdk" -destination "$destination" \
		-derivedDataPath "$derived" ARCHS="$arch" CODE_SIGNING_ALLOWED=NO build
	inspect
}

[[ $# -le 2 ]] || fail "too many arguments (see --help)"
command=${1-build}
case "$command" in
	help|--help|-h)
		[[ $# == 1 ]] || fail "help takes no arguments"
		usage
		;;
	doctor|build|inspect)
		configure_destination "${2-device}"
		"$command"
		;;
	*) fail "unknown command '$command' (see --help)" ;;
esac
