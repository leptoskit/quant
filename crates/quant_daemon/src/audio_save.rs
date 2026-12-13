//! Saving a moment from the rolling audio buffer.
//!
//! `/v1/audio/save` (an approved client with `audio:write`) and
//! `/v1/owner/audio/save` (an owner session) both land here. The daemon
//! closes the chunks still being recorded when the range reaches into the
//! present, joins every overlapping buffer chunk into one AAC file, and
//! stores it as an `audio.clip` record whose media never expires. The audio
//! itself is never returned — which is exactly why write scope is enough —
//! and the clip is transcribed once, in the background.

use std::sync::Arc;

use axum::Json;
use axum::extract::State as AxumState;
use jiff::SignedDuration;
use jiff::Timestamp;
use quant_access::audit::Actor;
use quant_access::audit::AuditEvent;
use quant_access::audit::Outcome;
use quant_api::RenameClip;
use quant_api::SaveAudio;
use quant_api::SavedClip;
use quant_core::Record;
use quant_core::RecordId;
use quant_core::StreamId;
use quant_core::TimeRange;
use quant_store::RecordQuery;
use quant_store::Selector;
use serde_json::json;

use crate::State;
use crate::authn::Signed;
use crate::error::ApiResult;
use crate::error::Error;

type Shared = AxumState<Arc<State>>;

/// The buffer chunks are about a minute long, so a range ending within one
/// of now may reach into the chunk still being recorded.
const CHUNK_SECS: i64 = 120;

/// How long to give the source to close the current chunks.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(6);

/// How many chunks one clip may join (a day at one minute each, plus room).
const MAX_CHUNKS: usize = 1500;

fn buffer() -> StreamId {
	StreamId::new("audio.buffer").expect("built-in stream")
}

fn clip() -> StreamId {
	StreamId::new("audio.clip").expect("built-in stream")
}

/// `POST /v1/audio/save`: save a moment, as an approved client.
pub async fn save(
	AxumState(state): Shared,
	request: Signed<SaveAudio>,
) -> ApiResult<Json<SavedClip>> {
	let caller = request.caller;
	let body = request.body;
	if let Err(denied) = caller.grant.authorize_write(&buffer(), Timestamp::now()) {
		let _ = state.vault.store.audit(AuditEvent::new(
			caller.actor(),
			"audio.save",
			buffer().as_str(),
			Outcome::Denied { reason: denied },
		));
		return Err(Error::Forbidden(denied));
	}
	// Saving joins chunks and stores a new file; hold it against the grant's
	// byte budget so a runaway client cannot fill the disk.
	let allowance =
		state
			.limiter()
			.byte_allowance(caller.grant.id, &caller.grant.limits, Timestamp::now());
	if allowance < 1024 * 1024 {
		return Err(Error::Forbidden(quant_access::Denied::RateLimited));
	}
	let saving = Arc::clone(&state);
	let saved = match tokio::task::spawn_blocking(move || save_blocking(&saving, &body))
		.await
		.map_err(|e| Error::Internal(e.to_string()))?
	{
		Ok(saved) => saved,
		Err(error) => {
			let _ = state.vault.store.audit(
				AuditEvent::new(
					caller.actor(),
					"audio.save",
					buffer().as_str(),
					Outcome::Allowed {
						records: 0,
						bytes: 0,
					},
				)
				.detail(json!({ "error": format!("{error:?}") })),
			);
			return Err(error);
		}
	};
	state.limiter().charge(
		caller.grant.id,
		&caller.grant.limits,
		saved.chunks,
		saved.bytes,
		Timestamp::now(),
	);
	state.vault.store.audit(
		AuditEvent::new(
			caller.actor(),
			"audio.save",
			buffer().as_str(),
			Outcome::Allowed {
				records: saved.chunks as u64,
				bytes: saved.bytes,
			},
		)
		.detail(json!({ "from": saved.from, "to": saved.to, "clip": saved.id })),
	)?;
	Ok(Json(saved))
}

