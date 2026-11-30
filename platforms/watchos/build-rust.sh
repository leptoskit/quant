#!/bin/sh
set -eu

case "$PLATFORM_NAME:$ARCHS" in
    watchos:arm64_32) target=arm64_32-apple-watchos ;;
    watchsimulator:arm64) target=aarch64-apple-watchos-sim ;;
    watchsimulator:x86_64) target=x86_64-apple-watchos-sim ;;
    *)
        echo "error: unsupported Quant watch Rust target ($PLATFORM_NAME: $ARCHS)" >&2
        exit 1
        ;;
esac

case "$CONFIGURATION" in
    Debug) set -- ;;
    Release) set -- --release ;;
    *)
        echo "error: unsupported Quant watch build configuration ($CONFIGURATION)" >&2
        exit 1
        ;;
esac

cd "$SRCROOT/../.."
export WATCHOS_DEPLOYMENT_TARGET
# Cargo also compiles macOS build scripts and proc macros.
unset SDKROOT
messages=$(mktemp "$DERIVED_FILE_DIR/rust-build.XXXXXX")
trap 'rm -f "$messages"' EXIT
if ! cargo rustc --locked --package quant_watchos --lib --target "$target" \
    -Zbuild-std=std,panic_abort "$@" --message-format=json \
    -- --print native-static-libs > "$messages"
then
    jq -r 'select(.reason == "compiler-message") | .message.rendered // empty' "$messages" >&2
    exit 1
fi

archive=$(jq -er '
    select(.reason == "compiler-artifact" and .target.name == "leptoskit_app")
    | .filenames[] | select(endswith("/libleptoskit_app.a"))
' "$messages")
xcrun lipo -verify_arch "$ARCHS" "$archive"
jq -er '
    select(.reason == "compiler-message")
    | .message.message | select(startswith("native-static-libs: "))
    | ltrimstr("native-static-libs: ")
' "$messages" > "$DERIVED_FILE_DIR/RustLinkFlags"
cp "$archive" "$DERIVED_FILE_DIR/libleptoskit_bridge_ffi.a"
