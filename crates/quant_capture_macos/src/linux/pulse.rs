//! Talking to the sound server through `parec` and `pactl`.
//!
//! Both ship with the `PulseAudio` utilities and work unchanged against
//! the Pulse server of `PipeWire`, which most desktops now run. Recording
//! through `parec` lets the server do the resampling and downmixing: it hands
//! over 16-bit mono at the rate the buffer encodes at.

use std::io::Read;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::mpsc;
use std::thread::JoinHandle;

use crate::calls::AudioUser;

/// The client name Quant's own recorders announce, so call detection never
/// mistakes them for a calling app.
pub(crate) const CLIENT_NAME: &str = "whelmo Rewind";

/// Where a recording comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Device {
	/// The default microphone.
	Microphone,
	/// What the default output plays: its monitor source.
	Monitor,
}

impl Device {
	fn name(self) -> &'static str {
		match self {
			Device::Microphone => "@DEFAULT_SOURCE@",
			Device::Monitor => "@DEFAULT_MONITOR@",
		}
	}
}

/// What a recorder thread sends.
pub(crate) enum Message {
	/// 16-bit mono samples.
	Samples(Vec<i16>),
	/// The recorder ended, with why.
	Ended(String),
}

/// A running `parec`, read on its own thread.
pub(crate) struct Recorder {
	child: Child,
	reader: Option<JoinHandle<()>>,
	pub(crate) receiver: mpsc::Receiver<Message>,
}

impl Recorder {
	/// Start recording `device` as 16-bit mono at `rate`.
	pub(crate) fn start(device: Device, rate: u32) -> Result<Self, String> {
		let mut child = Command::new(program("QUANT_PAREC", "parec"))
			.args([
				"--raw",
				"--format=s16le",
				"--channels=1",
				"--latency-msec=250",
			])
			.arg(format!("--rate={rate}"))
			.arg(format!("--device={}", device.name()))
			.arg(format!("--client-name={CLIENT_NAME}"))
			.arg("--stream-name=whelmo rolling buffer")
			.stdin(Stdio::null())
			.stdout(Stdio::piped())
			.stderr(Stdio::piped())
			.spawn()
			.map_err(|error| {
				format!(
					"needs parec to record sound; install PulseAudio's utilities (for example \
					 `sudo apt install pulseaudio-utils`) ({error})"
				)
			})?;
		let mut stdout = child.stdout.take().ok_or("parec has no output")?;
		let mut stderr = child.stderr.take();
		let (sender, receiver) = mpsc::channel();
		let reader = std::thread::Builder::new()
			.name("quant-parec".to_owned())
			.spawn(move || {
				// A quarter second at a time.
				let mut buffer = vec![0u8; (rate as usize / 4).max(512) * 2];
				let mut carry: Option<u8> = None;
				loop {
					match stdout.read(&mut buffer) {
						Ok(0) => break,
						Ok(read) => {
							let mut bytes = Vec::with_capacity(read + 1);
							bytes.extend(carry.take());
							bytes.extend_from_slice(&buffer[..read]);
							if bytes.len() % 2 == 1 {
								carry = bytes.pop();
							}
							let samples = bytes
								.as_chunks::<2>()
								.0
								.iter()
								.map(|pair| i16::from_le_bytes(*pair))
								.collect();
							if sender.send(Message::Samples(samples)).is_err() {
								return;
							}
						}
						Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
						Err(error) => {
							let _ = sender.send(Message::Ended(error.to_string()));
							return;
						}
					}
				}
				let mut reason = String::new();
				if let Some(stderr) = stderr.as_mut() {
					let _ = stderr.read_to_string(&mut reason);
				}
				let reason = reason.trim();
				let _ = sender.send(Message::Ended(if reason.is_empty() {
					"the sound server closed the recording".to_owned()
				} else {
					reason.to_owned()
				}));
			})
			.map_err(|error| format!("could not start the reader thread: {error}"))?;
		Ok(Self {
			child,
			reader: Some(reader),
			receiver,
		})
	}
}

impl Drop for Recorder {
	fn drop(&mut self) {
		let _ = self.child.kill();
		let _ = self.child.wait();
		if let Some(reader) = self.reader.take() {
			let _ = reader.join();
		}
	}
}

