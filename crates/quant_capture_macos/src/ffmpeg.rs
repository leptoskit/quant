//! AAC on Linux and Windows, through the `ffmpeg` command.
//!
//! Neither has a system AAC encoder Quant can use, so the rolling buffer hands
//! each closed chunk to `ffmpeg` and keeps the `.m4a` it writes. The files are
//! the same kind the Mac makes (mono AAC in an MPEG-4 container), so a clip
//! plays in any player and the daemon joins and mixes them the same way.
//!
//! Encoding runs once a minute per track on the encoder thread, at the
//! priority the capture threads run at; decoding runs only when a moment or
//! a call is saved.

use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

/// The `ffmpeg` to run: `QUANT_FFMPEG`, or `ffmpeg` on the `PATH`.
pub(crate) fn program() -> PathBuf {
	std::env::var_os("QUANT_FFMPEG")
		.filter(|value| !value.is_empty())
		.map_or_else(|| PathBuf::from("ffmpeg"), PathBuf::from)
}

/// Whether `ffmpeg` runs at all, with the reason when it does not.
pub(crate) fn available() -> Result<(), String> {
	let program = program();
	match Command::new(&program)
		.arg("-version")
		.stdin(Stdio::null())
		.stdout(Stdio::null())
		.stderr(Stdio::null())
		.status()
	{
		Ok(status) if status.success() => Ok(()),
		Ok(status) => Err(format!("`{}` failed ({status})", program.display())),
		Err(error) => {
			let example = if cfg!(windows) {
				"`winget install Gyan.FFmpeg`"
			} else {
				"`sudo apt install ffmpeg`"
			};
			Err(format!(
				"needs ffmpeg to compress audio; install it (for example {example}) or set \
				 QUANT_FFMPEG ({}: {error})",
				program.display()
			))
		}
	}
}

/// Encode mono float samples at `sample_rate` as AAC at `bitrate` bits per
/// second, returning the `.m4a` bytes.
pub(crate) fn encode(mono: &[f32], sample_rate: u32, bitrate: u32) -> Result<Vec<u8>, String> {
	let out = tempfile::Builder::new()
		.prefix("quant-rewind-")
		.suffix(".m4a")
		.tempfile()
		.map_err(|error| format!("could not create a chunk file: {error}"))?;
	let mut child = Command::new(program())
		.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"])
		.args(["-f", "f32le", "-ac", "1", "-ar"])
		.arg(sample_rate.to_string())
		.args(["-i", "pipe:0", "-c:a", "aac", "-b:a"])
		.arg(bitrate.to_string())
		.args(["-movflags", "+faststart", "-f", "mp4"])
		.arg(out.path())
		.stdin(Stdio::piped())
		.stdout(Stdio::null())
		.stderr(Stdio::piped())
		.spawn()
		.map_err(|error| format!("could not start ffmpeg: {error}"))?;
	let mut stdin = child.stdin.take().ok_or("ffmpeg has no input")?;
	// Stream in fixed chunks instead of allocating an ~11.5 MiB byte buffer per
	// minute of 48 kHz mono audio; ffmpeg reads as it encodes and reports
	// errors only on stderr, read once it has exited.
	let mut buf = [0u8; 16 * 1024];
	let mut written = Ok(());
	for chunk in mono.chunks(buf.len() / 4) {
		for (dst, &sample) in buf.as_chunks_mut::<4>().0.iter_mut().zip(chunk) {
			*dst = sample.clamp(-1.0, 1.0).to_le_bytes();
		}
		if let Err(err) = stdin.write_all(&buf[..chunk.len() * 4]) {
			written = Err(err);
			break;
		}
	}
	drop(stdin);
	let output = child
		.wait_with_output()
		.map_err(|error| format!("ffmpeg did not finish: {error}"))?;
	if !output.status.success() {
		return Err(format!(
			"ffmpeg could not encode the chunk: {}",
			String::from_utf8_lossy(&output.stderr).trim()
		));
	}
	written.map_err(|error| format!("could not feed ffmpeg: {error}"))?;
	std::fs::read(out.path()).map_err(|error| format!("could not read the chunk back: {error}"))
}

/// Decode `.m4a` bytes to mono float samples at the file's own rate.
pub(crate) fn decode(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
	let rate = sample_rate(bytes).unwrap_or(crate::resample::TARGET_RATE);
	let input = stage(bytes)?;
	let samples = decode_file(input.path(), rate)?;
	Ok((samples, rate))
}

