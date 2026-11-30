# Quant on Apple Watch

`WatchHost.xcodeproj` packages Quant's native Wasm guest and its WidgetKit
complication. The app target uses the SDK-generated Rust and Swift registrants.
The SwiftUI presenter reads Quant's `WatchScreen` transactions from the guest
thread and sends button presses back to the guest's existing action handlers.
The complication target has its own bundle identifier and shares Quant's app
group. Its projection is limited to one heart rate and its sample time. It
shows an empty state until a paired, recording guest with sensor authorization
receives a recent reading. The value expires five minutes after the sample.

## Prepare and inspect the host

Use Xcode with the watchOS SDK, the repository's Rust toolchain, the pinned
Leptoskit CLI, Perl (for `ring`'s Git-source build), and `jq`. Run from the
repository root.

```sh
leptoskit --app-target watchos native prepare watchos --release
sh platforms/watchos/prepare-xcode.sh
xcodebuild -project platforms/watchos/WatchHost.xcodeproj -list
```

The current CLI generates `bundle/app.wasm`, `bundle/runtime.json`,
`capabilities.json`, both registrants, and Apple metadata. The
`prepare-xcode.sh` script stages those files for Xcode. It stages Swift packages from the locked Cargo SDK checkout and applies
`sdk-watchos.patch` to the staged copy. The patch excludes phone and desktop
media and drawing APIs from the watch build, adds watchOS availability and
location lifecycle checks, and lets the HealthKit callback encode samples
off the main actor. Quant supplies its purpose strings and app group while
preserving the generated app identity, background modes, and HealthKit entitlement.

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

## Verify the complication with synthetic data

Build and run the watch guest against a temporary vault and synthetic wearable
plugin, then run the app-group publisher and WidgetKit provider against a
temporary directory on macOS.

```sh
cargo build --locked -p quant_app --features watchos --target wasm32-unknown-unknown --release
QUANT_WATCH_TEST_WASM="$PWD/target/wasm32-unknown-unknown/release/quant_app.wasm" \
  cargo test --locked -p quant_phone --features watch --test wearable -- \
  --ignored watch_guest_publishes_a_live_sample_and_clears_on_pause

test_dir=$(mktemp -d)
xcrun --sdk macosx swiftc -swift-version 6 -parse-as-library \
  platforms/watchos/ComplicationSnapshot.swift platforms/watchos/ComplicationWidget.swift \
  platforms/watchos/tests/ComplicationTests.swift -o "$test_dir/complication-tests"
"$test_dir/complication-tests"
rm -r "$test_dir"
```

## Current build and runtime limits

- The pinned SDK CLI selects `aarch64-apple-watchos`, whose Rust minimum is
  watchOS 26. The Xcode device build uses `arm64_32-apple-watchos` for the
  stated watchOS 10 baseline. A native `arm64` device slice is still
  unverified. The CLI also passes its app-specific xcconfig to all targets,
  including the extension. Use the Xcode command above for the packaging
  check.
- The encrypted watch spool uses SQLCipher with Apple CommonCrypto.
- The workspace pins `ring` at the [upstream change enabling AArch64 ILP32
  builds](https://github.com/briansmith/ring/pull/2804). Quant's pinned vault
  TLS and WebPKI relay TLS both use it. Leptoskit's required
  `leptoskit_bridge_ffi/app` feature also enables `leptoskit_codepush/http`
  and its Rustls-backed `ureq`, even with CodePush disabled in Quant. The SDK
  has no separate switch for CodePush HTTP. Replace the Git pin once a
  crates.io release includes the fix and passes the watch build and transport
  checks.
- BLAKE3 1.8.8 supplies `constant_time_eq` 0.6.2, which
  [fixes the NEON comparison on AArch64 ILP32](https://github.com/cesarb/constant_time_eq/commit/487a6761f434c7e6a77720f111cdb30b56b4114d).
- The arm64 simulator release app embeds the guest and WidgetKit extension.
  Both executables declare watchOS Simulator 10.0. Check the package on a
  supported runtime before claiming operating-system compatibility.
- The presenter handles the text, buttons, and containers used by Quant's
  wrist screen. WidgetKit controls the timing and lock-screen visibility of
  complication updates.

The extension can be built independently. A release candidate needs a linked
app with the extension embedded under `PlugIns` and the guest, capability
descriptor, and assets in the app bundle. Check the linked executables with
`xcrun vtool -show-build` and inspect both Info.plists before running the
device gates in the [deployment plan](../../docs/deployment-plan.md).
