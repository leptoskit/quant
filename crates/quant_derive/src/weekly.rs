//! One record per local week: how the week went, and the plain correlations
//! between body and behaviour that a person asks about ("how did I sleep
//! after late screen time?").

use std::collections::BTreeMap;
use std::fmt::Write;

use jiff::SignedDuration;
use jiff::Timestamp;
use jiff::civil::Date;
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
use crate::daily::day_range;
use crate::daily::is_asleep_stage;
use crate::daily::night_range;
use crate::stable_id;

/// A finding is not stated with fewer points than this.
const MIN_POINTS: usize = 5;

/// How many earlier weeks the correlations draw on, the current week
/// included.
const WINDOW_WEEKS: i64 = 4;

/// The minutes a focus span must reach to count as a focus stretch.
const FOCUS_MINUTES: f64 = 25.0;

/// Cap for bulk record loads over a 5-week window.
const BULK_RECORD_LIMIT: usize = 200_000;

fn stream(name: &str) -> StreamId {
	name.parse().expect("built-in stream")
}

/// The Monday on which the local week containing `t` starts.
pub fn monday_of(t: Timestamp, tz: &TimeZone) -> Date {
	week_start(t.to_zoned(tz.clone()).date())
}

/// The Monday on or before `date`.
pub fn week_start(date: Date) -> Date {
	date - SignedDuration::from_hours(24 * i64::from(date.weekday().to_monday_zero_offset()))
}

/// The span of the week starting `monday`, in `tz`.
fn week_range(monday: Date, tz: &TimeZone) -> Result<TimeRange, StoreError> {
	let start = day_range(monday, tz)?.start;
	TimeRange::new(start, start + SignedDuration::from_hours(24 * 7))
		.map_err(|e| StoreError::Invalid(e.to_string()))
}

fn hm(seconds: f64) -> String {
	#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
	let minutes = (seconds / 60.0).round().max(0.0) as u64;
	if minutes < 60 {
		format!("{minutes}m")
	} else {
		format!("{}h {:02}m", minutes / 60, minutes % 60)
	}
}

/// Total seconds per group of one event stream over a range.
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

/// The average of `values` (their mean) and how many there are.
fn average(values: &[f64]) -> (f64, usize) {
	let n = values.len();
	if n == 0 {
		(0.0, 0)
	} else {
		(values.iter().sum::<f64>() / n as f64, n)
	}
}

/// Whether the night ending on `date` saw screen use after 23:00 (until
/// 02:00, the small hours).
fn late_screen_for_day(store: &Store, day: TimeRange) -> Result<bool, StoreError> {
	let window = TimeRange::new(
		day.start + SignedDuration::from_hours(23),
		day.start + SignedDuration::from_hours(26),
	)
	.map_err(|e| StoreError::Invalid(e.to_string()))?;
	Ok(!store
		.records(&RecordQuery::new(Selector::stream(stream("screen.frame")), window).limit(1))?
		.is_empty())
}