/// `POST /v1/owner/audio/save`: save a moment, as the owner.
pub async fn owner_save(
	AxumState(state): Shared,
	_owner: crate::authn::Owner,
	Json(body): Json<SaveAudio>,
) -> ApiResult<Json<SavedClip>> {
	let saving = Arc::clone(&state);
	let saved = tokio::task::spawn_blocking(move || save_blocking(&saving, &body))
		.await
		.map_err(|e| Error::Internal(e.to_string()))??;
	state.vault.store.audit(
		AuditEvent::new(
			Actor::Owner,
			"audio.save",
			buffer().as_str(),
			Outcome::Allowed {
				records: saved.chunks as u64,
				bytes: saved.bytes,
			},
		)
		.detail(json!({ "from": saved.from, "to": saved.to, "clip": saved.id })),
	)?;
	Ok(Json(saved))
}

/// `POST /v1/audio/rename`: give a saved clip a new title, as a client with
/// `audio:write`. Only `audio.clip` records can be renamed.
pub async fn rename(AxumState(state): Shared, request: Signed<RenameClip>) -> ApiResult<Json<()>> {
	let caller = request.caller;
	let body = request.body;
	let target = clip();
	if let Err(denied) = caller.grant.authorize_write(&target, Timestamp::now()) {
		let _ = state.vault.store.audit(AuditEvent::new(
			caller.actor(),
			"audio.rename",
			target.as_str(),
			Outcome::Denied { reason: denied },
		));
		return Err(Error::Forbidden(denied));
	}
	let title = body.title.trim();
	if title.is_empty() || title.chars().count() > 200 {
		return Err(Error::Invalid("a title is 1 to 200 characters".into()));
	}
	let mut record = state
		.vault
		.store
		.record(body.id)?
		.filter(|record| record.stream == target)
		.ok_or(Error::NotFound)?;
	let old = record
		.data
		.get("title")
		.and_then(|v| v.as_str())
		.map(str::to_owned);
	// The text is the title, then the transcript once there is one.
	let transcript = match (&record.text, &old) {
		(Some(text), Some(old)) => text.strip_prefix(old.as_str()).map(str::trim_start),
		(Some(text), None) => Some(text.as_str()),
		_ => None,
	}
	.filter(|rest| !rest.is_empty())
	.map(str::to_owned);
	record.data.insert("title".into(), json!(title));
	record.text = Some(match transcript {
		Some(rest) => format!("{title}\n\n{rest}"),
		None => title.to_owned(),
	});
	// A clip the owner forgot between the read and this write stays gone.
	if state.vault.store.replace_existing_records(&[record])? == 0 {
		return Err(Error::NotFound);
	}
	state.vault.store.audit(
		AuditEvent::new(
			caller.actor(),
			"audio.rename",
			target.as_str(),
			Outcome::Allowed {
				records: 1,
				bytes: 0,
			},
		)
		.detail(json!({ "clip": body.id })),
	)?;
	Ok(Json(()))
}

fn save_blocking(state: &Arc<State>, body: &SaveAudio) -> ApiResult<SavedClip> {
	save_range(state, body, &[])
}

