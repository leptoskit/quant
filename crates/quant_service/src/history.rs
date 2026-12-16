//! The history the window shows: which local day or hour a query covers,
//! and how the daemon's records read as rows. Consecutive screenshots of
//! one app fold into one row, so a busy afternoon stays readable, and
//! deleting that row deletes every screenshot in it.

use jiff::SignedDuration;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use quant_api::History;
use quant_api::HistoryDevice;
use quant_api::ServedRecord;
use quant_core::DeviceId;
use quant_core::RecordId;
use quant_model::HistoryFilter;
use quant_model::HistoryKind;
use quant_model::HistoryQuery;
use quant_model::HistoryRow;
use quant_model::HistoryView;
use quant_model::Span;

use crate::words;

/// Most rows a history page asks the daemon for.
pub const LIMIT: usize = 600;
/// Longest text a row shows.
const TEXT: usize = 220;
/// Screenshots further apart than this start a new row.
const FOLD_GAP: SignedDuration = SignedDuration::from_mins(10);

/// The local day `days` back from `now`, as a range.
pub fn day_range(days: u32, now: Timestamp, tz: &TimeZone) -> Option<(Timestamp, Timestamp, Date)> {
	let today = now.to_zoned(tz.clone()).date();
	let day = today
		.checked_sub(SignedDuration::from_hours(24 * i64::from(days)))
		.ok()?;
	let start = day.to_zoned(tz.clone()).ok()?.timestamp();
	let end = day.tomorrow().ok()?.to_zoned(tz.clone()).ok()?.timestamp();
	Some((start, end, day))
}

/// The range a query or a span delete covers: a local day, one hour of it,
/// or the last minutes. A range never reaches past `now`.
pub fn range(span: Span, now: Timestamp, tz: &TimeZone) -> Option<(Timestamp, Timestamp)> {
	match span {
		Span::Recent { minutes } => {
			let minutes = i64::from(minutes.clamp(1, 60 * 24 * 7));
			Some((now - SignedDuration::from_mins(minutes), now))
		}
		Span::Day { day, hour } => {
			let (start, end, date) = day_range(day, now, tz)?;
			let (start, end) = match hour {
				None => (start, end),
				Some(hour) if hour < 24 => {
					let from = date
						.at(i8::try_from(hour).ok()?, 0, 0, 0)
						.to_zoned(tz.clone())
						.ok()?
						.timestamp();
					(from, (from + SignedDuration::from_hours(1)).min(end))
				}
				Some(_) => return None,
			};
			let end = end.min(now);
			(start < end).then_some((start, end))
		}
	}
}

/// "Today", "Yesterday", or "Monday 30 November".
pub fn day_label(days: u32, now: Timestamp, tz: &TimeZone) -> String {
	match days {
		0 => "Today".to_owned(),
		1 => "Yesterday".to_owned(),
		_ => {
			day_range(days, now, tz).map_or_else(
				|| format!("{days} days ago"),
				|(_, _, date)| date.strftime("%A %-d %B").to_string(),
			)
		}
	}
}

