//! Signed, read-only audio source for the optional desktop Drive client.

use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;
use anyhow::Result;
use anyhow::ensure;
use clap::Args;
use quant_api::RecordsRequest;
use quant_core::MediaRef;
use serde_json::json;

use crate::Ctx;
use crate::Window;

pub(super) fn run(
	profile: &str,
	vault: Option<PathBuf>,
	addr: Option<String>,
	args: &[String],
) -> Result<()> {
	let mut python = Command::new("python3");
	python
		.args(["-I", "-c", include_str!("drive.py")])
		.arg(std::env::current_exe()?)
		.args(args)
		.env("QUANT_PROFILE", profile);
	if let Some(path) = vault {
		python.env("QUANT_HOME", path);
	}
	if let Some(address) = addr {
		python.env("QUANT_ADDR", address);
	}
	let status = python.status().context("Drive backup needs Python 3")?;
	ensure!(status.success(), "Drive command did not complete");
	Ok(())
}

#[derive(Args)]
pub(super) struct Source {
	#[command(flatten)]
	window: Window,
	#[arg(long)]
	vault_id: Option<String>,
	#[arg(long, requires = "vault_id")]
	record: Option<String>,
	#[arg(long, requires = "record")]
	hash: Option<String>,
}

pub(super) async fn source(cx: &Ctx, source: Source) -> Result<()> {
	let client = cx.client()?;
	let vault = client.hello().await?.vault_id;
	let Some(expected) = source.vault_id else {
		println!("{vault}");
		return Ok(());
	};
	ensure!(vault == expected, "vault changed");
	let (from, mut to) = source.window.resolve()?;
	if let (Some(start), Some(_)) = (from, &source.record) {
		to = start.checked_add(jiff::SignedDuration::from_secs(1)).ok();
	}
	let request = RecordsRequest {
		streams: vec!["audio.clip".into(), "audio.transcript".into()],
		from,
		to,
		search: None,
		limit: Some(500),
		oldest_first: false,
		mode: None,
	};
	let result = client.records(&request, None).await?;
	let mut entries = Vec::new();
	for item in result.records {
		let Some(media) = item.media else {
			continue;
		};
		if !matches!(item.stream.as_str(), "audio.clip" | "audio.transcript")
			|| !media.mime.starts_with("audio/")
			|| media.size == 0
		{
			continue;
		}
		if let Some(id) = &source.record {
			if *id == item.id.to_string() {
				ensure!(source.hash.as_ref() == Some(&media.hash), "audio changed");
				let (_, bytes) = client.media(&media.hash, None).await?;
				ensure!(MediaRef::of(&bytes, media.mime.as_str()) == media, "invalid audio");
				std::io::stdout().lock().write_all(&bytes)?;
				return Ok(());
			}
		} else {
			entries.push(json!({
				"id": item.id.to_string(),
				"start": item.start,
				"media": media,
			}));
		}
	}
	ensure!(source.record.is_none(), "selected audio unavailable");
	println!("{}", serde_json::to_string(&entries)?);
	Ok(())
}
