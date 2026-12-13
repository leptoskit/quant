//! Exercise clap and the embedded helper without a daemon or credentials.

#[cfg(unix)]
#[test]
fn drive_help_is_offline() {
	let home = tempfile::tempdir().unwrap();
	let output = std::process::Command::new(env!("CARGO_BIN_EXE_quant"))
		.env("QUANT_HOME", home.path())
		.env_remove("QUANT_ADDR")
		.env_remove("QUANT_DRIVE_CLIENT")
		.args(["drive", "--help"])
		.output()
		.unwrap();
	assert!(output.status.success(), "{output:?}");
	assert!(String::from_utf8_lossy(&output.stdout).contains("quant drive"));
}
