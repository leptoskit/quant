//! Keeping a call's audio once the call ends.
//!
//! Rewind buffers audio continuously or while a call is detected. When a
//! `comms.call` record arrives asking for its audio to be kept, the call's
//! stretch of the buffer (with a few seconds of lead in) becomes an
//! `audio.clip` titled after the app, which is transcribed on this machine like
//! any saved moment. The call record then points at the clip, and says why when
//! there was nothing to keep.

use std::sync::Arc;

use jiff::SignedDuration;
use quant_access::audit::Actor;
use quant_access::audit::AuditEvent;
use quant_access::audit::Outcome;
use quant_api::SaveAudio;
use quant_core::MediaRef;
use quant_core::Record;
use quant_core::SeriesBatch;
use quant_core::Sink;
use quant_core::SinkError;
use quant_core::StreamId;
use serde_json::json;

use crate::State;
use crate::error::Error;

/// Audio kept after the last moment the call held the microphone, so the
/// final words are not clipped.
const TAIL: SignedDuration = SignedDuration::from_secs(2);

/// The capture sources' sink: the daemon's own, plus keeping call audio.
pub struct CaptureSink(pub Arc<State>);

impl Sink for CaptureSink {
	fn record(&self, record: Record) -> Result<(), SinkError> {
		let keep = record.stream.as_str() == "comms.call"
			&& record
				.data
				.get("keep_audio")
				.and_then(serde_json::Value::as_bool)
				== Some(true);
		let call = keep.then(|| record.clone());
		self.0.record(record)?;
		if let Some(call) = call {
			keep_later(Arc::clone(&self.0), call);
		}
		Ok(())
	}

	fn series(&self, batch: SeriesBatch) -> Result<(), SinkError> {
		self.0.series(batch)
	}

	fn media(&self, stream: &StreamId, bytes: &[u8], mime: &str) -> Result<MediaRef, SinkError> {
		self.0.media(stream, bytes, mime)
	}

	fn status(&self, source: &str, running: bool, detail: Option<String>) {
		self.0.status(source, running, detail);
	}
}

/// Keep the call's audio on a low-priority thread.
fn keep_later(state: Arc<State>, call: Record) {
	std::thread::Builder::new()
		.name("quant-call".to_owned())
		.spawn(move || {
			quant_capture_macos::lower_priority();
			keep(&state, &call);
		})
		.map_err(|error| tracing::warn!(%error, "could not start keeping a call"))
		.ok();
}

/// Save the call's stretch of the Rewind buffer as a clip, and note on the
/// call record what happened.
pub fn keep(state: &Arc<State>, call: &Record) {
	let app = call
		.data
		.get("app")
		.and_then(serde_json::Value::as_str)
		.unwrap_or("a call");
	let lead_in = call
		.data
		.get("lead_in_secs")
		.and_then(serde_json::Value::as_i64)
		.unwrap_or(5)
		.clamp(0, 120);
	let end = call.end.unwrap_or(call.start);
	let body = SaveAudio {
		from: call.start - SignedDuration::from_secs(lead_in),
		to: end + TAIL,
		title: Some(format!("Call on {app}")),
	};
	let saved = crate::audio_save::save_range(state, &body, &[("call", json!(call.id))]);
	let audio = match &saved {
		Ok(_) => "kept".to_owned(),
		Err(Error::NotFound) => "not kept: Rewind had no audio for this call".to_owned(),
		Err(Error::Invalid(why) | Error::Internal(why)) => format!("not kept: {why}"),
		Err(error) => format!("not kept: {error:?}"),
	};
	let mut detail = json!({ "call": call.id, "app": app, "audio": audio });
	let outcome = match &saved {
		Ok(clip) => {
			detail["clip"] = json!(clip.id);
			Outcome::Allowed {
				records: clip.chunks as u64,
				bytes: clip.bytes,
			}
		}
		Err(_) => {
			Outcome::Allowed {
				records: 0,
				bytes: 0,
			}
		}
	};
	match state.vault.store.record(call.id) {
		Ok(Some(mut stored)) => {
			stored.data.insert("audio".into(), json!(audio));
			if let Ok(clip) = &saved {
				stored.data.insert("clip".into(), json!(clip.id));
			}
			// Only a call still in the history is annotated; a forgotten
			// call stays forgotten.
			if let Err(error) = state.vault.store.replace_existing_records(&[stored]) {
				tracing::warn!(%error, "could not note the call's clip");
			}
		}
		// Deleted from the history while its audio was being kept.
		Ok(None) => {}
		Err(error) => tracing::warn!(%error, "could not read the call back"),
	}
	if let Err(error) = state
		.vault
		.store
		.audit(AuditEvent::new(Actor::System, "call.keep", "comms.call", outcome).detail(detail))
	{
		tracing::warn!(%error, "could not audit keeping a call");
	}
}