fn program(variable: &str, fallback: &str) -> std::path::PathBuf {
	std::env::var_os(variable)
		.filter(|value| !value.is_empty())
		.map_or_else(|| fallback.into(), Into::into)
}

/// The name of a device, for records: the server's description of the
/// default source or sink, or what `pactl` calls it.
pub(crate) fn device_name(device: Device) -> String {
	let what = match device {
		Device::Microphone => "get-default-source",
		Device::Monitor => "get-default-sink",
	};
	let name = Command::new(program("QUANT_PACTL", "pactl"))
		.arg(what)
		.stdin(Stdio::null())
		.stderr(Stdio::null())
		.output()
		.ok()
		.filter(|output| output.status.success())
		.and_then(|output| String::from_utf8(output.stdout).ok())
		.map(|name| name.trim().to_owned())
		.filter(|name| !name.is_empty());
	match (device, name) {
		(Device::Microphone, Some(name)) => name,
		(Device::Monitor, Some(name)) => format!("{name} (what plays)"),
		(Device::Microphone, None) => "default microphone".to_owned(),
		(Device::Monitor, None) => "system audio".to_owned(),
	}
}

/// The apps recording from any source right now, from
/// `pactl -f json list source-outputs`. Quant's own recorders are left out.
pub(crate) fn recording_apps() -> Result<Vec<AudioUser>, String> {
	let output = Command::new(program("QUANT_PACTL", "pactl"))
		.args(["-f", "json", "list", "source-outputs"])
		.stdin(Stdio::null())
		.output()
		.map_err(|error| {
			format!(
				"needs pactl to notice calls; install PulseAudio's utilities (for example `sudo \
				 apt install pulseaudio-utils`) ({error})"
			)
		})?;
	if !output.status.success() {
		return Err(format!(
			"pactl could not list recording apps: {}",
			String::from_utf8_lossy(&output.stderr).trim()
		));
	}
	parse_source_outputs(&output.stdout)
}

/// Read `pactl -f json list source-outputs`.
pub(crate) fn parse_source_outputs(json: &[u8]) -> Result<Vec<AudioUser>, String> {
	let outputs: Vec<serde_json::Value> = serde_json::from_slice(json).map_err(|error| {
		format!("pactl's answer was not JSON ({error}); needs pactl 16 or later")
	})?;
	Ok(outputs
		.iter()
		.filter_map(|output| {
			let properties = output.get("properties")?;
			let text = |key: &str| {
				properties
					.get(key)
					.and_then(serde_json::Value::as_str)
					.map(str::to_owned)
			};
			let name = text("application.name");
			if name.as_deref() == Some(CLIENT_NAME) {
				return None;
			}
			let binary = text("application.process.binary");
			let pid = text("application.process.id")
				.and_then(|pid| pid.parse().ok())
				.unwrap_or(0);
			let corked = output
				.get("corked")
				.and_then(serde_json::Value::as_bool)
				.unwrap_or(false);
			Some(AudioUser {
				pid,
				bundle_id: binary,
				name,
				input: !corked,
			})
		})
		.collect())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_recording_apps_and_skips_quant() {
		let json = br#"[
			{"index": 1, "corked": false, "properties": {
				"application.name": "ZOOM VoiceEngine",
				"application.process.binary": "zoom",
				"application.process.id": "4242"}},
			{"index": 2, "corked": true, "properties": {
				"application.name": "Firefox",
				"application.process.binary": "firefox"}},
			{"index": 3, "corked": false, "properties": {
				"application.name": "whelmo Rewind",
				"application.process.binary": "parec"}}
		]"#;
		let users = parse_source_outputs(json).unwrap();
		assert_eq!(users.len(), 2);
		assert_eq!(users[0].bundle_id.as_deref(), Some("zoom"));
		assert_eq!(users[0].pid, 4242);
		assert!(users[0].input);
		assert!(!users[1].input);
	}

	#[test]
	fn an_old_pactl_says_so() {
		let error = parse_source_outputs(b"Source Output #1").unwrap_err();
		assert!(error.contains("pactl 16"), "{error}");
	}
}
