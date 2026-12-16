//! The background service on Windows: `quantd` at every login.
//!
//! Windows starts what the current user's `Run` key names when they sign
//! in, with no administrator rights needed. The value starts `quantd`, the
//! daemon built without a console window, and its log goes to
//! `logs\quantd.log` in the vault. Whether it runs is read from the lock the
//! daemon holds beside the vault.

use std::path::Path;
use std::process::Command;
use std::process::Stdio;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use quant_store::VaultPaths;

use super::Action;

/// The current user's sign-in programs.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The value Quant keeps there.
const RUN_VALUE: &str = "Quant";

pub(super) fn run(paths: &VaultPaths, action: &Action, exe: &Path) -> Result<()> {
	let quantd = plain(&exe.with_file_name("quantd.exe"));
	match action {
		Action::Install { tcp } => {
			if !paths.exists() {
				bail!(
					"no vault at {}; run `quant init` first",
					paths.root.display()
				);
			}
			if !quantd.is_file() {
				bail!(
					"{} is missing; install both programs with `cargo install --path \
					 crates/quant_cli`",
					quantd.display()
				);
			}
			let logs = paths.root.join("logs");
			std::fs::create_dir_all(&logs)?;
			let command =
				super::windows_run_command(&quantd, &paths.root, &logs.join("quantd.log"), *tcp);
			let key = windows_registry::CURRENT_USER
				.create(RUN_KEY)
				.context("could not open the sign-in programs key")?;
			key.set_string(RUN_VALUE, &command)
				.context("could not add whelmo to the sign-in programs")?;
			stop(paths);
			let mut start = Command::new(&quantd);
			start
				.arg("--vault")
				.arg(&paths.root)
				.arg("--log-file")
				.arg(logs.join("quantd.log"));
			if let Some(address) = tcp {
				start.arg("--tcp").arg(address.to_string());
			}
			start
				.stdin(Stdio::null())
				.stdout(Stdio::null())
				.stderr(Stdio::null())
				.spawn()
				.with_context(|| format!("could not start {}", quantd.display()))?;
			println!("Installed whelmo; the daemon starts now and at every sign-in.");
			println!("Its log is {}.", logs.join("quantd.log").display());
			let missing = tools_missing();
			if !missing.is_empty() {
				println!("Capture on Windows also needs:");
				for (tool, why) in missing {
					println!("  {tool:<12} {why}");
				}
				println!(
					"Install ffmpeg (for example `winget install Gyan.FFmpeg`), open a new \
					 terminal, and run `quant service install` again."
				);
			}
		}
		Action::Uninstall => {
			if let Ok(key) = windows_registry::CURRENT_USER.create(RUN_KEY) {
				let _ = key.remove_value(RUN_VALUE);
			}
			stop(paths);
			println!("Removed whelmo from the sign-in programs and stopped the daemon.");
		}
		Action::Status => {
			let installed = windows_registry::CURRENT_USER
				.open(RUN_KEY)
				.and_then(|key| key.get_string(RUN_VALUE))
				.is_ok();
			let socket = paths.socket();
			let running = holds_lock(&socket.with_extension("lock"));
			println!("installed: {installed}\nrunning: {running}");
			match quant_core::paths::read_loopback_endpoint(&socket) {
				Ok(endpoint) if running => {
					println!("listening: {} (loopback, TLS)", endpoint.address);
				}
				_ => println!("listening: no"),
			}
			println!(
				"log: {}",
				paths.root.join("logs").join("quantd.log").display()
			);
		}
	}
	Ok(())
}

/// `path` without the `\\?\` prefix a canonical Windows path carries, so
/// the sign-in entry reads as an ordinary command line.
fn plain(path: &Path) -> std::path::PathBuf {
	let text = path.to_string_lossy();
	match text.strip_prefix(r"\\?\") {
		Some(rest) if !rest.starts_with("UNC\\") => std::path::PathBuf::from(rest),
		_ => path.to_path_buf(),
	}
}

/// Stop the vault's `quantd`, if one runs: the process that holds the
/// vault's lock, as its `.pid` file names it. The vault's writes are atomic,
/// so a stop at any moment loses at most the minute of sound not yet stored.
fn stop(paths: &VaultPaths) {
	let socket = paths.socket();
	if !holds_lock(&socket.with_extension("lock")) {
		return;
	}
	let Some(pid) = std::fs::read_to_string(socket.with_extension("pid"))
		.ok()
		.and_then(|pid| pid.trim().parse::<u32>().ok())
	else {
		return;
	};
	let _ = Command::new("taskkill")
		.args(["/F", "/PID", &pid.to_string()])
		.stdin(Stdio::null())
		.stdout(Stdio::null())
		.stderr(Stdio::null())
		.status();
	// Give the system a moment to release the vault's lock.
	for _ in 0..20 {
		if !holds_lock(&socket.with_extension("lock")) {
			break;
		}
		std::thread::sleep(std::time::Duration::from_millis(100));
	}
	// A stopped daemon cannot take its name down itself.
	let _ = std::fs::remove_file(&socket);
}

/// Whether a daemon holds the vault's lock.
fn holds_lock(path: &Path) -> bool {
	let Ok(file) = std::fs::OpenOptions::new().read(true).open(path) else {
		return false;
	};
	matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}

/// The programs Windows capture runs that are not on the `PATH`.
fn tools_missing() -> Vec<(&'static str, &'static str)> {
	[("ffmpeg", "compresses the rolling audio buffer")]
		.into_iter()
		.filter(|(tool, _)| {
			Command::new(tool)
				.arg("-version")
				.stdin(Stdio::null())
				.stdout(Stdio::null())
				.stderr(Stdio::null())
				.status()
				.map_or(true, |status| !status.success())
		})
		.collect()
}