/// The Pearson correlation of paired values, or `None` where one side has
/// no variance.
fn pearson(pairs: &[(f64, f64)]) -> Option<f64> {
	let n = pairs.len() as f64;
	let (mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
	for &(x, y) in pairs {
		sx += x;
		sy += y;
		sxx += x * x;
		syy += y * y;
		sxy += x * y;
	}
	let numerator = n * sxy - sx * sy;
	let denominator = ((n * sxx - sx * sx) * (n * syy - sy * sy)).sqrt();
	if denominator == 0.0 {
		None
	} else {
		Some(numerator / denominator)
	}
}

/// Clipped overlap seconds of `[a_start, a_end]` against `[b.start, b.end)`.
fn overlap_seconds(a_start: Timestamp, a_end: Timestamp, b: TimeRange) -> f64 {
	let lo = a_start.max(b.start);
	let hi = a_end.min(b.end);
	if hi > lo {
		hi.duration_since(lo).as_secs_f64()
	} else {
		0.0
	}
}

/// Compute resting HR (mean of lowest 10% of minute means) from a day's minute
/// means.
fn resting_from_means(means: &mut [f64]) -> Option<f64> {
	if means.is_empty() {
		return None;
	}
	means.sort_by(f64::total_cmp);
	let lowest = &means[..means.len().div_ceil(10)];
	Some(lowest.iter().sum::<f64>() / lowest.len() as f64)
}

/// Summarise the week starting `monday` (in `tz`) into a `memory.weekly`
/// record, or `None` when nothing is reportable. Findings state their
/// numbers and how many days they rest on, and stay silent below
/// [`MIN_POINTS`] data points.
#[allow(clippy::too_many_lines)]
pub fn summarize_week(
	store: &Store,
	monday: Date,
	tz: &TimeZone,
) -> Result<Option<Record>, StoreError> {
	let monday = week_start(monday);
	let range = week_range(monday, tz)?;
	let mut parts: Vec<String> = Vec::new();
	let mut data = serde_json::Map::new();
	data.insert("date".into(), monday.to_string().into());

	// Precompute the 36 local days: index 0 is `window_start - 1d` (needed for
	// prior-day steps on the first day of the 5-week correlation), indices
	// 1..=35 are the 5-week window (`window_start .. monday + 7d`), indices
	// 22..=28 are the previous week, and indices 29..=35 are this week.
	let window_start = monday - SignedDuration::from_hours(24 * 7 * WINDOW_WEEKS);
	let first_date = window_start
		.yesterday()
		.map_err(|e| StoreError::Invalid(e.to_string()))?;
	let mut day_ranges: Vec<TimeRange> = Vec::with_capacity(36);
	let mut cursor = first_date;
	for _ in 0..36 {
		day_ranges.push(day_range(cursor, tz)?);
		cursor = cursor
			.tomorrow()
			.map_err(|e| StoreError::Invalid(e.to_string()))?;
	}
	let five_week_range = TimeRange::new(day_ranges[1].start, range.end)
		.map_err(|e| StoreError::Invalid(e.to_string()))?;

	// 1. Bulk-load all sleep spans over the 5-week night range (1 query vs 49).
	let nights: Vec<TimeRange> = day_ranges.iter().map(|&d| night_range(d)).collect();
	let sleep_span = TimeRange::new(nights[1].start, nights[35].end)
		.map_err(|e| StoreError::Invalid(e.to_string()))?;
	let mut sleep_totals = [0.0f64; 36];
	for record in store.records(
		&RecordQuery::new(Selector::stream(stream("health.sleep")), sleep_span)
			.limit(BULK_RECORD_LIMIT),
	)? {
		let Some(stage) = record.data.get("stage").and_then(serde_json::Value::as_str) else {
			continue;
		};
		if !is_asleep_stage(stage) {
			continue;
		}
		let rec_end = record.end.unwrap_or(record.start);
		if rec_end <= record.start {
			continue;
		}
		let first_idx = nights[1..].partition_point(|n| n.end <= record.start) + 1;
		for idx in first_idx..36 {
			if nights[idx].start >= rec_end {
				break;
			}
			sleep_totals[idx] += overlap_seconds(record.start, rec_end, nights[idx]);
		}
	}
	let sleep_by_day: Vec<Option<f64>> = sleep_totals
		.iter()
		.map(|&s| (s > 0.0).then_some(s))
		.collect();

	// Average sleep, and its change from the previous week.
	let this_week_sleep: Vec<f64> = sleep_by_day[29..36].iter().flatten().copied().collect();
	let (sleep_avg, sleep_count) = average(&this_week_sleep);
	if sleep_count >= MIN_POINTS {
		parts.push(format!(
			"Slept on average {} per night ({sleep_count} nights).",
			hm(sleep_avg)
		));
		data.insert(
			"sleep_seconds_avg".into(),
			json!({ "value": sleep_avg, "nights": sleep_count }),
		);
		let previous_week: Vec<f64> = sleep_by_day[22..29].iter().flatten().copied().collect();
		let (previous_avg, previous_count) = average(&previous_week);
		if previous_count >= MIN_POINTS {
			let change = sleep_avg - previous_avg;
			let direction = if change >= 0.0 { "more" } else { "less" };
			parts.push(format!(
				"That is {} {direction} than the week before ({previous_count} nights).",
				hm(change.abs())
			));
			data.insert(
				"sleep_change_seconds".into(),
				json!({ "value": change, "nights": previous_count }),
			);
		}
	}

	// 2. Bulk-load 1-minute heart rate summary over the 5-week span (1 query vs
	//    42).
	let hr_span = TimeRange::new(day_ranges[1].start, day_ranges[35].end)
		.map_err(|e| StoreError::Invalid(e.to_string()))?;
	let hr_buckets = store.series_summary(
		&stream("health.heart_rate"),
		hr_span,
		SignedDuration::from_mins(1),
	)?;
	let mut hr_means_by_day: Vec<Vec<f64>> = vec![Vec::new(); 36];
	for bucket in &hr_buckets {
		let Some(mean) = bucket
			.channels
			.get("bpm")
			.and_then(quant_store::ChannelStats::mean)
		else {
			continue;
		};
		let idx = day_ranges[1..].partition_point(|d| d.end <= bucket.start) + 1;
		if idx < 36 && bucket.start >= day_ranges[idx].start {
			hr_means_by_day[idx].push(mean);
		}
	}
	let resting_by_day: Vec<Option<f64>> = hr_means_by_day
		.iter_mut()
		.map(|means| resting_from_means(means))
		.collect();

	// Resting heart rate, over this week's days with data.
	let resting: Vec<f64> = resting_by_day[29..36].iter().flatten().copied().collect();
	let (resting_avg, resting_days) = average(&resting);
	if resting_days >= MIN_POINTS {
		parts.push(format!(
			"Resting heart rate averaged {resting_avg:.0} bpm ({resting_days} days)."
		));
		data.insert(
			"resting_hr_avg".into(),
			json!({ "value": resting_avg, "days": resting_days }),
		);
	}

	// 3. Bulk-load steps over the 36-day span with 15-minute buckets so every
	// local timezone offset and DST shift aligns cleanly (1 query vs 42).
	let steps_span = TimeRange::new(day_ranges[0].start, day_ranges[35].end)
		.map_err(|e| StoreError::Invalid(e.to_string()))?;
	let step_buckets = store.series_summary(
		&stream("health.steps"),
		steps_span,
		SignedDuration::from_mins(15),
	)?;
	let mut step_totals = [0.0f64; 36];
	let mut step_seen = [false; 36];
	for bucket in &step_buckets {
		let Some(stat) = bucket.channels.get("steps") else {
			continue;
		};
		let idx = day_ranges.partition_point(|d| d.end <= bucket.start);
		if idx < 36 && bucket.start >= day_ranges[idx].start {
			step_totals[idx] += stat.sum;
			step_seen[idx] = true;
		}
	}
	let steps_by_day: Vec<Option<f64>> = (0..36)
		.map(|i| step_seen[i].then_some(step_totals[i]))
		.collect();

	// Steps this week.
	let steps: Vec<f64> = steps_by_day[29..36].iter().flatten().copied().collect();
	let (steps_avg, steps_days) = average(&steps);
	if steps_days >= MIN_POINTS {
		parts.push(format!(
			"Walked {steps_avg:.0} steps a day on average ({steps_days} days)."
		));
		data.insert(
			"steps_avg".into(),
			json!({ "value": steps_avg, "days": steps_days }),
		);
	}

	// 4. Bulk-load `apps.focus` over the 5-week span (1 query serves top apps,
	// this week's focus stretches, and 5-week focus-by-hour).
	let focus_records = store.records(
		&RecordQuery::new(Selector::stream(stream("apps.focus")), five_week_range)
			.limit(BULK_RECORD_LIMIT),
	)?;
	let mut app_totals: BTreeMap<String, f64> = if focus_records.len() >= BULK_RECORD_LIMIT {
		grouped(store, "apps.focus", range, "app")?
	} else {
		let mut totals = BTreeMap::new();
		for record in &focus_records {
			let rec_end = record.end.unwrap_or(record.start);
			if rec_end < range.start || record.start >= range.end {
				continue;
			}
			let app = match record.data.get("app") {
				Some(serde_json::Value::String(s)) => Some(s.clone()),
				Some(serde_json::Value::Number(n)) => Some(n.to_string()),
				_ => None,
			};
			if let Some(app) = app {
				*totals.entry(app).or_insert(0.0) += overlap_seconds(record.start, rec_end, range);
			}
		}
		totals
	};

	// Where the screen time went.
	let mut apps: Vec<(String, f64)> = std::mem::take(&mut app_totals).into_iter().collect();
	apps.sort_by(|a, b| b.1.total_cmp(&a.1));
	let top: Vec<String> = apps.iter().take(5).map(|(app, _)| app.clone()).collect();
	if !top.is_empty() {
		let joined = top.join(", ");
		parts.push(format!("Most screen time in {joined}."));
		data.insert(
			"top_apps".into(),
			json!(
				apps.iter()
					.map(|(app, seconds)| json!({ "app": app, "seconds": seconds }))
					.collect::<Vec<_>>()
			),
		);
	}

	// Focus stretches of 25+ minutes (this week + 5-week focus-by-hour).
	let min_focus_secs = FOCUS_MINUTES * 60.0;
	let mut this_week_focus_seconds = 0.0f64;
	let mut this_week_focus_count = 0usize;
	let mut hours: BTreeMap<u8, f64> = BTreeMap::new();
	let mut total_focus_spans = 0usize;
	for record in &focus_records {
		let Some(end) = record.end else { continue };
		let seconds = end.duration_since(record.start).as_secs_f64();
		if seconds < min_focus_secs {
			continue;
		}
		total_focus_spans += 1;
		let hour = u8::try_from(record.start.to_zoned(tz.clone()).hour()).unwrap_or_default();
		*hours.entry(hour).or_insert(0.0) += seconds / 60.0;
		if record.start < range.end && end > range.start {
			this_week_focus_seconds += seconds;
			this_week_focus_count += 1;
		}
	}
	if this_week_focus_count >= MIN_POINTS {
		parts.push(format!(
			"Focused for {} across {this_week_focus_count} stretches of {FOCUS_MINUTES}+ minutes.",
			hm(this_week_focus_seconds),
		));
		data.insert(
			"focus_seconds".into(),
			json!({ "value": this_week_focus_seconds, "spans": this_week_focus_count }),
		);
	}

	// 5. Sleep on nights with screen use past 23:00 versus other nights, over
	// the last five weeks. Skip screen probes entirely if no frames exist in
	// the span or no sleep was recorded.
	if sleep_by_day[1..36].iter().any(Option::is_some) {
		let late_span = TimeRange::new(
			day_ranges[1].start + SignedDuration::from_hours(23),
			day_ranges[35].start + SignedDuration::from_hours(26),
		)
		.map_err(|e| StoreError::Invalid(e.to_string()))?;
		let has_any_frames = !store
			.overview(&Selector::stream(stream("screen.frame")), late_span)?
			.is_empty();
		let mut late: Vec<f64> = Vec::new();
		let mut other: Vec<f64> = Vec::new();
		for idx in 1..36 {
			if let Some(night) = sleep_by_day[idx] {
				if has_any_frames && late_screen_for_day(store, day_ranges[idx])? {
					late.push(night);
				} else {
					other.push(night);
				}
			}
		}
		if late.len() + other.len() >= MIN_POINTS && !late.is_empty() && !other.is_empty() {
			let (late_avg, late_nights) = average(&late);
			let (other_avg, other_nights) = average(&other);
			parts.push(format!(
				"After screen use past 23:00 slept {} ({late_nights} nights), otherwise {} \
				 ({other_nights} nights).",
				hm(late_avg),
				hm(other_avg)
			));
			data.insert(
				"sleep_after_late_screen".into(),
				json!({
					"late_seconds_avg": late_avg,
					"late_nights": late_nights,
					"other_seconds_avg": other_avg,
					"other_nights": other_nights,
				}),
			);
		}
	}

	// Resting heart rate versus the previous day's steps, over the last
	// five weeks (all computed in memory from the bulk loads above).
	{
		let mut pairs: Vec<(f64, f64)> = Vec::new();
		for idx in 1..36 {
			if let (Some(resting), Some(prev_steps)) = (resting_by_day[idx], steps_by_day[idx - 1])
			{
				pairs.push((resting, prev_steps));
			}
		}
		if pairs.len() >= MIN_POINTS
			&& let Some(r) = pearson(&pairs)
		{
			parts.push(format!(
				"Resting heart rate and the previous day's steps correlate at r={r:.2} ({} days).",
				pairs.len()
			));
			data.insert(
				"resting_hr_vs_prior_steps".into(),
				json!({ "r": r, "days": pairs.len() }),
			);
		}
	}

	// The best two hours for focus, over the last five weeks.
	let mut by_hour: Vec<(u8, f64, usize)> = hours
		.into_iter()
		.map(|(hour, minutes)| (hour, minutes, total_focus_spans))
		.collect();
	by_hour.sort_by(|(_, a, _), (_, b, _)| b.total_cmp(a));
	if by_hour
		.first()
		.is_some_and(|(_, _, points)| *points >= MIN_POINTS)
	{
		let best = &by_hour[..2.min(by_hour.len())];
		let shown: Vec<String> = best
			.iter()
			.map(|(hour, minutes, _)| format!("{hour}:00 with {minutes:.0}m"))
			.collect();
		parts.push(format!("Focus peaks at {}.", shown.join(" and ")));
		data.insert(
			"focus_by_hour".into(),
			json!(
				best.iter()
					.map(
						|(hour, minutes, points)| json!({ "hour": hour, "minutes": minutes, "spans": points })
					)
					.collect::<Vec<_>>()
			),
		);
	}

	if parts.is_empty() {
		return Ok(None);
	}
	let mut text = format!("Week of {monday}:");
	for part in parts {
		let _ = write!(text, " {part}");
	}

	let mut record = Record::new(stream("memory.weekly"), DERIVED_DEVICE)
		.starting(range.start)
		.ending(range.end)
		.with_text(text)
		.with("date", monday.to_string())
		.with("activity", "week")
		.with("derived_from", "weekly");
	for (key, value) in data {
		record = record.with(&key, value);
	}
	record.id = stable_id(&["weekly", &monday.to_string()]);
	Ok(Some(record))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn weeks_start_on_monday_in_the_owners_zone() {
		// 2026-11-08 is a Sunday; its week started on the 2nd.
		let sunday: Timestamp = "2026-11-08T12:00:00Z".parse().unwrap();
		assert_eq!(monday_of(sunday, &TimeZone::UTC).to_string(), "2026-11-02");
		// 16:00 UTC is already Monday 01:00 in Tokyo, so the same instant
		// belongs to the next week there.
		let evening: Timestamp = "2026-11-08T16:00:00Z".parse().unwrap();
		assert_eq!(
			monday_of(evening, &TimeZone::get("Asia/Tokyo").unwrap()).to_string(),
			"2026-11-09"
		);
		assert_eq!(
			week_start("2026-11-06".parse::<Date>().unwrap()).to_string(),
			"2026-11-02"
		);
	}

	#[test]
	fn averages_count_their_points() {
		assert_eq!(average(&[]), (0.0, 0));
		assert_eq!(average(&[2.0, 4.0, 6.0]), (4.0, 3));
	}

	#[test]
	fn pearson_needs_variance_on_both_sides() {
		assert_eq!(pearson(&[(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)]), Some(1.0));
		assert_eq!(pearson(&[(1.0, 2.0), (2.0, 2.0), (3.0, 2.0)]), None);
		assert_eq!(pearson(&[(1.0, 2.0), (2.0, 3.0), (3.0, 4.0)]), Some(1.0));
		assert_eq!(pearson(&[(1.0, 4.0), (2.0, 3.0), (3.0, 2.0)]), Some(-1.0));
		assert_eq!(pearson(&[]), None);
	}

	#[test]
	fn minutes_read_as_hours_and_minutes() {
		assert_eq!(hm(3_600.0), "1h 00m");
		assert_eq!(hm(7_500.0), "2h 05m");
		assert_eq!(hm(90.0), "2m");
	}
}
