#!/bin/sh
# Build against a local leptoskit checkout instead of the pinned release.
#
#   LEPTOSKIT_SDK=~/src/leptoskit scripts/local-sdk.sh   # write .cargo/config.toml
#   scripts/local-sdk.sh --off                           # back to the pin
#
# It writes a Cargo `[patch.crates-io]` for every leptoskit crate the app uses.
# Build the CLI from the same checkout (`cargo build -p leptoskit_cli` there), so
# its Swift and Kotlin host sources match the crates.
#
# Cargo matches a patch by version, so the checkout has to carry the version the
# workspace pins. A checkout of a different release is refused with the pin to
# move, rather than silently ignored.
set -eu
cd "$(dirname "$0")/.."
config=.cargo/config.toml

if [ "${1:-}" = "--off" ]; then
	rm -f "$config"
	echo "using the pinned leptoskit release"
	exit 0
fi

sdk=${LEPTOSKIT_SDK:?set LEPTOSKIT_SDK to a leptoskit checkout}
sdk=$(cd "$sdk" && pwd)
[ -f "$sdk/crates/leptoskit/Cargo.toml" ] || {
	echo "$sdk is not a leptoskit checkout" >&2
	exit 1
}
pinned=$(sed -n 's/^leptoskit = { version = "=\([0-9][0-9.]*\)".*/\1/p' Cargo.toml | head -n 1)
checkout=$(sed -n 's/^version = "\([0-9][0-9.]*\)".*/\1/p' "$sdk/crates/leptoskit/Cargo.toml" | head -n 1)
[ -n "$pinned" ] || {
	echo "Cargo.toml has no exact leptoskit version pin" >&2
	exit 1
}
if [ "$checkout" != "$pinned" ]; then
	echo "$sdk is leptoskit ${checkout:-of unknown version}, but the workspace pins $pinned." >&2
	echo "Check the pinned release out, or move the workspace pins to the checkout." >&2
	echo "Once that release is published, scripts/update-leptoskit.py --version $checkout does it." >&2
	exit 1
fi

mkdir -p .cargo
{
	echo "# Written by scripts/local-sdk.sh; remove with --off."
	echo '[patch.crates-io]'
	for crate in leptoskit leptoskit_bridge leptoskit_bridge_ffi leptoskit_build \
		leptoskit_native leptoskit_router leptoskit_axum leptoskit_db leptoskit_rpc \
		leptoskit_plugin_app_usage leptoskit_plugin_autostart leptoskit_plugin_background \
		leptoskit_plugin_battery leptoskit_plugin_ble leptoskit_plugin_device_keys \
		leptoskit_plugin_health leptoskit_plugin_location leptoskit_plugin_menu \
		leptoskit_plugin_notifications leptoskit_plugin_pedometer leptoskit_plugin_secure_store \
		leptoskit_plugin_sensors leptoskit_plugin_thermal leptoskit_plugin_tray \
		leptoskit_plugin_watch_sync leptoskit_plugin_wearable leptoskit_sensor \
		leptoskit_skribble leptoskit_testing leptoskit_wasm leptoskit_watch leptoskit_watchos \
		leptoskit_wearos; do
		echo "$crate = { path = \"$sdk/crates/$crate\" }"
	done
} >"$config"
echo "using leptoskit $checkout from $sdk"