/// Read the call separately from the bounded excerpts in History. Only
/// follow a reciprocal link, never a caller-supplied arbitrary clip id.
pub async fn detail(
	axum::extract::State(state): axum::extract::State<Arc<State>>,
	_owner: crate::authn::Owner,
	axum::Json(id): axum::Json<quant_core::RecordId>,
) -> crate::error::ApiResult<axum::Json<quant_api::CallDetail>> {
	let store = &state.vault.store;
	let call = store
		.record(id)?
		.filter(|r| r.stream.as_str() == "comms.call")
		.ok_or(Error::NotFound)?;
	let clip = field(&call, "clip")
		.and_then(|s| s.parse().ok())
		.map(|id| store.record(id))
		.transpose()?
		.flatten()
		.filter(|r| {
			r.stream.as_str() == "audio.clip"
				&& r.device == call.device
				&& r.data.get("call") == Some(&json!(id))
		});
	let mut detail = quant_api::CallDetail {
		provider: field(&call, "app").unwrap_or("Call").to_owned(),
		start: call.start,
		end: call.end,
		clip: clip
			.as_ref()
			.and_then(|c| c.media.clone().map(|media| (c.id, media))),
		transcript: String::new(),
		status: None,
		cues: Vec::new(),
	};
	if let Some(clip) = clip {
		let text = clip.text.as_deref().unwrap_or_default();
		let title = field(&clip, "title").unwrap_or_default();
		text.strip_prefix(title)
			.unwrap_or(text)
			.trim()
			.clone_into(&mut detail.transcript);
		if detail.transcript.is_empty() {
			detail.status = Some(match field(&clip, "transcript_status") {
				Some("pending") => "Transcribing on this computer. Refresh in a moment.".into(),
				Some("no speech found") => "No speech was detected.".into(),
				Some(reason) if reason != "done" => format!("Transcript {reason}"),
				_ => "There is no transcript for this call.".into(),
			});
		}
	} else {
		detail.status = Some(match field(&call, "audio") {
			Some("kept") => "The recording is no longer available.".into(),
			Some(reason) => reason.to_owned(),
			None if call.data.get("keep_audio") == Some(&json!(true)) => {
				"Saving the recording. Refresh in a moment.".into()
			}
			None => "Audio was off for this call.".into(),
		});
	}
	context(store, &call, &mut detail)?;
	crate::owner::owner_audit(
		&state,
		"call.read",
		id.to_string(),
		json!({"cues":detail.cues.len()}),
	)?;
	Ok(axum::Json(detail))
}

fn field<'a>(r: &'a Record, key: &str) -> Option<&'a str> {
	r.data.get(key)?.as_str()
}

