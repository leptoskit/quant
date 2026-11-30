//! Keeping derived records up to date.

use jiff::SignedDuration;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use quant_core::StreamId;
use quant_core::TimeRange;
use quant_store::RecordQuery;
use quant_store::Selector;
use quant_store::Store;
use quant_store::StoreError;
use serde::Deserialize;
use serde::Serialize;

use crate::daily;
use crate::episode;
use crate::gait;
use crate::posture;
use crate::posture::Placement;
use crate::posture::Source;
use crate::weekly;

/// What to derive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
	/// Accelerometers to read posture from.
	pub posture_sources: Vec<Source>,
	/// How far back to look the first time.
	pub first_run_days: i64,
}

impl Default for Config {
	fn default() -> Self {
		Self {
			posture_sources: vec![Source {
				stream: "motion.accelerometer".parse().expect("built-in stream"),
				placement: Placement::Loose,
				up: [0.0, 1.0, 0.0],
			}],
			first_run_days: 7,
		}
	}
}

/// What a run did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
	/// Posture spans written.
	pub posture_spans: usize,
	/// Gait bouts written.
	pub gait_bouts: usize,
	/// Daily summaries written.
	pub days: usize,
	/// Hourly episodes written.
	pub episodes: usize,
	/// Weekly summaries written.
	pub weeks: usize,
}

const MAX_ROWS: usize = 2_000_000;