/// The window's view of a daemon history page.
pub fn view(query: HistoryQuery, history: &History, now: Timestamp, tz: &TimeZone) -> HistoryView {
	let mut rows: Vec<HistoryRow> = Vec::new();
	// A call and the clip kept from it are one row.
	let calls: std::collections::HashMap<RecordId, &ServedRecord> = history
		.records
		.iter()
		.filter(|record| record.stream.as_str() == "comms.call")
		.map(|record| (record.id, record))
		.collect();
	let clips: std::collections::HashMap<RecordId, &ServedRecord> = history
		.records
		.iter()
		.filter(|record| record.stream.as_str() == "audio.clip")
		.filter_map(|record| linked(record, "call").map(|call| (call, record)))
		.filter(|(call, _)| calls.contains_key(call))
		.collect();
	// Records arrive newest first; a fold grows backwards in time.
	let mut fold: Option<Fold> = None;
	for record in &history.records {
		let kind = kind(record.stream.as_str());
		if kind == HistoryKind::Moment
			&& linked(record, "call").is_some_and(|call| calls.contains_key(&call))
		{
			continue;
		}
		if query.filter == HistoryFilter::Calls && kind != HistoryKind::Call {
			continue;
		}
		if kind == HistoryKind::Screen {
			let app = app(record).unwrap_or_default();
			if let Some(open) = &mut fold
				&& open.app == app
				&& open.device == record.device
				&& open.earliest.duration_since(record.start) <= FOLD_GAP
			{
				open.add(record);
				continue;
			}
			if let Some(done) = fold.take() {
				rows.push(done.row(&history.devices, tz));
			}
			fold = Some(Fold::new(record, app));
			continue;
		}
		if let Some(done) = fold.take() {
			rows.push(done.row(&history.devices, tz));
		}
		let mut next = row(record, kind, &history.devices, tz);
		if kind == HistoryKind::Call {
			call_row(&mut next, record, clips.get(&record.id).copied());
		}
		rows.push(next);
	}
	if let Some(done) = fold.take() {
		rows.push(done.row(&history.devices, tz));
	}
	let hours = history
		.buckets
		.iter()
		.map(|count| u32::try_from(*count).unwrap_or(u32::MAX))
		.collect();
	HistoryView {
		day_label: day_label(query.day, now, tz),
		query,
		rows,
		hours,
		truncated: history.truncated,
		total: history.counts.iter().map(|tally| tally.count).sum(),
	}
}

/// What a stream's records are.
pub fn kind(stream: &str) -> HistoryKind {
	match stream {
		"audio.transcript" | "audio.ambient" => HistoryKind::Speech,
		"audio.clip" => HistoryKind::Moment,
		"comms.call" => HistoryKind::Call,
		s if s.starts_with("screen.") => HistoryKind::Screen,
		s if s.starts_with("apps.") => HistoryKind::App,
		s if s.starts_with("location.") => HistoryKind::Place,
		s if s.starts_with("memory.") => HistoryKind::Note,
		_ => HistoryKind::Reading,
	}
}

fn app(record: &ServedRecord) -> Option<String> {
	record
		.data
		.get("app")
		.and_then(|v| v.as_str())
		.filter(|app| !app.is_empty())
		.map(str::to_owned)
}

fn string(record: &ServedRecord, key: &str) -> Option<String> {
	record
		.data
		.get(key)
		.and_then(|v| v.as_str())
		.filter(|v| !v.trim().is_empty())
		.map(|v| v.trim().to_owned())
}

fn source(record: &ServedRecord, devices: &[HistoryDevice]) -> Option<String> {
	string(record, "source")
		.map(|source| {
			match source.as_str() {
				"screenpipe" => "Screenpipe".to_owned(),
				"activitywatch" => "ActivityWatch".to_owned(),
				_ => source,
			}
		})
		.or_else(|| {
			// The Mac's own captures need no label; anything another
			// registered device sent says where it came from.
			devices
				.iter()
				.find(|device| device.id == record.device)
				.filter(|device| device.platform != "macos")
				.map(|device| platform_name(&device.platform))
		})
}

fn platform_name(platform: &str) -> String {
	match platform {
		"android" | "ios" | "harmonyos" => "Phone".to_owned(),
		"wearos" | "watchos" | "harmonyos-watch" => "Watch".to_owned(),
		"macos" => "Mac".to_owned(),
		other => other.to_owned(),
	}
}