/// Join the buffer chunks under `body`'s range into a kept, transcribed
/// `audio.clip`, with `extra` fields in its data (a call keeps its own id
/// there). Overlapping tracks, the microphone and what the Mac played, are
/// mixed into one.
pub(crate) fn save_range(
	state: &Arc<State>,
	body: &SaveAudio,
	extra: &[(&str, serde_json::Value)],
) -> ApiResult<SavedClip> {
	let now = Timestamp::now();
	if body.to <= body.from {
		return Err(Error::Invalid("the range ends before it starts".into()));
	}
	if body.to.duration_since(body.from) > SignedDuration::from_hours(24) {
		return Err(Error::Invalid("save at most 24 hours at once".into()));
	}
	if body.to > now + SignedDuration::from_mins(5) {
		return Err(Error::Invalid("the range ends in the future".into()));
	}
	// A range reaching into the present may still be partly inside the chunk
	// being recorded; closing it now includes "just now" in the clip.
	if body.to > now - SignedDuration::from_secs(CHUNK_SECS) {
		let _ = quant_capture_macos::rewind::close_current_chunks(CLOSE_WAIT);
	}

	let range = TimeRange::new(body.from, body.to).map_err(|e| Error::Invalid(e.to_string()))?;
	let query = RecordQuery::new(Selector::stream(buffer()), range)
		.oldest_first()
		.limit(MAX_CHUNKS);
	let chunks: Vec<Record> = state
		.vault
		.store
		.records(&query)?
		.into_iter()
		.filter(|record| record.stream == buffer() && record.media.is_some())
		.collect();
	if chunks.is_empty() {
		return Err(Error::NotFound);
	}

	let rewind = crate::capture::config(state)
		.map(|config| config.rewind)
		.unwrap_or_default();
	let rate = u64::from(rewind.sample_rate.max(8000));
	let clip_from = chunks
		.iter()
		.map(|chunk| chunk.start.max(body.from))
		.min()
		.unwrap_or(body.from);
	let frames = |from: Timestamp, to: Timestamp| {
		let micros = i64::try_from(to.duration_since(from).as_micros()).unwrap_or(i64::MAX);
		micros.unsigned_abs() * rate / 1_000_000
	};
	let mut pieces = Vec::with_capacity(chunks.len());
	for chunk in &chunks {
		let end = chunk.end.unwrap_or(chunk.start);
		let used_from = body.from.max(chunk.start);
		let used_to = body.to.min(end);
		if used_to <= used_from {
			continue;
		}
		let media = chunk.media.as_ref().expect("filtered on media");
		pieces.push(quant_capture_macos::Placed {
			bytes: state.vault.get_media(&media.hash)?,
			at: frames(clip_from, used_from),
			skip_frames: frames(chunk.start, used_from),
			take_frames: frames(used_from, used_to),
		});
	}

	let joined = quant_capture_macos::mix(&pieces, rewind.sample_rate, rewind.bitrate)
		.map_err(Error::Invalid)?;
	let duration_ms = joined.duration_ms();
	let media = state.vault.put_media(&joined.bytes, "audio/mp4", None)?;
	// A clip must outlive the buffer chunks it came from, even in the
	// unlikely case its bytes hash to one of them.
	state.vault.store.set_media_expiry(&media.hash, None)?;

	let mut sources: Vec<String> = chunks
		.iter()
		.filter_map(|chunk| {
			chunk
				.data
				.get("source")
				.and_then(|value| value.as_str())
				.map(str::to_owned)
		})
		.collect();
	sources.sort();
	sources.dedup();
	let chunk_ids: Vec<RecordId> = chunks.iter().map(|chunk| chunk.id).collect();
	// The clip spans the wall-clock time it covers; its audio can be shorter
	// when stretches with nothing recorded were left out.
	let clip_to = chunks
		.iter()
		.map(|chunk| chunk.end.unwrap_or(chunk.start).min(body.to))
		.max()
		.unwrap_or(body.to)
		.max(clip_from);
	let device = crate::capture::device(state).unwrap_or_default();
	let mut record = Record::new(clip(), device)
		.starting(clip_from)
		.ending(clip_to)
		.with("sources", json!(sources))
		.with("chunk_ids", json!(chunk_ids))
		.with("duration_ms", duration_ms)
		.with("transcript_status", "pending")
		.with_media(media.clone());
	if let Some(title) = body
		.title
		.as_deref()
		.filter(|title| !title.trim().is_empty())
	{
		record = record.with("title", title.trim()).with_text(title.trim());
	}
	for (key, value) in extra {
		record = record.with(key, value.clone());
	}
	let id = record.id;
	state
		.vault
		.store
		.insert_records(std::slice::from_ref(&record))?;
	transcribe_later(Arc::clone(state), id);

	Ok(SavedClip {
		id,
		from: clip_from,
		to: clip_to,
		chunks: chunk_ids.len(),
		bytes: media.size,
	})
}

/// Transcribe a fresh clip once, at low priority, and write the text back
/// into the record. Whatever happens lands in `transcript_status` rather
/// than the log alone, so a silent clip explains itself.
fn transcribe_later(state: Arc<State>, id: RecordId) {
	std::thread::Builder::new()
		.name("quant-transcribe".to_owned())
		.spawn(move || {
			quant_capture_macos::lower_priority();
			let settings = crate::capture::config(&state)
				.map(|config| {
					quant_capture_macos::Transcribe {
						whisper_model: config.audio.whisper_model.clone(),
						language: config.audio.language.clone(),
					}
				})
				.map_err(|error| tracing::warn!(%error, "could not read the capture settings"));
			let Ok(settings) = settings else { return };
			let Some(record) = state.vault.store.record(id).unwrap_or(None) else {
				return;
			};
			let Some(media) = record.media.clone() else {
				return;
			};
			let Ok(bytes) = state.vault.get_media(&media.hash) else {
				return;
			};
			let outcome = quant_capture_macos::transcribe(&bytes, &settings);
			note_transcript(&state.vault.store, record, outcome);
		})
		.map_err(|error| tracing::warn!(%error, "could not start transcription"))
		.ok();
}

