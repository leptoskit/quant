//! One record per hour: what held attention, where it happened, and how the
//! body was doing.

use std::collections::BTreeMap;

use jiff::SignedDuration;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use quant_core::Record;
use quant_core::StreamId;
use quant_core::TimeRange;
use quant_store::RecordQuery;
use quant_store::Selector;
use quant_store::Store;
use quant_store::StoreError;
use serde_json::json;

use crate::DERIVED_DEVICE;
use crate::stable_id;

/// The meta key holding the latest hour computed.
pub const WATERMARK: &str = "derive.episode";

fn stream(name: &str) -> StreamId {
	name.parse().expect("built-in stream")
}

/// The start of the local hour containing `t`.
pub fn hour_start(t: Timestamp, tz: &TimeZone) -> Timestamp {
	let local = t.to_zoned(tz.clone());
	local
		.with()
		.minute(0)
		.second(0)
		.subsec_nanosecond(0)
		.build()
		.map_or(t, |hour| hour.timestamp())
}

fn grouped(
	store: &Store,
	name: &str,
	range: TimeRange,
	key: &str,
) -> Result<BTreeMap<String, f64>, StoreError> {
	let mut totals = BTreeMap::new();
	for bucket in store.durations(&stream(name), range, Some(key), range.duration())? {
		if let Some(group) = bucket.group {
			*totals.entry(group).or_insert(0.0) += bucket.seconds;
		}
	}
	Ok(totals)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn minutes(seconds: f64) -> String {
	format!("{} min", (seconds / 60.0).round().max(0.0) as u64)
}

fn join_and(items: &[String]) -> String {
	match items {
		[] => String::new(),
		[one] => one.clone(),
		[a, b] => format!("{a} and {b}"),
		[rest @ .., last] => format!("{} and {last}", rest.join(", ")),
	}
}

fn place_name(record: &Record) -> Option<String> {
	["name", "label", "place"].iter().find_map(|key| {
		record
			.data
			.get(*key)
			.and_then(serde_json::Value::as_str)
			.map(str::to_owned)
	})
}

#[allow(clippy::too_many_arguments)]
fn build_episode_record(
	start: Timestamp,
	end: Timestamp,
	tz: &TimeZone,
	app_totals: BTreeMap<String, f64>,
	place: Option<String>,
	posture: &BTreeMap<String, f64>,
	heart: Option<(f64, f64, f64)>,
	steps_seen: bool,
	steps: f64,
	speech_seconds: f64,
) -> Option<Record> {
	let mut apps: Vec<(String, f64)> = app_totals.into_iter().collect();
	apps.sort_by(|a, b| b.1.total_cmp(&a.1));
	apps.truncate(3);

	let mut postures: Vec<(&String, &f64)> = posture.iter().collect();
	postures.sort_by(|a, b| b.1.total_cmp(a.1));

	let clock = |t: Timestamp| t.to_zoned(tz.clone()).strftime("%H:%M").to_string();
	let mut parts: Vec<String> = Vec::new();
	if !apps.is_empty() {
		let top: Vec<String> = apps
			.iter()
			.map(|(app, seconds)| format!("{app} ({})", minutes(*seconds)))
			.collect();
		parts.push(format!("mostly {}", join_and(&top)));
	}
	if let Some(place) = &place {
		parts.push(format!("at {place}"));
	}
	if !postures.is_empty() {
		let shown: Vec<String> = postures
			.iter()
			.map(|(posture, seconds)| {
				format!("{} {}", posture.replace('_', " "), minutes(**seconds))
			})
			.collect();
		parts.push(shown.join(", "));
	}
	if let Some((min, mean, max)) = heart {
		parts.push(format!("heart rate {min:.0}–{max:.0} bpm (avg {mean:.0})"));
	}
	if steps_seen {
		parts.push(format!("{steps:.0} steps"));
	}
	if speech_seconds > 0.0 {
		parts.push(format!("{} of speech", minutes(speech_seconds)));
	}
	if parts.is_empty() {
		return None;
	}
	let text = format!("{}–{}: {}.", clock(start), clock(end), parts.join(", "));

	let mut record = Record::new(stream("memory.episode"), DERIVED_DEVICE)
		.starting(start)
		.ending(end)
		.with_text(text)
		.with("derived_from", "episode")
		.with(
			"apps",
			apps.iter()
				.map(|(app, seconds)| json!({ "app": app, "seconds": seconds }))
				.collect::<Vec<_>>(),
		)
		.with(
			"posture_seconds",
			serde_json::to_value(posture).unwrap_or_default(),
		)
		.with("steps", steps)
		.with("speech_seconds", speech_seconds);
	if let Some(place) = place {
		record = record.with("place", place);
	}
	if let Some((min, mean, max)) = heart {
		record = record
			.with("hr_min", min)
			.with("hr_mean", mean)
			.with("hr_max", max);
	}
	record.id = stable_id(&["episode", &start.to_string()]);
	Some(record)
}

/// Summarise the local hour `[start, start+1h)` into a `memory.episode`
/// record, or return `None` when nothing was captured in it.
pub fn summarize_hour(
	store: &Store,
	start: Timestamp,
	tz: &TimeZone,
) -> Result<Option<Record>, StoreError> {
	let start = hour_start(start, tz);
	let end = start + SignedDuration::from_hours(1);
	let range = TimeRange { start, end };

	let app_totals = grouped(store, "apps.focus", range, "app")?;

	let visits = store.records(
		&RecordQuery::new(Selector::stream(stream("location.visit")), range).oldest_first(),
	)?;
	let place = visits.iter().find_map(place_name);

	let posture = grouped(store, "motion.posture", range, "posture")?;

	let heart = {
		let buckets =
			store.series_summary(&stream("health.heart_rate"), range, range.duration())?;
		let (mut count, mut sum) = (0u64, 0.0);
		let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
		for stat in buckets.iter().filter_map(|b| b.channels.get("bpm")) {
			count += stat.count;
			sum += stat.sum;
			min = min.min(stat.min);
			max = max.max(stat.max);
		}
		(count > 0).then(|| (min, sum / count as f64, max))
	};

	let steps_summary = store.series_summary(&stream("health.steps"), range, range.duration())?;
	let steps_seen = steps_summary
		.iter()
		.any(|b| b.channels.contains_key("steps"));
	let steps: f64 = steps_summary
		.iter()
		.filter_map(|b| b.channels.get("steps"))
		.map(|s| s.sum)
		.sum();

	let speech_seconds: f64 = store
		.durations(&stream("audio.transcript"), range, None, range.duration())?
		.iter()
		.map(|b| b.seconds)
		.sum();

	Ok(build_episode_record(
		start,
		end,
		tz,
		app_totals,
		place,
		&posture,
		heart,
		steps_seen,
		steps,
		speech_seconds,
	))
}

const BULK_LIMIT: usize = 250_000;

fn group_value(record: &Record, key: &str) -> Option<String> {
	match record.data.get(key) {
		Some(serde_json::Value::String(s)) => Some(s.clone()),
		Some(serde_json::Value::Number(n)) => Some(n.to_string()),
		_ => None,
	}
}

fn accumulate_grouped_spans(
	records: &[Record],
	key: &str,
	from: Timestamp,
	hours_count: usize,
	out: &mut [BTreeMap<String, f64>],
) {
	let hour_us = 3_600_000_000i64;
	let from_us = from.as_microsecond();
	let span_end_us = from_us + i64::try_from(hours_count).unwrap_or(0) * hour_us;
	for record in records {
		let Some(group) = group_value(record, key) else {
			continue;
		};
		let rec_start = record.start.as_microsecond();
		let rec_end = record.end.map_or(rec_start, Timestamp::as_microsecond);
		if rec_end < from_us || rec_start >= span_end_us {
			continue;
		}
		if rec_end == rec_start {
			if rec_start >= from_us && rec_start < span_end_us {
				let idx = usize::try_from((rec_start - from_us) / hour_us).unwrap_or(0);
				if idx < hours_count {
					*out[idx].entry(group).or_insert(0.0) += 0.0;
				}
			}
			continue;
		}
		let lo_us = rec_start.max(from_us);
		let hi_us = rec_end.min(span_end_us);
		let lo_idx = usize::try_from((lo_us - from_us) / hour_us).unwrap_or(0);
		let hi_idx = usize::try_from((hi_us - from_us - 1) / hour_us)
			.unwrap_or(0)
			.min(hours_count - 1);
		for (idx, bucket) in out.iter_mut().enumerate().take(hi_idx + 1).skip(lo_idx) {
			let h_start = from_us + i64::try_from(idx).unwrap_or(0) * hour_us;
			let h_end = h_start + hour_us;
			let ov_us = hi_us.min(h_end) - lo_us.max(h_start);
			if ov_us > 0 {
				#[allow(clippy::cast_precision_loss)]
				let secs = ov_us as f64 / 1_000_000.0;
				*bucket.entry(group.clone()).or_insert(0.0) += secs;
			}
		}
	}
}

/// Recompute recent episodes, returning how many records were written.
///
/// The first run looks `first_run_days` back; later runs continue from the
/// stored watermark, always revisiting the current and previous hour. One run
/// processes at most `24 * first_run_days` hours, keeping the most recent.
#[allow(clippy::too_many_lines)]
pub fn update(
	store: &Store,
	now: Timestamp,
	first_run_days: i64,
	tz: &TimeZone,
) -> Result<usize, StoreError> {
	let max_hours = first_run_days.max(1).saturating_mul(24);
	let watermark = store
		.meta(WATERMARK)?
		.and_then(|value| value.parse::<Timestamp>().ok())
		.unwrap_or_else(|| now - SignedDuration::from_hours(max_hours));
	let current = hour_start(now, tz);
	let previous = current - SignedDuration::from_hours(1);
	let earliest = current - SignedDuration::from_hours(max_hours - 1);
	let from = hour_start(watermark, tz).clamp(earliest, previous);

	let hour = SignedDuration::from_hours(1);
	let hour_us = 3_600_000_000i64;
	let from_us = from.as_microsecond();
	let hours_count =
		usize::try_from((current.as_microsecond() - from_us) / hour_us + 1).unwrap_or(0);
	if hours_count == 0 {
		store.set_meta(WATERMARK, &current.to_string())?;
		return Ok(0);
	}
	let span = TimeRange {
		start: from,
		end: from + SignedDuration::from_hours(i64::try_from(hours_count).unwrap_or(1)),
	};
	let span_end_us = span.end.as_microsecond();

	// 1. apps.focus (1 bulk query instead of up to 168).
	let mut apps_by_hour: Vec<BTreeMap<String, f64>> = vec![BTreeMap::new(); hours_count];
	let app_records = store.records(
		&RecordQuery::new(Selector::stream(stream("apps.focus")), span).limit(BULK_LIMIT),
	)?;
	accumulate_grouped_spans(&app_records, "app", from, hours_count, &mut apps_by_hour);

	// 2. location.visit (1 bulk query, oldest first).
	let mut place_by_hour: Vec<Option<String>> = vec![None; hours_count];
	for visit in store.records(
		&RecordQuery::new(Selector::stream(stream("location.visit")), span)
			.oldest_first()
			.limit(BULK_LIMIT),
	)? {
		let Some(name) = place_name(&visit) else {
			continue;
		};
		let rec_start = visit.start.as_microsecond();
		let rec_end = visit.end.map_or(rec_start, Timestamp::as_microsecond);
		if rec_end < from_us || rec_start >= span_end_us {
			continue;
		}
		let lo_us = rec_start.max(from_us);
		let lo_idx = usize::try_from((lo_us - from_us) / hour_us).unwrap_or(0);
		let hi_idx = if rec_end <= rec_start {
			lo_idx
		} else {
			let hi_us = rec_end.min(span_end_us);
			usize::try_from((hi_us - from_us - 1).max(0) / hour_us).unwrap_or(lo_idx)
		}
		.min(hours_count - 1);
		for slot in &mut place_by_hour[lo_idx..=hi_idx] {
			if slot.is_none() {
				*slot = Some(name.clone());
			}
		}
	}

	// 3. motion.posture (1 bulk query).
	let mut posture_by_hour: Vec<BTreeMap<String, f64>> = vec![BTreeMap::new(); hours_count];
	let posture_records = store.records(
		&RecordQuery::new(Selector::stream(stream("motion.posture")), span).limit(BULK_LIMIT),
	)?;
	accumulate_grouped_spans(
		&posture_records,
		"posture",
		from,
		hours_count,
		&mut posture_by_hour,
	);

	// 4. health.heart_rate (1 bulk 1h-bucketed summary query).
	let mut hr_by_hour: Vec<(u64, f64, f64, f64)> =
		vec![(0, 0.0, f64::INFINITY, f64::NEG_INFINITY); hours_count];
	for bucket in store.series_summary(&stream("health.heart_rate"), span, hour)? {
		let Some(stat) = bucket.channels.get("bpm") else {
			continue;
		};
		let offset = bucket.start.as_microsecond() - from_us;
		if offset < 0 {
			continue;
		}
		let idx = usize::try_from(offset / hour_us).unwrap_or(hours_count);
		if idx < hours_count {
			let slot = &mut hr_by_hour[idx];
			slot.0 += stat.count;
			slot.1 += stat.sum;
			slot.2 = slot.2.min(stat.min);
			slot.3 = slot.3.max(stat.max);
		}
	}

	// 5. health.steps (1 bulk 1h-bucketed summary query).
	let mut steps_by_hour: Vec<(bool, f64)> = vec![(false, 0.0); hours_count];
	for bucket in store.series_summary(&stream("health.steps"), span, hour)? {
		let Some(stat) = bucket.channels.get("steps") else {
			continue;
		};
		let offset = bucket.start.as_microsecond() - from_us;
		if offset < 0 {
			continue;
		}
		let idx = usize::try_from(offset / hour_us).unwrap_or(hours_count);
		if idx < hours_count {
			steps_by_hour[idx].0 = true;
			steps_by_hour[idx].1 += stat.sum;
		}
	}

	// 6. audio.transcript (1 bulk query).
	let mut speech_by_hour: Vec<f64> = vec![0.0; hours_count];
	for rec in store.records(
		&RecordQuery::new(Selector::stream(stream("audio.transcript")), span).limit(BULK_LIMIT),
	)? {
		let rec_start = rec.start.as_microsecond();
		let rec_end = rec.end.map_or(rec_start, Timestamp::as_microsecond);
		if rec_end <= rec_start || rec_end <= from_us || rec_start >= span_end_us {
			continue;
		}
		let lo_us = rec_start.max(from_us);
		let hi_us = rec_end.min(span_end_us);
		let lo_idx = usize::try_from((lo_us - from_us) / hour_us).unwrap_or(0);
		let hi_idx = usize::try_from((hi_us - from_us - 1) / hour_us)
			.unwrap_or(0)
			.min(hours_count - 1);
		for (idx, slot) in speech_by_hour
			.iter_mut()
			.enumerate()
			.take(hi_idx + 1)
			.skip(lo_idx)
		{
			let h_start = from_us + i64::try_from(idx).unwrap_or(0) * hour_us;
			let h_end = h_start + hour_us;
			let ov_us = hi_us.min(h_end) - lo_us.max(h_start);
			if ov_us > 0 {
				#[allow(clippy::cast_precision_loss)]
				{
					*slot += ov_us as f64 / 1_000_000.0;
				}
			}
		}
	}

	// Assemble all non-empty episode records and commit in a single
	// transaction.
	let mut records: Vec<Record> = Vec::new();
	for idx in 0..hours_count {
		let start = from + SignedDuration::from_hours(i64::try_from(idx).unwrap_or(0));
		let end = start + hour;
		let (count, sum, min, max) = hr_by_hour[idx];
		let heart = (count > 0).then(|| (min, sum / count as f64, max));
		let (steps_seen, steps) = steps_by_hour[idx];
		if let Some(record) = build_episode_record(
			start,
			end,
			tz,
			std::mem::take(&mut apps_by_hour[idx]),
			place_by_hour[idx].take(),
			&posture_by_hour[idx],
			heart,
			steps_seen,
			steps,
			speech_by_hour[idx],
		) {
			records.push(record);
		}
	}

	let written = if records.is_empty() {
		0
	} else {
		store.replace_records(&records)?.stored
	};
	store.set_meta(WATERMARK, &current.to_string())?;
	Ok(written)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hours_floor_to_local_boundaries() {
		let t: Timestamp = "2026-11-06T10:37:12Z".parse().unwrap();
		assert_eq!(
			hour_start(t, &TimeZone::UTC),
			"2026-11-06T10:00:00Z".parse::<Timestamp>().unwrap()
		);
		assert_eq!(
			hour_start("2026-11-06T10:00:00Z".parse().unwrap(), &TimeZone::UTC),
			"2026-11-06T10:00:00Z".parse::<Timestamp>().unwrap()
		);
		// India is UTC+05:30, so its hours start at half past in UTC.
		let kolkata = TimeZone::get("Asia/Kolkata").unwrap();
		assert_eq!(
			hour_start(t, &kolkata),
			"2026-11-06T10:30:00Z".parse::<Timestamp>().unwrap()
		);
	}

	#[test]
	fn minutes_round_and_never_go_negative() {
		assert_eq!(minutes(360.0), "6 min");
		assert_eq!(minutes(2_280.0), "38 min");
		assert_eq!(minutes(-10.0), "0 min");
	}

	#[test]
	fn lists_join_naturally() {
		assert_eq!(join_and(&[]), "");
		assert_eq!(join_and(&["a".to_owned()]), "a");
		assert_eq!(join_and(&["a".to_owned(), "b".to_owned()]), "a and b");
		assert_eq!(
			join_and(&["a".to_owned(), "b".to_owned(), "c".to_owned()]),
			"a, b and c"
		);
	}
}
