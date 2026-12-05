//! Names the platform groups the sources are written for, so a `cfg` says
//! what it means rather than listing systems:
//!
//! - `ffmpeg`: Linux and Windows, which have no system AAC encoder and compress
//!   and decode the rolling buffer through the `ffmpeg` command, and transcribe
//!   with whisper.cpp's `whisper-cli`.
//! - `capture`: every platform with sources at all (macOS and the above).

fn main() {
	println!("cargo::rustc-check-cfg=cfg(ffmpeg)");
	println!("cargo::rustc-check-cfg=cfg(capture)");
	let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
	if matches!(os.as_str(), "linux" | "windows") {
		println!("cargo::rustc-cfg=ffmpeg");
	}
	if matches!(os.as_str(), "macos" | "linux" | "windows") {
		println!("cargo::rustc-cfg=capture");
	}
}
