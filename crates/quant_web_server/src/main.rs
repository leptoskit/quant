//! Owner-operated product web server.

use std::net::Ipv4Addr;
use std::path::PathBuf;

use clap::Parser;
use quant_core::paths::default_vault_root;
use tokio::net::TcpListener;

mod guest;
mod web;

#[derive(Parser)]
#[command(about = "Serve the whelmo owner console on IPv4 loopback")]
struct Args {
	/// Use the same vault directory as `quant daemon`. Defaults to
	/// `QUANT_HOME` or the platform's whelmo data directory.
	#[arg(long)]
	vault: Option<PathBuf>,
	/// Listen on this port at 127.0.0.1.
	#[arg(long, default_value_t = 7718)]
	port: u16,
	/// Serve a trusted product web build, usually dist/web, alongside the API.
	/// Omit this argument to run the API alone.
	#[arg(long)]
	assets: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
	let args = Args::parse();
	let vault = args.vault.unwrap_or_else(default_vault_root);
	let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, args.port)).await?;
	let address = listener.local_addr()?;
	let mut app = web::router(&vault, address)?;
	if let Some(assets) = args.assets {
		app = app.merge(guest::router(&assets, &vault, address)?);
	}

	println!("whelmo owner web listening on http://{address}");
	axum::serve(listener, app)
		.with_graceful_shutdown(async {
			let _ = tokio::signal::ctrl_c().await;
		})
		.await
}
