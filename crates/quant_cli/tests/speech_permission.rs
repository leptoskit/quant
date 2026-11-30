//! Exercise the permission command's local dispatch with no access to macOS
//! consent.

#![cfg(target_os = "macos")]

use std::process::Command;
use std::process::Stdio;

#[test]
fn speech_authorization_requires_a_terminal_and_does_not_touch_the_vault() {
	let temp = tempfile::tempdir().unwrap();
	let vault = temp.path().join("vault");
	let output = Command::new(env!("CARGO_BIN_EXE_quant"))
		.args(["capture", "authorize-speech", "--addr", "tls://"])
		.arg("--vault")
		.arg(&vault)
		.stdin(Stdio::null())
		.output()
		.unwrap();

	assert!(!output.status.success());
	let stderr = String::from_utf8(output.stderr).unwrap();
	assert!(
		stderr.contains("in a terminal in your Mac login session"),
		"{stderr}"
	);
	assert!(!vault.exists());
}