/// Put what transcribing found on the clip, if the clip is still there.
/// Transcription runs in the background, so the owner may forget the clip
/// while it runs; the write must not bring it back.
fn note_transcript(
	store: &quant_store::Store,
	mut record: Record,
	outcome: Result<String, String>,
) {
	match outcome {
		Ok(text) if !text.trim().is_empty() => {
			// Search finds the clip by its title or by what was said.
			let title = record.data.get("title").and_then(|v| v.as_str());
			record.text = Some(match title {
				Some(title) => format!("{title}\n\n{}", text.trim()),
				None => text.trim().to_owned(),
			});
			record
				.data
				.insert("transcript_status".into(), json!("done"));
		}
		Ok(_) => {
			record
				.data
				.insert("transcript_status".into(), json!("no speech found"));
		}
		Err(reason) => {
			tracing::warn!(%reason, "clip transcription failed");
			record.data.insert(
				"transcript_status".into(),
				json!(format!("unavailable: {reason}")),
			);
		}
	}
	if let Err(error) = store.replace_existing_records(&[record]) {
		tracing::warn!(%error, "could not store the clip transcript");
	}
}

#[cfg(test)]
mod tests {
	use jiff::SignedDuration;
	use jiff::Timestamp;
	use quant_core::DeviceId;
	use quant_core::MediaRef;
	use quant_crypto::VaultKey;
	use quant_store::Store;

	use super::*;

	/// A saved call clip and the call pointing at it, with the clip's media
	/// held in the store, as saving one leaves them.
	fn call_clip(store: &Store) -> (Record, Record) {
		let at = Timestamp::now();
		let media = MediaRef::of(b"call audio", "audio/mp4");
		store.note_media(&media, None).unwrap();
		let clip = Record::new("audio.clip".parse().unwrap(), DeviceId::new())
			.starting(at - SignedDuration::from_secs(120))
			.ending(at)
			.with("title", "Call on Zoom")
			.with("transcript_status", "pending")
			.with_media(media);
		let call = Record::new("comms.call".parse().unwrap(), DeviceId::new())
			.starting(at - SignedDuration::from_secs(60))
			.ending(at)
			.with("app", "Zoom")
			.with("clip", json!(clip.id));
		store.insert_records(&[call.clone(), clip.clone()]).unwrap();
		(call, clip)
	}

	#[test]
	fn a_transcript_finishing_after_forget_cannot_resurrect_the_clip() {
		let store = Store::open_in_memory(&VaultKey::generate()).unwrap();
		let (call, clip) = call_clip(&store);
		// Transcription reads the clip, then the owner forgets the call
		// before the transcript is written back.
		let stale = store.record(clip.id).unwrap().unwrap();
		store.forget(&[call.id]).unwrap();
		assert!(store.record(clip.id).unwrap().is_none());
		let media = clip.media.clone().expect("clip media");
		assert_eq!(
			store.expired_media(Timestamp::now()).unwrap(),
			vec![media.hash.clone()]
		);

		// The write the transcription thread makes when it finishes late.
		note_transcript(&store, stale, Ok("the launch slips a week".into()));

		assert!(store.record(clip.id).unwrap().is_none());
		assert_eq!(
			store.expired_media(Timestamp::now()).unwrap(),
			vec![media.hash]
		);
	}

	#[test]
	fn a_finished_transcript_still_updates_its_clip() {
		let store = Store::open_in_memory(&VaultKey::generate()).unwrap();
		let (_call, clip) = call_clip(&store);

		note_transcript(&store, clip.clone(), Ok("the launch slips a week".into()));

		let stored = store.record(clip.id).unwrap().unwrap();
		assert_eq!(stored.data["transcript_status"], "done");
		assert_eq!(
			stored.text.as_deref(),
			Some("Call on Zoom\n\nthe launch slips a week")
		);
	}
}
