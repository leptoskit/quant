//! The owner's history: everything captured in a range, to review and
//! delete. Only an unlocked owner session reaches these handlers; agents
//! never see this view, because it is unredacted.

use std::sync::Arc;

use axum::Json;
use axum::extract::State as AxumState;
use jiff::SignedDuration;
use jiff::Timestamp;
use quant_api::ForgetRequest;
use quant_api::HISTORY_HIDDEN;
use quant_api::HISTORY_TEXT_LIMIT;
use quant_api::History;
use quant_api::HistoryDevice;
use quant_api::HistoryRequest;
use quant_api::Purged;
use quant_api::ServedRecord;
use quant_api::StreamTally;
use quant_core::Record;
use quant_core::StreamId;
use quant_core::TimeRange;
use quant_store::RecordQuery;
use quant_store::Selector;

use crate::authn::Owner;
use crate::error::ApiResult;
use crate::error::Error;
use crate::owner::owner_audit;
use crate::state::State;

type Shared = AxumState<Arc<State>>;

/// Most records one history page returns.
const MAX_LIMIT: usize = 1000;
/// Most ids one forget deletes.
const MAX_FORGET: usize = 1000;

/// `POST /v1/owner/history`
pub async fn history(
	AxumState(state): Shared,
	_owner: Owner,
	Json(body): Json<HistoryRequest>,
) -> ApiResult<Json<History>> {
	let now = Timestamp::now();
	let to = body
		.to
		.unwrap_or(now)
		.min(now + SignedDuration::from_mins(5));
	let from = body
		.from
		.unwrap_or_else(|| to.checked_sub(SignedDuration::from_hours(24)).unwrap_or(to));
	let range = TimeRange::new(from, to).map_err(|e| Error::Invalid(e.to_string()))?;
	let limit = body.limit.unwrap_or(200).clamp(1, MAX_LIMIT);
	let selector = {
		let specs = state.specs_lock();
		selector(&body.streams, specs.keys())?
	};
	let buckets = match body.bucket_seconds {
		Some(seconds) => {
			let seconds = i64::try_from(seconds.max(60)).unwrap_or(i64::MAX);
			state
				.vault
				.store
				.bucket_counts(&selector, range, SignedDuration::from_secs(seconds))?
		}
		None => Vec::new(),
	};
	let mut query = RecordQuery::new(selector, range).limit(limit + 1);
	let mut records: Vec<(Record, Option<String>)> = match body
		.search
		.as_deref()
		.map(str::trim)
		.filter(|terms| !terms.is_empty())
	{
		Some(terms) => {
			query = query.search(terms);
			state
				.vault
				.store
				.search(&query)?
				.into_iter()
				.map(|hit| (hit.record, Some(hit.snippet)))
				.collect()
		}
		None => {
			state
				.vault
				.store
				.records(&query)?
				.into_iter()
				.map(|record| (record, None))
				.collect()
		}
	};
	let truncated = records.len() > limit;
	records.truncate(limit);
	if body.search.is_some() {
		// Search ranks by relevance; the history reads as a timeline.
		records.sort_by_key(|(record, _)| std::cmp::Reverse(record.start));
	}
	let counts = state
		.vault
		.store
		.overview(&Selector::all(), range)?
		.into_iter()
		.map(|count| {
			StreamTally {
				stream: count.stream.to_string(),
				count: count.count,
			}
		})
		.collect();
	let mut devices: Vec<HistoryDevice> = Vec::new();
	for (record, _) in &records {
		if devices.iter().any(|d| d.id == record.device) {
			continue;
		}
		if let Some((name, platform)) = state.vault.store.device_info(record.device)? {
			devices.push(HistoryDevice {
				id: record.device,
				name,
				platform,
			});
		}
	}
	Ok(Json(History {
		from: range.start,
		to: range.end,
		records: records
			.into_iter()
			.map(|(record, snippet)| served(record, snippet))
			.collect(),
		truncated,
		counts,
		buckets,
		devices,
	}))
}

/// `POST /v1/owner/forget`
pub async fn forget(
	AxumState(state): Shared,
	_owner: Owner,
	Json(body): Json<ForgetRequest>,
) -> ApiResult<Json<Purged>> {
	if body.ids.len() > MAX_FORGET {
		return Err(Error::Invalid(format!(
			"forget at most {MAX_FORGET} records at a time"
		)));
	}
	let (records, derived) = state.vault.store.forget(&body.ids)?;
	let media = state.vault.sweep_media(Timestamp::now())?;
	owner_audit(
		&state,
		"forget",
		format!("{} records", body.ids.len()),
		serde_json::json!({ "records": records, "derived": derived, "media": media }),
	)?;
	Ok(Json(Purged {
		records,
		series: 0,
		derived,
		media,
	}))
}

/// The streams a history request reads: the named ones, or every known
/// stream but the hidden high-volume ones.
fn selector<'a>(
	requested: &[String],
	known: impl Iterator<Item = &'a StreamId>,
) -> ApiResult<Selector> {
	if requested.is_empty() || requested.iter().any(|name| name == "*") {
		return Ok(Selector {
			streams: known
				.filter(|stream| !HISTORY_HIDDEN.contains(&stream.as_str()))
				.cloned()
				.collect(),
			..Selector::default()
		});
	}
	let mut selector = Selector::default();
	for name in requested {
		if let Ok(stream) = name.parse::<StreamId>() {
			selector.streams.push(stream);
		} else if let Ok(family) = name.parse() {
			selector.families.push(family);
		} else {
			return Err(Error::Invalid(format!("unknown stream `{name}`")));
		}
	}
	Ok(selector)
}

/// The owner's own record, unredacted, with its text cut short.
fn served(mut record: Record, snippet: Option<String>) -> ServedRecord {
	if let Some(text) = &mut record.text
		&& let Some((cut, _)) = text.char_indices().nth(HISTORY_TEXT_LIMIT)
	{
		text.truncate(cut);
		text.push('…');
	}
	ServedRecord {
		id: record.id,
		stream: record.stream,
		device: record.device,
		start: record.start,
		end: record.end,
		text: record.text,
		snippet,
		data: record.data,
		media: record.media,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn default_selector_hides_the_rewind_buffer_and_input_counts() {
		let known: Vec<StreamId> = [
			"audio.buffer",
			"audio.transcript",
			"input.activity",
			"screen.frame",
		]
		.iter()
		.map(|s| s.parse().unwrap())
		.collect();
		let selector = selector(&[], known.iter()).unwrap();
		let names: Vec<_> = selector.streams.iter().map(StreamId::as_str).collect();
		assert_eq!(names, ["audio.transcript", "screen.frame"]);
		let named = selector_for(&["audio.buffer"]);
		assert_eq!(named.streams.len(), 1);
		assert!(super::selector(&["no such".into()], known.iter()).is_err());
	}

	fn selector_for(names: &[&str]) -> Selector {
		let names: Vec<String> = names.iter().map(|s| (*s).to_owned()).collect();
		super::selector(&names, std::iter::empty()).unwrap()
	}

	#[test]
	fn long_text_is_cut_on_a_character_boundary() {
		let record = Record::new("screen.frame".parse().unwrap(), quant_core::DeviceId::new())
			.with_text("é".repeat(HISTORY_TEXT_LIMIT + 10));
		let served = served(record, None);
		let text = served.text.unwrap();
		assert_eq!(text.chars().count(), HISTORY_TEXT_LIMIT + 1);
		assert!(text.ends_with('…'));
	}
}
