#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

case "${1:-}" in
	device)
		build=(build)
		sdk=iphoneos
		rust_targets=(AARCH64_APPLE_IOS)
		;;
	simulator)
		build=(native build ios-simulator)
		sdk=iphonesimulator
		rust_targets=(AARCH64_APPLE_IOS_SIM X86_64_APPLE_IOS)
		;;
	*)
		echo "Usage: scripts/build-ios.sh {device|simulator}" >&2
		exit 2
		;;
esac

# Match the generated Xcode project's minimum in Rust, cc-rs, and Clang.
export IPHONEOS_DEPLOYMENT_TARGET=17.0

# Cargo can reuse Rust objects when only the deployment environment changes.
# Include the version in rustflags to invalidate the native build cache.
deployment_flag="--cfg=quant_ios_deployment_target=\"$IPHONEOS_DEPLOYMENT_TARGET\""
if [ "${CARGO_ENCODED_RUSTFLAGS+x}" ]; then
	export CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS:+$CARGO_ENCODED_RUSTFLAGS$'\x1f'}$deployment_flag"
elif [ "${RUSTFLAGS+x}" ]; then
	export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }$deployment_flag"
else
	for target in "${rust_targets[@]}"; do
		flags="CARGO_TARGET_${target}_RUSTFLAGS"
		export "$flags=${!flags:+${!flags} }$deployment_flag"
	done
fi

leptoskit --app-target ios "${build[@]}"
host=.leptoskit/ios
scripts/check-ios-minimum.sh "$sdk" "$IPHONEOS_DEPLOYMENT_TARGET" \
	"$host/lib/libleptoskit_bridge_ffi.a" "$host/build/Build/Products/Debug-$sdk/App.app/App"
