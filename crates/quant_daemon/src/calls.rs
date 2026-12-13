//! Keeping a call's audio once the call ends.
//!
//! The `calls` capture source only notices calls; the audio is already in
//! the Rewind buffer. When a `comms.call` record arrives asking for its audio
//! to be kept, the call's stretch of the buffer (with a few seconds of lead
//! in) becomes an `audio.clip` titled after the app, which is transcribed on
//! this machine like any saved moment. The call record then points at the
//! clip, and says why when there was nothing to keep.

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