/// Bring posture spans, gait bouts, and the last two daily summaries up to
/// date.
#[allow(clippy::too_many_lines)]
pub fn run(
	store: &Store,
	config: &Config,
	now: Timestamp,
	tz: &TimeZone,
) -> Result<Report, StoreError> {
	let mut report = Report::default();
	let posture_stream: StreamId = "motion.posture".parse().expect("built-in stream");
	let gait_stream: StreamId = "motion.gait".parse().expect("built-in stream");
	let default_start = now - SignedDuration::from_hours(24 * config.first_run_days);
	// Leave the last minute alone: its samples may still be arriving.
	let end = now - SignedDuration::from_mins(1);

	for source in &config.posture_sources {
		let posture_key = format!("derive.posture.{}", source.stream);
		let gait_key = format!("derive.gait.{}", source.stream);
		let posture_wm = store
			.meta(&posture_key)?
			.and_then(|v| v.parse::<Timestamp>().ok())
			.unwrap_or(default_start);
		let gait_wm = store
			.meta(&gait_key)?
			.and_then(|v| v.parse::<Timestamp>().ok())
			.unwrap_or(default_start);
		let need_posture = end > posture_wm;
		let need_gait = end > gait_wm;
		if !need_posture && !need_gait {
			continue;
		}
		let min_wm = match (need_posture, need_gait) {
			(true, true) => posture_wm.min(gait_wm),
			(true, false) => posture_wm,
			(false, true) => gait_wm,
			(false, false) => unreachable!(),
		};
		// Load raw accelerometer batches ONCE for both posture and gait, and
		// group borrowed references by device without cloning any series data.
		let batches = store.series(&source.stream, TimeRange { start: min_wm, end }, MAX_ROWS)?;
		let mut by_device: std::collections::BTreeMap<
			quant_core::DeviceId,
			Vec<&quant_core::SeriesBatch>,
		> = std::collections::BTreeMap::new();
		for batch in &batches {
			by_device.entry(batch.device).or_default().push(batch);
		}

		if need_posture {
			store.delete_derived(&posture_stream, source.stream.as_str(), posture_wm)?;
		}
		let earlier_gait_records = if need_gait {
			store.delete_derived(&gait_stream, source.stream.as_str(), gait_wm)?;
			if by_device.is_empty() {
				Vec::new()
			} else {
				store.records(&RecordQuery::new(
					Selector::stream(gait_stream.clone()),
					TimeRange {
						start: gait_wm - SignedDuration::from_hours(24),
						end: gait_wm,
					},
				))?
			}
		} else {
			Vec::new()
		};

		let mut posture_resume = end;
		let mut gait_resume = end;
		let mut all_posture_records = Vec::new();
		let mut all_gait_records = Vec::new();

		for (device, mine) in by_device {
			let rows = posture::extract_rows(&mine);
			if need_posture && need_gait && posture_wm == gait_wm {
				// Fast common case: both watermarks match (e.g. first run or
				// steady state), so share the exact classified windows!
				let windows = posture::windows_from_rows(&rows, source.placement, source.up);
				let spans = posture::spans(
					&windows,
					SignedDuration::from_secs(30),
					SignedDuration::from_secs(20),
				);
				if let Some(open) = spans.last() {
					posture_resume = posture_resume.min(open.start);
				}
				all_posture_records.extend(posture::records(&spans, &source.stream, device));

				let bouts = gait::bouts_from_rows(&rows, &windows, source.placement);
				if let Some(open) = bouts.last() {
					gait_resume = gait_resume.min(open.start);
				}
				let sensor = device.to_string();
				let earlier: Vec<_> = earlier_gait_records
					.iter()
					.filter(|record| {
						record.data.get("sensor_device").and_then(|v| v.as_str())
							== Some(sensor.as_str())
							&& record.data.get("derived_from").and_then(|v| v.as_str())
								== Some(source.stream.as_str())
					})
					.filter_map(gait::GaitBout::stored)
					.collect();
				all_gait_records.extend(gait::records(
					&bouts,
					&earlier,
					&source.stream,
					device,
					tz,
				));
			} else {
				if need_posture {
					let lo = rows.partition_point(|(t, _)| *t < posture_wm);
					let windows =
						posture::windows_from_rows(&rows[lo..], source.placement, source.up);
					let spans = posture::spans(
						&windows,
						SignedDuration::from_secs(30),
						SignedDuration::from_secs(20),
					);
					if let Some(open) = spans.last() {
						posture_resume = posture_resume.min(open.start);
					}
					all_posture_records.extend(posture::records(&spans, &source.stream, device));
				}
				if need_gait {
					let lo = rows.partition_point(|(t, _)| *t < gait_wm);
					let gait_rows = &rows[lo..];
					let windows =
						posture::windows_from_rows(gait_rows, source.placement, source.up);
					let bouts = gait::bouts_from_rows(gait_rows, &windows, source.placement);
					if let Some(open) = bouts.last() {
						gait_resume = gait_resume.min(open.start);
					}
					let sensor = device.to_string();
					let earlier: Vec<_> = earlier_gait_records
						.iter()
						.filter(|record| {
							record.data.get("sensor_device").and_then(|v| v.as_str())
								== Some(sensor.as_str())
								&& record.data.get("derived_from").and_then(|v| v.as_str())
									== Some(source.stream.as_str())
						})
						.filter_map(gait::GaitBout::stored)
						.collect();
					all_gait_records.extend(gait::records(
						&bouts,
						&earlier,
						&source.stream,
						device,
						tz,
					));
				}
			}
		}

		if need_posture {
			if !all_posture_records.is_empty() {
				report.posture_spans += store.replace_records(&all_posture_records)?.stored;
			}
			store.set_meta(&posture_key, &posture_resume.max(posture_wm).to_string())?;
		}
		if need_gait {
			if !all_gait_records.is_empty() {
				report.gait_bouts += store.replace_records(&all_gait_records)?.stored;
			}
			store.set_meta(&gait_key, &gait_resume.max(gait_wm).to_string())?;
		}
	}

	let mut daily_records = Vec::with_capacity(2);
	for date in daily::recent_dates(now, tz) {
		daily_records.push(daily::summarize(store, date, tz)?);
	}
	report.days += store.replace_records(&daily_records)?.stored;
	report.episodes = episode::update(store, now, config.first_run_days, tz)?;
	// The current week's summary, recomputed each run so purged sources
	// stop being quoted. No data means no record, and any earlier one for
	// the week goes away with it.
	let weekly_stream: StreamId = "memory.weekly".parse().expect("built-in stream");
	let monday = weekly::monday_of(now, tz);
	let start = daily::day_range(monday, tz)?.start;
	match weekly::summarize_week(store, monday, tz)? {
		Some(record) => report.weeks += store.replace_records(&[record])?.stored,
		None => {
			store.delete_derived(&weekly_stream, "weekly", start)?;
		}
	}
	Ok(report)
}