/// Only use existing observations of the same app on this device. Never
/// return a window title, meeting code, participant name or raw OCR.
fn context(
	store: &quant_store::Store,
	call: &Record,
	detail: &mut quant_api::CallDetail,
) -> Result<(), Error> {
	use quant_store::RecordQuery;
	use quant_store::Selector;
	let Some(end) = call.end else { return Ok(()) };
	let Ok(range) = quant_core::TimeRange::new(call.start, end) else {
		return Ok(());
	};
	let browser = call.data.get("browser") == Some(&json!(true));
	let app = detail.provider.as_str();
	if !browser && !matches!(app, "Zoom" | "Teams" | "Google Meet") {
		return Ok(());
	}
	let selector = Selector {
		streams: ["apps.focus", "screen.frame"]
			.map(|s| s.parse().expect("built-in stream"))
			.to_vec(),
		..Selector::default()
	};
	let mut provider = None;
	let mut camera = None;
	let mut previous = None;
	// Bound the work even for a call left running overnight.
	for r in store.records(&RecordQuery::new(selector, range).oldest_first().limit(1200))? {
		if r.device != call.device || !matches!(r.stream.as_str(), "apps.focus" | "screen.frame") {
			continue;
		}
		let focused = field(&r, "app").unwrap_or_default();
		if !focused.eq_ignore_ascii_case(app)
			&& !matches!(
				(app, focused),
				("Chrome", "Google Chrome")
					| ("Edge", "Microsoft Edge")
					| ("Teams", "Microsoft Teams")
					| ("Zoom", "zoom.us" | "Zoom Workplace")
			) {
			continue;
		}
		if browser {
			let Some(service) = meeting_service(field(&r, "title").unwrap_or_default()) else {
				continue;
			};
			if provider.is_some_and(|p| p != service) {
				detail.cues.clear();
				return Ok(());
			}
			provider = Some(service);
		}
		if r.stream.as_str() != "screen.frame" || r.start < call.start {
			continue;
		}
		let elapsed = r.start.duration_since(call.start).as_secs().unsigned_abs();
		let (visible, reaction) = screen_cues(r.text.as_deref().unwrap_or_default());
		if let Some(label) = visible
			&& camera != visible
			&& detail.cues.len() < 64
		{
			detail.cues.push((elapsed, label.into()));
			camera = visible;
		}
		if let Some(label) = reaction
			&& reaction != previous
			&& detail.cues.len() < 64
		{
			detail.cues.push((elapsed, label.into()));
		}
		previous = reaction;
	}
	if let Some(provider) = provider {
		detail.provider = format!("{provider} in {app}");
	}
	Ok(())
}

fn meeting_service(title: &str) -> Option<&'static str> {
	let title = [
		" - Google Chrome",
		" - Microsoft Edge",
		" — Mozilla Firefox",
	]
	.iter()
	.find_map(|suffix| title.strip_suffix(suffix))
	.unwrap_or(title);
	if title.starts_with("Meet - ")
		|| title.starts_with("Google Meet - ")
		|| title.ends_with(" - Google Meet")
	{
		Some("Google Meet")
	} else if title.starts_with("Zoom Meeting") {
		Some("Zoom")
	} else if title.ends_with(" | Microsoft Teams") && title.contains("Meeting") {
		Some("Teams")
	} else {
		None
	}
}

/// Ignore conflicting controls, for example when two windows are visible.
fn screen_cues(text: &str) -> (Option<&'static str>, Option<&'static str>) {
	let (mut on, mut off) = (false, false);
	let mut reaction = None;
	for line in text.lines().map(str::trim) {
		match line {
			"Your camera is off" | "Turn on camera" | "Start Video" => off = true,
			"Your camera is on" | "Turn off camera" | "Stop Video" => on = true,
			_ if line.ends_with(" raised a hand") || line.ends_with(" raised their hand") => {
				reaction = Some("Hand raised");
			}
			_ if line.ends_with(" reacted with 👍") => reaction = Some("Thumbs-up reaction"),
			_ => {}
		}
	}
	let camera = match (on, off) {
		(true, false) => Some("Camera on"),
		(false, true) => Some("Camera off"),
		_ => None,
	};
	(camera, reaction)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn ambiguous_frames_do_not_change_camera_state() {
		assert_eq!(
			screen_cues("Start Video\nStop Video\nAlex reacted with 👍"),
			(None, Some("Thumbs-up reaction"))
		);
		assert_eq!(screen_cues("Should I click Turn on camera?"), (None, None));
		assert_eq!(
			meeting_service("Monday - Google Meet - Google Chrome"),
			Some("Google Meet")
		);
		assert_eq!(meeting_service("How to use Google Meet"), None);
	}
}