/// Decode a file on disk to mono float samples at `rate`.
pub(crate) fn decode_file(path: &Path, rate: u32) -> Result<Vec<f32>, String> {
	let mut child = Command::new(program())
		.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"])
		.arg(path)
		.args(["-f", "f32le", "-ac", "1", "-ar"])
		.arg(rate.to_string())
		.arg("pipe:1")
		.stdin(Stdio::null())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
		.map_err(|error| format!("could not start ffmpeg: {error}"))?;
	let mut raw = Vec::new();
	child
		.stdout
		.take()
		.ok_or("ffmpeg has no output")?
		.read_to_end(&mut raw)
		.map_err(|error| format!("could not read ffmpeg's output: {error}"))?;
	let output = child
		.wait_with_output()
		.map_err(|error| format!("ffmpeg did not finish: {error}"))?;
	if !output.status.success() {
		return Err(format!(
			"ffmpeg could not decode the chunk: {}",
			String::from_utf8_lossy(&output.stderr).trim()
		));
	}
	Ok(raw
		.as_chunks::<4>()
		.0
		.iter()
		.map(|sample| f32::from_le_bytes(*sample))
		.collect())
}

/// Write bytes to a temporary `.m4a` file, for a tool that reads a path.
pub(crate) fn stage(bytes: &[u8]) -> Result<tempfile::NamedTempFile, String> {
	let mut file = tempfile::Builder::new()
		.prefix("quant-rewind-read-")
		.suffix(".m4a")
		.tempfile()
		.map_err(|error| format!("could not stage the chunk: {error}"))?;
	file.write_all(bytes)
		.and_then(|()| file.flush())
		.map_err(|error| format!("could not stage the chunk: {error}"))?;
	Ok(file)
}

/// The audio track's sample rate, read from the first `mdhd` box: an MPEG-4
/// audio track's media timescale is its sample rate.
pub(crate) fn sample_rate(bytes: &[u8]) -> Option<u32> {
	let at = bytes.windows(4).position(|window| window == b"mdhd")?;
	let version = *bytes.get(at + 4)?;
	// Version 0 stores 32-bit creation and modification times, version 1
	// 64-bit ones; the timescale follows them.
	let offset = at + 8 + if version == 1 { 16 } else { 8 };
	let scale = bytes.get(offset..offset + 4)?;
	let rate = u32::from_be_bytes(scale.try_into().ok()?);
	(8_000..=192_000).contains(&rate).then_some(rate)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn mdhd(version: u8, timescale: u32) -> Vec<u8> {
		let mut bytes = b"\0\0\0\x20mdhd".to_vec();
		bytes.push(version);
		bytes.extend_from_slice(&[0, 0, 0]);
		let times = if version == 1 { 16 } else { 8 };
		bytes.extend(std::iter::repeat_n(0, times));
		bytes.extend_from_slice(&timescale.to_be_bytes());
		bytes.extend_from_slice(&[0; 8]);
		bytes
	}

	#[test]
	fn reads_the_audio_timescale() {
		assert_eq!(sample_rate(&mdhd(0, 16_000)), Some(16_000));
		assert_eq!(sample_rate(&mdhd(1, 48_000)), Some(48_000));
		assert_eq!(sample_rate(&mdhd(0, 600)), None);
		assert_eq!(sample_rate(b"no boxes here"), None);
	}

	/// Round-trips a tone through the real encoder, when ffmpeg is installed.
	#[test]
	fn a_chunk_survives_encoding_when_ffmpeg_is_installed() {
		if available().is_err() {
			eprintln!("skipped: ffmpeg is not installed");
			return;
		}
		let rate = 16_000;
		#[allow(clippy::cast_precision_loss)]
		let tone: Vec<f32> = (0..rate * 2)
			.map(|n| (n as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3)
			.collect();
		let bytes = encode(&tone, rate, 24_000).unwrap();
		assert_eq!(sample_rate(&bytes), Some(rate));
		let (decoded, decoded_rate) = decode(&bytes).unwrap();
		assert_eq!(decoded_rate, rate);
		let difference = decoded.len().abs_diff(tone.len());
		assert!(difference < 2048, "{} vs {}", decoded.len(), tone.len());
		let peak = decoded.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
		assert!(peak > 0.2 && peak < 0.4, "{peak}");
	}
}
