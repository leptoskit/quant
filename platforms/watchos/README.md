# Quant on Apple Watch

`WatchHost.xcodeproj` packages Quant's native Wasm guest and its WidgetKit
complication. The app target uses the SDK-generated Rust and Swift registrants.
The SwiftUI presenter reads Quant's `WatchScreen` transactions from the guest
thread and sends button presses back to the guest's existing action handlers.
The complication target has its own bundle identifier and shares Quant's app
group. Its projection is limited to one heart rate and its sample time. It
shows an empty state until a paired, recording guest with sensor authorization
receives a recent reading. The value expires five minutes after the sample.

## Build and inspect the package

Use a Mac with Xcode and the watchOS SDK, the Rust toolchain and `rust-src`
from `rust-toolchain.toml`, Perl (for `ring`'s Git-source build), and `jq`.
Install the Leptoskit CLI at the workspace pin using the command in the
[deployment plan](../../docs/deployment-plan.md#4-freeze-and-validate-the-candidate)
and put it on `PATH`. Run from a clean checkout or source export.

```sh
scripts/watchos-device.sh doctor simulator
scripts/watchos-device.sh build simulator
scripts/watchos-device.sh build device
```

Both builds select a generic Xcode destination and produce an unsigned
`QuantWatch.app` with `PlugIns/QuantComplication.appex`. The app is under
`.leptoskit/watchos/build-watchsimulator/Build/Products/Release-watchsimulator/`
or `.leptoskit/watchos/build-watchos/Build/Products/Release-watchos/`.
The default command is `build device`. Use `inspect simulator` or
`inspect device` to rerun the package checks without rebuilding.

The script runs `leptoskit --app-target watchos native prepare watchos --release`
to compile the Wasm guest and generate the Rust and Swift registrants,
capability descriptor, and Apple metadata. The pinned CLI also compiles an
`aarch64-apple-watchos` archive at its Rust minimum of watchOS 26 during
prepare. The script builds its standard library from source, so the CLI
doesn't need a separately installed watch target.

`prepare-xcode.sh` stages Swift packages from the locked Cargo SDK checkout
and applies `sdk-watchos.patch` to the staged copies. It also adds Quant's
purpose strings and app group to the generated metadata. The pinned CLI's
stock `build` and `native build watchos` paths apply an app-specific xcconfig
to both targets. Quant invokes the `WatchHost` Xcode scheme directly so the app
and extension each use their target settings. The Xcode Rust build phase links
a fresh archive at watchOS 10.0 for `arm64_32` devices or the Mac's simulator
architecture.

The package check validates both bundle identifiers, WidgetKit registration,
the executables' architecture, platform and minimum OS, and the same settings
for every object in the linked Rust archive. It also compares the packaged
guest, runtime descriptor, capability descriptor, and assets with the staged
inputs. Provisioning, signing, and launching are separate runtime gates.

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

## Runtime and release gates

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
- Runtime verification still requires launching on a supported simulator and
  signing and installing on Apple Watch hardware, including a watchOS 10
  device. Verify presenter interactions, permission and background behavior,
  encrypted spool persistence and authenticated sync with a test vault.
- Test WidgetKit refresh timing, lock-screen visibility, and real-device battery and thermal behavior before
  distribution. See the [deployment plan](../../docs/deployment-plan.md#10-gates-for-future-product-web-and-mobile-releases).
