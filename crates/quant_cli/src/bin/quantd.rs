//! `quantd`: the daemon on Windows, without a console window.
//!
//! `quant daemon` is a console program, and Windows opens a console window
//! for one that starts at login. This is the same daemon built for the
//! Windows subsystem, so it runs out of sight; `quant service install`
//! starts it at login and writes its log beside the vault.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
#[path = "../daemon.rs"]
mod daemon;

#[cfg(windows)]
#[derive(clap::Parser)]
#[command(
	name = "quantd",
	version,
	about = "The whelmo daemon, without a console window"
)]
struct Cli {
	/// The vault directory. Defaults to the platform data dir.
	#[arg(long, global = true)]
	vault: Option<std::path::PathBuf>,
	#[command(flatten)]
	daemon: daemon::DaemonArgs,
}

#[cfg(windows)]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
	let cli = <Cli as clap::Parser>::parse();
	let paths = quant_store::VaultPaths::new(
		cli.vault
			.unwrap_or_else(quant_store::VaultPaths::default_root),
	);
	daemon::run(&paths, cli.daemon).await
}

#[cfg(not(windows))]
fn main() {
	eprintln!("quantd is the Windows background daemon; run `quant daemon` here");
	std::process::exit(2);
}
