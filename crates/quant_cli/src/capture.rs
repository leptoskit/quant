//! `quant capture`: settings and permissions for capture on this machine.

use anyhow::Context;
use anyhow::Result;
use clap::Subcommand;
use clap::ValueEnum;
use quant_api::PauseRequest;
use serde_json::Value;
use serde_json::json;

use crate::Ctx;
use crate::print;

/// `quant capture` actions. Changing or reading vault settings needs the
/// passphrase.
#[derive(Subcommand)]
pub enum CaptureAction {
	/// Show the capture settings.
	Show,
	/// Change what is captured. Running sources restart with the new
	/// settings.
	Set {
		/// Screenshots with on-device text recognition.
		#[arg(long, value_enum)]
		screen: Option<Toggle>,
		/// Focused app and window spans, lock and sleep transitions.
		#[arg(long, value_enum)]
		apps: Option<Toggle>,
		/// Key, click, and scroll counts (never content).
		#[arg(long, value_enum)]
		input: Option<Toggle>,
		/// Microphone speech segments.
		#[arg(long, value_enum)]
		audio: Option<Toggle>,
		/// Keep screenshots, not just their text.
		#[arg(long, value_enum)]
		images: Option<Toggle>,
		/// Keep audio clips, not just transcripts.
		#[arg(long, value_enum)]
		clips: Option<Toggle>,
		/// Text recognition effort.
		#[arg(long, value_enum)]
		ocr: Option<Ocr>,
		/// Seconds between screenshots.
		#[arg(long)]
		interval: Option<u64>,
		/// Never capture this app (a bundle id such as
		/// `com.1password.1password`).
		#[arg(long = "exclude-app")]
		exclude: Vec<String>,
		/// Stop excluding this app.
		#[arg(long = "include-app")]
		include: Vec<String>,
		/// A ggml Whisper model for transcripts: on a Mac, in a build with
		/// the `whisper` feature; on Linux, run by whisper.cpp's
		/// `whisper-cli`.
		#[arg(long)]
		whisper_model: Option<std::path::PathBuf>,
	},
	/// Stop capturing until resumed, or for a while.
	Pause {
		/// Resume by itself after this many minutes.
		#[arg(long)]
		minutes: Option<u32>,
	},
	/// Resume capturing.
	Resume,
	/// Ask macOS for on-device Speech Recognition permission.
	///
	/// Apple Speech is used for saved Rewind clips and uploaded ambient audio.
	/// Run this in a terminal in your Mac login session using the same
	/// installed quant executable as the daemon. macOS prompts if it has no
	/// decision yet. This action needs no vault or daemon connection and
	/// records no audio.
	AuthorizeSpeech,
}

/// On or off.
#[derive(Clone, Copy, ValueEnum)]
pub enum Toggle {
	/// Enable.
	On,
	/// Disable.
	Off,
}

impl Toggle {
	fn value(self) -> Value {
		Value::Bool(matches!(self, Self::On))
	}
}

/// Text recognition effort.
#[derive(Clone, Copy, ValueEnum)]
pub enum Ocr {
	/// Quicker and lighter.
	Fast,
	/// About four times the CPU; better on small or low-contrast text.
	Accurate,
}

/// Run a `quant capture` action.
pub async fn run(cx: &Ctx, action: CaptureAction) -> Result<()> {
	match action {
		CaptureAction::Show => {
			let owner = cx.owner().await?;
			let config = owner.capture_config().await?;
			println!("{}", serde_json::to_string_pretty(&config)?);
		}
		CaptureAction::Set {
			screen,
			apps,
			input,
			audio,
			images,
			clips,
			ocr,
			interval,
			exclude,
			include,
			whisper_model,
		} => {
			let owner = cx.owner().await?;
			let mut config = owner.capture_config().await?;
			let mut put = |section: &str, key: &str, value: Value| -> Result<()> {
				config[section]
					.as_object_mut()
					.context("unexpected settings shape")?
					.insert(key.to_owned(), value);
				Ok(())
			};
			for (section, toggle) in [
				("screen", screen),
				("apps", apps),
				("input", input),
				("audio", audio),
			] {
				if let Some(toggle) = toggle {
					put(section, "enabled", toggle.value())?;
				}
			}
			if let Some(images) = images {
				put("screen", "store_images", images.value())?;
			}
			if let Some(clips) = clips {
				put("audio", "store_audio", clips.value())?;
			}
			if let Some(ocr) = ocr {
				let level = match ocr {
					Ocr::Fast => "fast",
					Ocr::Accurate => "accurate",
				};
				put("screen", "ocr_level", json!(level))?;
			}
			if let Some(interval) = interval {
				put("screen", "interval_secs", json!(interval.max(1)))?;
			}
			if let Some(model) = whisper_model {
				put("audio", "whisper_model", json!(model))?;
			}
			if !exclude.is_empty() || !include.is_empty() {
				let ids = config["screen"]["excluded_bundle_ids"]
					.as_array_mut()
					.context("unexpected settings shape")?;
				ids.retain(|id| !include.iter().any(|i| id == i.as_str()));
				for id in exclude {
					if !ids.iter().any(|existing| existing == id.as_str()) {
						ids.push(json!(id));
					}
				}
			}
			let config = owner.set_capture_config(&config).await?;
			println!("{}", serde_json::to_string_pretty(&config)?);
		}
		CaptureAction::Pause { minutes } => {
			let owner = cx.owner().await?;
			let status = owner
				.pause_capture(&PauseRequest {
					paused: true,
					minutes,
				})
				.await?;
			cx.show(&status, print::status);
		}
		CaptureAction::Resume => {
			let owner = cx.owner().await?;
			let status = owner
				.pause_capture(&PauseRequest {
					paused: false,
					minutes: None,
				})
				.await?;
			cx.show(&status, print::status);
		}
		CaptureAction::AuthorizeSpeech => authorize_speech()?,
	}
	Ok(())
}

#[cfg(target_os = "macos")]
fn authorize_speech() -> Result<()> {
	use std::io::IsTerminal;

	anyhow::ensure!(
		std::io::stdin().is_terminal(),
		"Run `quant capture authorize-speech` in a terminal in your Mac login session"
	);
	quant_capture_macos::authorize_speech().map_err(anyhow::Error::msg)?;
	println!("macOS reports Speech Recognition is authorized for this invocation.");
	Ok(())
}

#[cfg(not(target_os = "macos"))]
fn authorize_speech() -> Result<()> {
	anyhow::bail!("Speech Recognition authorization is only available on macOS")
}
