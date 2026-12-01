#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
generated=.leptoskit/watchos
host=platforms/watchos

for file in Info.plist WatchApp.entitlements WatchHost.xcconfig GeneratedPlugins.swift \
    registrant.rs capabilities.json bundle/app.wasm bundle/runtime.json
do
    if [ ! -s "$generated/$file" ]; then
        echo "error: missing $generated/$file from leptoskit native prepare watchos" >&2
        exit 1
    fi
done

# Resolve the Swift sources from the same locked SDK checkout as the Rust host.
metadata=$(cargo metadata --locked --format-version 1 --filter-platform arm64_32-apple-watchos)
sdk_crates=$(
    printf '%s\n' "$metadata" | jq -er '.packages[] | select(.name == "leptoskit_bridge_ffi")
        | .manifest_path | sub("/leptoskit_bridge_ffi/Cargo.toml$"; "")'
)
test -f "$sdk_crates/leptoskit_bridge_ffi/Package.swift"
temp=$(mktemp -d "$generated/xcode.XXXXXX")
trap 'rm -rf "$temp"' EXIT

# Stage watch-specific Swift fixes without modifying Cargo's shared SDK checkout.
mkdir "$temp/swift-sdk"
for package in leptoskit_bridge_ffi leptoskit_sensor leptoskit_plugin_battery \
    leptoskit_plugin_ble leptoskit_plugin_health leptoskit_plugin_location \
    leptoskit_plugin_pedometer leptoskit_plugin_secure_store leptoskit_plugin_sensors \
    leptoskit_plugin_thermal leptoskit_plugin_watch_sync leptoskit_plugin_wearable
do
    rsync -r --exclude='.*' "$sdk_crates/$package" "$temp/swift-sdk/"
done
patch -d "$temp/swift-sdk" -p1 -F0 -s -f < "$host/sdk-watchos.patch"
rsync -r --delete "$temp/swift-sdk/" "$generated/swift-sdk/"

cp "$generated/Info.plist" "$temp/Quant-Info.plist"
cp "$generated/WatchApp.entitlements" "$temp/Quant.entitlements"

# Keep the SDK's capabilities, identifier, and version and supply Quant's
# user-facing purpose strings. The current extension uses WidgetKit.
for key in CFBundleDisplayName NSHealthShareUsageDescription NSHealthUpdateUsageDescription \
    NSMotionUsageDescription NSLocationWhenInUseUsageDescription \
    NSLocationAlwaysAndWhenInUseUsageDescription NSBluetoothAlwaysUsageDescription
do
    value=$(plutil -extract "$key" raw "$host/Info.plist")
    plutil -replace "$key" -string "$value" "$temp/Quant-Info.plist"
done
if plutil -type CLKComplicationSupportedFamilies "$temp/Quant-Info.plist" >/dev/null 2>&1; then
    plutil -remove CLKComplicationSupportedFamilies "$temp/Quant-Info.plist"
fi
/usr/libexec/PlistBuddy -c "Merge $host/Complication.entitlements" "$temp/Quant.entitlements"

version=$(plutil -extract CFBundleShortVersionString raw "$temp/Quant-Info.plist")
bundle_id=$(plutil -extract CFBundleIdentifier raw "$temp/Quant-Info.plist")
printf 'MARKETING_VERSION = %s\nQUANT_WATCH_BUNDLE_ID = %s\n' "$version" "$bundle_id" \
    > "$temp/Metadata.xcconfig"

for file in Quant-Info.plist Quant.entitlements Metadata.xcconfig; do
    mv "$temp/$file" "$generated/$file"
done
rsync -r --delete --exclude='.*' assets/app/ "$generated/assets/"
