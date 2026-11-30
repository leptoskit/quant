# Quant on Apple Watch

`WatchHost.xcodeproj` packages Quant's native Wasm guest and its WidgetKit
complication. The app target uses the SDK-generated Rust and Swift registrants.
The complication target has its own bundle identifier and shares Quant's app
group. It shows an empty state until the watch runtime publishes a reading.

## Prepare and inspect the host

Use Xcode with the watchOS SDK, the repository's Rust toolchain, the pinned
Leptoskit CLI, and `jq`. Run from the repository root.

```sh
leptoskit --app-target watchos native prepare watchos --release
sh platforms/watchos/prepare-xcode.sh
xcodebuild -project platforms/watchos/WatchHost.xcodeproj -list
```

The current CLI generates `bundle/app.wasm`, `bundle/runtime.json`,
`capabilities.json`, both registrants, and Apple metadata before its Rust
build fails. Once those files exist, `prepare-xcode.sh` can stage them for
Xcode. It resolves the Swift packages from the locked Cargo SDK checkout and
preserves the generated app identity, background modes, and HealthKit
entitlement. Quant supplies its purpose strings and app group.

Run an unsigned device build with one architecture across the app, extension,
and SDK Swift packages.

```sh
xcodebuild -project platforms/watchos/WatchHost.xcodeproj -scheme WatchHost \
  -configuration Release -sdk watchos -destination 'generic/platform=watchOS' \
  ARCHS=arm64_32 WATCHOS_DEPLOYMENT_TARGET=10.0 CODE_SIGNING_ALLOWED=NO build
```

For the simulator, use `-sdk watchsimulator`, `-destination
'generic/platform=watchOS Simulator'`, and `ARCHS="$(uname -m)"`. The Rust
build phase rebuilds the standard library for the selected Rust target and
uses its static archive and native linker flags. For an extension-only check,
replace `-scheme WatchHost` with `-target QuantComplication` and omit the
destination.

## Current build and runtime limits

- The pinned SDK CLI selects `aarch64-apple-watchos`, whose Rust minimum is
  watchOS 26. The Xcode device build uses `arm64_32-apple-watchos` for the
  stated watchOS 10 baseline. A native `arm64` device slice is still
  unverified. The CLI also passes its app-specific xcconfig to all targets,
  including the extension. Use the Xcode command above for the packaging
  check.
- The Rust archive has two device dependency blockers. Vendored OpenSSL
  cannot configure for watchOS, so the encrypted watch spool needs its own
  watch-compatible SQLCipher integration. The TLS dependency `ring` also
  assumes 64-bit pointers for AArch64 and fails to compile for `arm64_32`.
- The SDK's `LeptosKitBridge` Swift package includes `AVCaptureSession`,
  `PHLivePhotoView`, and `MKMapView`, which are unavailable to watchOS.
  The wearable plugin also loses main-actor isolation in a HealthKit sample
  conversion, and the location plugin needs watchOS implementations for
  its foreground and application-state checks.
- The SDK still needs a watch renderer that drives the Wasm guest and dispatches
  render transactions, input, and native requests. Quant's shell prepares the
  real guest and registers the plugins, then reports the missing renderer.
  The complication also needs a producer for its shared readings.

The extension can be built independently. A release candidate needs a linked
app with the extension embedded under `PlugIns` and the guest, capability
descriptor, and assets in the app bundle. Check the linked executables with
`xcrun vtool -show-build` and inspect both Info.plists before running the
device gates in the [deployment plan](../../docs/deployment-plan.md).