fn title(record: &ServedRecord, kind: HistoryKind) -> String {
	let app = app(record);
	match kind {
		HistoryKind::Speech => "Speech".to_owned(),
		HistoryKind::Call => {
			match app {
				Some(app) => format!("Call on {app}"),
				None => "Call".to_owned(),
			}
		}
		HistoryKind::Moment => string(record, "title").unwrap_or_else(|| "Saved moment".to_owned()),
		HistoryKind::Screen => app.unwrap_or_else(|| "Screen".to_owned()),
		HistoryKind::App => app.unwrap_or_else(|| "An app".to_owned()),
		HistoryKind::Place => {
			string(record, "name")
				.or_else(|| string(record, "place"))
				.unwrap_or_else(|| "Location".to_owned())
		}
		HistoryKind::Note => {
			match record.stream.as_str() {
				"memory.note" => "Note".to_owned(),
				"memory.daily" => "Daily summary".to_owned(),
				"memory.weekly" => "Weekly review".to_owned(),
				"memory.episode" => "Episode".to_owned(),
				_ => "Memory".to_owned(),
			}
		}
		HistoryKind::Reading => reading_title(record.stream.as_str()),
	}
}

fn reading_title(stream: &str) -> String {
	let leaf = stream
		.rsplit('.')
		.next()
		.unwrap_or(stream)
		.replace('_', " ");
	let mut chars = leaf.chars();
	chars.next().map_or_else(String::new, |first| {
		first.to_uppercase().chain(chars).collect()
	})
}

fn text(record: &ServedRecord, kind: HistoryKind) -> Option<String> {
	if kind == HistoryKind::App {
		// The window title says what was in front; the app is the title.
		return string(record, "window")
			.or_else(|| string(record, "title"))
			.or_else(|| string(record, "url"));
	}
	if kind == HistoryKind::Place {
		let lat = record.data.get("lat").and_then(serde_json::Value::as_f64);
		let lon = record.data.get("lon").and_then(serde_json::Value::as_f64);
		if let (Some(lat), Some(lon)) = (lat, lon) {
			return Some(format!("{lat:.4}, {lon:.4}"));
		}
	}
	record
		.snippet
		.as_deref()
		.or(record.text.as_deref())
		.and_then(|text| words::snippet(text, TEXT))
}

/// A call's row: what was said on it, and whether its audio was kept. The
/// clip's id rides along so deleting the row deletes both.
fn call_row(row: &mut HistoryRow, call: &ServedRecord, clip: Option<&ServedRecord>) {
	let clip_id = clip
		.map(|clip| clip.id)
		.or_else(|| linked(call, "clip"))
		.map(|id| id.to_string());
	let audio = string(call, "audio");
	let kept = clip_id.is_some();
	row.badge = Some(
		match (kept, audio.as_deref(), call.data.get("keep_audio")) {
			(true, ..) => "Recorded",
			(false, None, Some(serde_json::Value::Bool(true))) => "Saving…",
			_ => "Not recorded",
		}
		.to_owned(),
	);
	row.text = match clip {
		Some(clip) => {
			transcript(clip).or_else(|| {
				Some(match string(clip, "transcript_status").as_deref() {
					Some("pending") | None => "Transcribing on this computer…".to_owned(),
					Some("no speech found") => "No speech was heard.".to_owned(),
					Some(other) => format!("No transcript: {other}"),
				})
			})
		}
		None => {
			audio
				.as_deref()
				.and_then(|audio| audio.strip_prefix("not kept: "))
				.map(|why| words::snippet(why, TEXT).unwrap_or_else(|| why.to_owned()))
		}
	};
	row.play.clone_from(&clip.map(|clip| clip.id.to_string()));
	if let Some(clip_id) = clip_id
		&& !row.ids.contains(&clip_id)
	{
		row.ids.push(clip_id);
	}
}

/// A record id kept in another record's data. The data holds it as JSON,
/// which is not how ids display, so it is parsed to compare.
fn linked(record: &ServedRecord, key: &str) -> Option<RecordId> {
	string(record, key).and_then(|id| id.parse().ok())
}

