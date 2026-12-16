//! Embed privacy metadata in the standalone macOS `quant` executable.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
	println!("cargo::rerun-if-changed=build.rs");
	if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
		return;
	}

	// Match the daemon's LaunchAgent label in service.rs.
	let version = env!("CARGO_PKG_VERSION");
	let plist = format!(
		r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleIdentifier</key>
	<string>dev.leptoskit.quant.daemon</string>
	<key>CFBundleName</key>
	<string>whelmo</string>
	<key>CFBundleExecutable</key>
	<string>quant</string>
	<key>CFBundleShortVersionString</key>
	<string>{version}</string>
	<key>CFBundleVersion</key>
	<string>{version}</string>
	<key>NSMicrophoneUsageDescription</key>
	<string>whelmo uses your microphone to record audio for your private vault on this Mac.</string>
	<key>NSSpeechRecognitionUsageDescription</key>
	<string>whelmo uses on-device speech recognition to transcribe recorded audio for your private vault.</string>
</dict>
</plist>
"#
	);
	let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
	let plist_path = out.join("Info.plist");
	fs::write(&plist_path, plist).expect("write the macOS privacy metadata to OUT_DIR/Info.plist");
	println!("cargo::rustc-link-arg-bin=quant=-Wl,-sectcreate,__TEXT,__info_plist");
	println!("cargo::rustc-link-arg-bin=quant=-Xlinker");
	println!("cargo::rustc-link-arg-bin=quant={}", plist_path.display());
}