/// A clip's transcript without the title it starts with.
fn transcript(clip: &ServedRecord) -> Option<String> {
	let text = clip.text.as_deref()?;
	let rest = match string(clip, "title") {
		Some(title) => text.strip_prefix(title.as_str()).unwrap_or(text),
		None => text,
	}
	.trim();
	(!rest.is_empty())
		.then(|| words::snippet(rest, TEXT))
		.flatten()
}

fn duration(start: Timestamp, end: Option<Timestamp>) -> Option<String> {
	let end = end?;
	(end > start).then(|| words::duration(end.duration_since(start)))
}

fn hour(at: Timestamp, tz: &TimeZone) -> u8 {
	u8::try_from(at.to_zoned(tz.clone()).hour()).unwrap_or(0)
}

fn row(
	record: &ServedRecord,
	kind: HistoryKind,
	devices: &[HistoryDevice],
	tz: &TimeZone,
) -> HistoryRow {
	HistoryRow {
		ids: vec![record.id.to_string()],
		kind,
		title: title(record, kind),
		time: words::clock(record.start, tz),
		duration: duration(record.start, record.end),
		text: text(record, kind),
		source: source(record, devices),
		hour: hour(record.start, tz),
		play: (kind == HistoryKind::Moment && record.media.is_some())
			.then(|| record.id.to_string()),
		badge: None,
	}
}

/// A run of screenshots of one app.
struct Fold {
	app: String,
	device: DeviceId,
	ids: Vec<String>,
	earliest: Timestamp,
	latest: Timestamp,
	/// The newest frame's text, which shows what the run ended on.
	text: Option<String>,
	first: ServedRecord,
}

impl Fold {
	fn new(record: &ServedRecord, app: String) -> Self {
		Self {
			app,
			device: record.device,
			ids: vec![record.id.to_string()],
			earliest: record.start,
			latest: record.end.unwrap_or(record.start),
			text: text(record, HistoryKind::Screen),
			first: record.clone(),
		}
	}

	fn add(&mut self, record: &ServedRecord) {
		self.ids.push(record.id.to_string());
		self.earliest = self.earliest.min(record.start);
		if self.text.is_none() {
			self.text = text(record, HistoryKind::Screen);
		}
	}

	fn row(self, devices: &[HistoryDevice], tz: &TimeZone) -> HistoryRow {
		let count = self.ids.len();
		let title = if self.app.is_empty() {
			"Screen".to_owned()
		} else {
			self.app.clone()
		};
		let title = if count == 1 {
			title
		} else {
			format!("{title} · {count} screenshots")
		};
		let (from, to) = (
			words::clock(self.earliest, tz),
			words::clock(self.latest, tz),
		);
		HistoryRow {
			ids: self.ids,
			kind: HistoryKind::Screen,
			title,
			time: if count == 1 || from == to {
				from
			} else {
				format!("{from} – {to}")
			},
			duration: None,
			text: self.text,
			source: source(&self.first, devices),
			hour: hour(self.earliest, tz),
			play: None,
			badge: None,
		}
	}
}

/// What a delete came to: "Deleted 3 items" or "Nothing to delete".
pub fn deleted(records: usize, media: usize) -> String {
	match (records, media) {
		(0, _) => "Nothing was there to delete".to_owned(),
		(1, 0) => "Deleted 1 item".to_owned(),
		(n, 0) => format!("Deleted {n} items"),
		(1, 1) => "Deleted 1 item and its recording".to_owned(),
		(n, 1) => format!("Deleted {n} items and 1 file"),
		(n, m) => format!("Deleted {n} items and {m} files"),
	}
}

#[cfg(test)]
mod tests {
	use quant_core::RecordId;

	use super::*;

	fn mac() -> DeviceId {
		static MAC: std::sync::OnceLock<DeviceId> = std::sync::OnceLock::new();
		*MAC.get_or_init(DeviceId::new)
	}

	fn tz() -> TimeZone {
		TimeZone::get("Europe/London").unwrap()
	}

	fn at(text: &str) -> Timestamp {
		text.parse::<jiff::civil::DateTime>()
			.unwrap()
			.to_zoned(tz())
			.unwrap()
			.timestamp()
	}

	fn record(stream: &str, start: &str, app: Option<&str>, text: Option<&str>) -> ServedRecord {
		let mut data = serde_json::Map::new();
		if let Some(app) = app {
			data.insert("app".into(), app.into());
		}
		ServedRecord {
			id: RecordId::new(),
			stream: stream.parse().unwrap(),
			device: mac(),
			start: at(start),
			end: None,
			text: text.map(str::to_owned),
			snippet: None,
			data,
			media: None,
		}
	}

	fn history(records: Vec<ServedRecord>) -> History {
		History {
			from: at("2026-12-02T00:00"),
			to: at("2026-12-02T18:00"),
			records,
			truncated: false,
			counts: vec![quant_api::StreamTally {
				stream: "audio.buffer".into(),
				count: 60,
			}],
			buckets: vec![0; 18],
			devices: Vec::new(),
		}
	}

	#[test]
	fn ranges_follow_the_local_day_and_never_pass_now() {
		let now = at("2026-12-02T14:30");
		let (from, to) = range(Span::Day { day: 0, hour: None }, now, &tz()).unwrap();
		assert_eq!(from, at("2026-12-02T00:00"));
		assert_eq!(to, now);
		let (from, to) = range(
			Span::Day {
				day: 1,
				hour: Some(9),
			},
			now,
			&tz(),
		)
		.unwrap();
		assert_eq!((from, to), (at("2026-12-01T09:00"), at("2026-12-01T10:00")));
		assert!(
			range(
				Span::Day {
					day: 0,
					hour: Some(20)
				},
				now,
				&tz()
			)
			.is_none(),
			"an hour still to come has nothing to delete"
		);
		let (from, to) = range(Span::Recent { minutes: 15 }, now, &tz()).unwrap();
		assert_eq!((from, to), (at("2026-12-02T14:15"), now));
		assert_eq!(day_label(0, now, &tz()), "Today");
		assert_eq!(day_label(2, now, &tz()), "Monday 30 November");
	}

	#[test]
	fn consecutive_screenshots_of_one_app_fold_into_one_row() {
		let now = at("2026-12-02T18:00");
		let records = vec![
			record(
				"audio.transcript",
				"2026-12-02T14:40",
				None,
				Some("ship it on friday"),
			),
			record(
				"screen.frame",
				"2026-12-02T14:20",
				Some("Safari"),
				Some("Quarterly budget"),
			),
			record("screen.frame", "2026-12-02T14:12", Some("Safari"), None),
			record("screen.frame", "2026-12-02T14:02", Some("Safari"), None),
			record("screen.frame", "2026-12-02T13:00", Some("Safari"), None),
			record("screen.frame", "2026-12-02T12:59", Some("Zed"), None),
		];
		let view = view(HistoryQuery::default(), &history(records), now, &tz());
		let titles: Vec<_> = view.rows.iter().map(|r| r.title.as_str()).collect();
		assert_eq!(
			titles,
			["Speech", "Safari · 3 screenshots", "Safari", "Zed"]
		);
		let safari = &view.rows[1];
		assert_eq!(safari.ids.len(), 3);
		assert_eq!(safari.time, "14:02 – 14:20");
		assert_eq!(safari.text.as_deref(), Some("Quarterly budget"));
		assert_eq!(safari.hour, 14);
		assert_eq!(view.rows[0].text.as_deref(), Some("ship it on friday"));
		assert_eq!(view.total, 60);
		assert_eq!(view.day_label, "Today");
	}

	#[test]
	fn rows_name_calls_places_and_other_devices() {
		let now = at("2026-12-02T18:00");
		let mut call = record(
			"comms.call",
			"2026-12-02T10:00",
			Some("Zoom"),
			Some("hello"),
		);
		call.end = Some(at("2026-12-02T10:25"));
		let mut place = record("location.fix", "2026-12-02T09:00", None, None);
		place.data.insert("lat".into(), 51.5.into());
		place.data.insert("lon".into(), (-0.12).into());
		place.device = DeviceId::new();
		let mut page = history(vec![call, place.clone()]);
		page.devices.push(HistoryDevice {
			id: place.device,
			name: "Pixel".into(),
			platform: "android".into(),
		});
		let view = view(HistoryQuery::default(), &page, now, &tz());
		assert_eq!(view.rows[0].title, "Call on Zoom");
		assert_eq!(view.rows[0].duration.as_deref(), Some("25 min"));
		assert_eq!(view.rows[0].kind, HistoryKind::Call);
		assert_eq!(view.rows[0].source, None);
		assert_eq!(view.rows[1].title, "Location");
		assert_eq!(view.rows[1].text.as_deref(), Some("51.5000, -0.1200"));
		assert_eq!(view.rows[1].source.as_deref(), Some("Phone"));
	}

	#[test]
	fn a_call_and_its_kept_audio_are_one_row() {
		let now = at("2026-12-02T18:00");
		let mut call = record(
			"comms.call",
			"2026-12-02T10:00",
			Some("FaceTime"),
			Some("Call on FaceTime"),
		);
		call.end = Some(at("2026-12-02T10:30"));
		call.data.insert("keep_audio".into(), true.into());
		let mut clip = record(
			"audio.clip",
			"2026-12-02T09:59",
			None,
			Some("Call on FaceTime\n\nwe agreed to move the launch"),
		);
		clip.data.insert("title".into(), "Call on FaceTime".into());
		// As the daemon writes them: ids as JSON.
		clip.data
			.insert("call".into(), serde_json::to_value(call.id).unwrap());
		clip.media = Some(quant_core::MediaRef::of(b"call", "audio/mp4"));
		call.data
			.insert("clip".into(), serde_json::to_value(clip.id).unwrap());
		call.data.insert("audio".into(), "kept".into());
		let moment = record("audio.clip", "2026-12-02T09:00", None, Some("Idea"));
		let page = history(vec![call.clone(), clip.clone(), moment]);

		let everything = view(HistoryQuery::default(), &page, now, &tz());
		assert_eq!(everything.rows.len(), 2);
		let row = &everything.rows[0];
		assert_eq!(row.title, "Call on FaceTime");
		assert_eq!(row.text.as_deref(), Some("we agreed to move the launch"));
		assert_eq!(row.badge.as_deref(), Some("Recorded"));
		assert_eq!(row.play, Some(clip.id.to_string()));
		assert_eq!(row.ids, vec![call.id.to_string(), clip.id.to_string()]);

		// The Calls filter fetches clips to show transcripts, but lists calls.
		let calls = view(
			HistoryQuery {
				filter: HistoryFilter::Calls,
				..HistoryQuery::default()
			},
			&page,
			now,
			&tz(),
		);
		assert_eq!(calls.rows.len(), 1);

		// A call whose audio could not be kept says why.
		let mut missed = call.clone();
		missed.data.remove("clip");
		missed.data.insert(
			"audio".into(),
			"not kept: Rewind had no audio for this call".into(),
		);
		let alone = view(HistoryQuery::default(), &history(vec![missed]), now, &tz());
		assert_eq!(alone.rows[0].badge.as_deref(), Some("Not recorded"));
		assert_eq!(
			alone.rows[0].text.as_deref(),
			Some("Rewind had no audio for this call")
		);
		assert_eq!(alone.rows[0].play, None);
	}

	#[test]
	fn words_for_deleting() {
		assert_eq!(deleted(0, 0), "Nothing was there to delete");
		assert_eq!(deleted(1, 1), "Deleted 1 item and its recording");
		assert_eq!(deleted(12, 3), "Deleted 12 items and 3 files");
		assert_eq!(reading_title("health.heart_rate"), "Heart rate");
	}
}
