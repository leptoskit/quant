//! Reads a Screenpipe SQLite database and turns it into Quant records.
//!
//! Screenpipe's schema changes between versions, so tables and columns are
//! detected at runtime rather than assumed: the `frames` table is found by
//! name, its optional `browser_url` and `focused` columns are used only when
//! they exist, and its `timestamp` column is read as unix seconds, unix
//! milliseconds, or RFC 3339 text, whichever it holds. The database is opened
//! read-only (`?mode=ro`), and immutable when Screenpipe holds it locked.
//!
//! Frames with the same app and window become one `apps.focus` span; a gap
//! of more than twice the median frame interval — sampled from the first
//! few thousand frames, capped at 60 s — ends the span. Each frame's OCR text
//! becomes a `screen.frame` record, skipped when it repeats the previous
//! frame's text, and audio transcriptions become `audio.transcript`
//! records. Password managers and private browser windows are excluded the
//! same way native capture excludes them.

use std::path::Path;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use jiff::Timestamp;
use quant_core::DeviceId;
use quant_core::Record;
use quant_core::StreamId;
use rusqlite::Connection;
use rusqlite::OpenFlags;
use rusqlite::Row;
use rusqlite::types::Value as SqlValue;
use serde::Deserialize;
use serde::Serialize;
use tokio::sync::mpsc;

use crate::BATCH;
use crate::CHANNEL_CAPACITY;
use crate::ImportError;
use crate::ImportReport;
use crate::Importer;
use crate::Item;
use crate::clean;
use crate::derived_id_i64;
use crate::device_for;
use crate::exclusions;
use crate::hostname;
use crate::parse_text_ts;
use crate::state_file;
use crate::watermark;
use crate::watermark::Checkpoint;
use crate::watermark::CheckpointKey;

/// How many frame gaps the median interval is sampled from.
const MEDIAN_SAMPLE: usize = 4_096;

/// Frames per OCR `WHERE frame_id IN (…)` lookup, safely below SQLite's
/// bound-parameter ceiling.
const OCR_CHUNK: usize = 500;

static APPS_FOCUS: LazyLock<StreamId> =
	LazyLock::new(|| "apps.focus".parse().expect("a built-in stream id"));
static SCREEN_FRAME: LazyLock<StreamId> =
	LazyLock::new(|| "screen.frame".parse().expect("a built-in stream id"));
static AUDIO_TRANSCRIPT: LazyLock<StreamId> =
	LazyLock::new(|| "audio.transcript".parse().expect("a built-in stream id"));

/// Options for one Screenpipe import.
#[derive(Clone, Debug)]
pub struct ScreenpipeOptions {
	/// The Screenpipe database. Defaults to `~/.screenpipe/db.sqlite`.
	pub db: Option<PathBuf>,
	/// Import from this time (inclusive), ignoring the watermark.
	pub since: Option<Timestamp>,
	/// Import up to this time (inclusive).
	pub until: Option<Timestamp>,
	/// Keep polling for new data instead of importing once.
	pub follow: bool,
	/// How often `--follow` polls.
	pub every: Duration,
	/// Count and print what would be imported, without writing anything.
	pub dry_run: bool,
}

impl ScreenpipeOptions {
	/// Options with only the given window and mode set.
	pub fn new(since: Option<Timestamp>, until: Option<Timestamp>, follow: bool) -> Self {
		Self {
			db: None,
			since,
			until,
			follow,
			every: crate::DEFAULT_EVERY,
			dry_run: false,
		}
	}
}

/// The Screenpipe database's default location.
pub fn default_db() -> PathBuf {
	std::env::var_os("HOME").map_or_else(
		|| PathBuf::from(".screenpipe").join("db.sqlite"),
		|home| PathBuf::from(home).join(".screenpipe").join("db.sqlite"),
	)
}

/// A focus span in memory, with source references for saving and restoring it.
struct OpenSpan {
	app: String,
	window: String,
	first: FrameRef,
	last: FrameRef,
	url: Option<(FrameRef, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct FrameRef {
	id: i64,
	at: Timestamp,
}

#[derive(Serialize, Deserialize)]
struct SpanCheckpoint {
	first: FrameRef,
	last: FrameRef,
	url: Option<FrameRef>,
	tag: [u8; 32],
}

impl OpenSpan {
	fn tag(&self, key: &CheckpointKey) -> [u8; 32] {
		let url = self.url.as_ref().map_or("", |(_, url)| url.as_str());
		*key.tag(&["span", &self.app, &self.window, url]).as_bytes()
	}

	fn checkpoint(&self, key: &CheckpointKey) -> SpanCheckpoint {
		SpanCheckpoint {
			first: self.first,
			last: self.last,
			url: self.url.as_ref().map(|(frame, _)| *frame),
			tag: self.tag(key),
		}
	}
}

#[derive(Default, Serialize, Deserialize)]
struct ScreenpipeState {
	frames: Option<Timestamp>,
	audio: Option<Timestamp>,
	open: Option<SpanCheckpoint>,
	last_ocr: Option<[u8; 32]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyState {
	#[serde(default)]
	marks: std::collections::BTreeMap<String, Timestamp>,
	#[serde(default, rename = "follow")]
	_follow: bool,
	open: Option<LegacySpan>,
	last_text: Option<(String, String, String)>,
}

/// Used only to migrate and verify checkpoints from pre-v2 importers.
#[derive(Deserialize)]
struct LegacySpan {
	app: String,
	window: String,
	first_id: i64,
	start: Timestamp,
	last: Timestamp,
	url: Option<String>,
}

impl LegacyState {
	fn migrate(self, key: &CheckpointKey) -> (ScreenpipeState, Option<LegacySpan>) {
		let current = ScreenpipeState {
			frames: self.marks.get("frames").copied(),
			audio: self.marks.get("audio").copied(),
			open: None,
			last_ocr: self
				.last_text
				.map(|(app, window, text)| ocr_tag(key, &app, &window, &text)),
		};
		(current, self.open)
	}
}

/// Where a query starts.
#[derive(Clone, Copy, Debug)]
enum StartBound {
	/// At this time, inclusive.
	At(Timestamp),
	/// After this time, exclusive (the watermark).
	After(Timestamp),
	/// From the beginning.
	Unbounded,
}

impl StartBound {
	fn new(since: Option<Timestamp>, mark: Option<Timestamp>) -> Self {
		match since {
			Some(since) => Self::At(since),
			None => mark.map_or(Self::Unbounded, Self::After),
		}
	}
}

/// How a timestamp column stores times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TsKind {
	/// Unix seconds.
	Seconds,
	/// Unix milliseconds.
	Millis,
	/// RFC 3339 text.
	Text,
}

impl Importer {
	/// One Screenpipe pass: read what is new, ingest it, and advance the
	/// watermark unless this is a dry run.
	pub(crate) async fn screenpipe_once(
		&mut self,
		options: &ScreenpipeOptions,
	) -> Result<ImportReport, ImportError> {
		let db = options.db.clone().unwrap_or_else(default_db);
		if !db.exists() {
			return Err(ImportError::Other(
				"the Screenpipe database is missing".into(),
			));
		}
		let location = db.canonicalize().map_or_else(
			|_| format!("file:{}", db.display()),
			|path| format!("file:{}", path.display()),
		);
		let file = state_file(&self.state_dir, "screenpipe", &location, &self.vault_id);
		let key = CheckpointKey::new(self.client.identity().key(), &file);
		let (state, legacy_open) = match Checkpoint::<ScreenpipeState, LegacyState>::load(&file)? {
			Some(Checkpoint::Current(state)) => (state.v2, None),
			Some(Checkpoint::Legacy(old)) => old.migrate(&key),
			None => (ScreenpipeState::default(), None),
		};

		let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
		let source_options = options.clone();
		let reading = tokio::task::spawn_blocking(move || {
			produce(
				&db,
				&source_options,
				state,
				legacy_open.as_ref(),
				&key,
				&sender,
			)
		});
		let report = self.consume(receiver, options.dry_run).await?;
		let state = reading
			.await
			.map_err(|error| ImportError::Other(error.to_string()))??;

		if !options.dry_run {
			watermark::save(&file, &state)?;
		}
		Ok(report)
	}
}

/// Open the database read-only; immutable when Screenpipe holds it locked.
fn open_readonly(path: &Path) -> Result<Connection, ImportError> {
	if let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
		Ok(conn)
	} else {
		let escaped = path
			.display()
			.to_string()
			.replace('%', "%25")
			.replace('?', "%3f")
			.replace('#', "%23");
		Connection::open_with_flags(
			format!("file:{escaped}?immutable=1"),
			OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
		)
		.map_err(|_| ImportError::Other("could not open the Screenpipe database read-only".into()))
	}
}

/// The first of `candidates` the database has, matched ignoring case.
fn find_table(conn: &Connection, candidates: &[&str]) -> Option<String> {
	let names: Vec<String> = conn
		.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
		.ok()?
		.query_map([], |row| row.get::<_, String>(0))
		.ok()?
		.filter_map(Result::ok)
		.collect();
	candidates.iter().find_map(|candidate| {
		names
			.iter()
			.find(|name| name.eq_ignore_ascii_case(candidate))
			.cloned()
	})
}

/// A table's columns: `(name, declared type)`, lowercased.
fn table_info(conn: &Connection, table: &str) -> Vec<(String, String)> {
	let quoted = table.replace('"', "\"\"");
	let sql = format!("PRAGMA table_info(\"{quoted}\")");
	let Ok(mut statement) = conn.prepare(&sql) else {
		return Vec::new();
	};
	let rows = statement.query_map([], |row| {
		Ok((
			row.get::<_, String>(1)?.to_lowercase(),
			row.get::<_, String>(2)?.to_lowercase(),
		))
	});
	rows.map(|rows| rows.filter_map(Result::ok).collect())
		.unwrap_or_default()
}

/// How the `timestamp` column of `table` stores times, judged from its
/// declared type and one sampled value.
fn detect_ts_kind(conn: &Connection, table: &str, column: &str) -> TsKind {
	let declared = table_info(conn, table)
		.iter()
		.find(|(name, _)| name == column)
		.map(|(_, kind)| kind.clone())
		.unwrap_or_default();
	let quoted = table.replace('"', "\"\"");
	let sql = format!("SELECT \"{column}\" FROM \"{quoted}\" LIMIT 1");
	let sample: Option<SqlValue> = conn
		.query_row(sql.as_str(), [], |row| row.get(0))
		.ok()
		.flatten();
	let numeric = |value: f64| {
		if value.abs() > 1_000_000_000_000.0 {
			TsKind::Millis
		} else {
			TsKind::Seconds
		}
	};
	match sample {
		Some(SqlValue::Integer(n)) => numeric(n as f64),
		Some(SqlValue::Real(f)) => numeric(f),
		Some(SqlValue::Text(s)) => {
			match s.trim().parse::<i64>() {
				Ok(n) => numeric(n as f64),
				Err(_) => TsKind::Text,
			}
		}
		_ if declared.contains("int") => TsKind::Seconds,
		_ => TsKind::Text,
	}
}

/// The SQL value a timestamp becomes for a comparison in `kind`.
fn bound_value(kind: TsKind, at: Timestamp) -> SqlValue {
	match kind {
		TsKind::Seconds => SqlValue::Integer(at.as_second()),
		TsKind::Millis => SqlValue::Integer(at.as_millisecond()),
		TsKind::Text => SqlValue::Text(at.to_string()),
	}
}

/// Read a timestamp column's value as a Quant time.
fn parse_ts(value: SqlValue) -> Option<Timestamp> {
	// Screenpipe stores seconds, milliseconds, or text; a real column is
	// read with its fraction rounded to the nearest millisecond.
	#[allow(clippy::cast_possible_truncation)]
	let real_millis = |f: f64| -> i64 { (f * 1000.0).round() as i64 };
	let numeric = |millis: i64| {
		if millis > 1_000_000_000_000 {
			Timestamp::from_millisecond(millis).ok()
		} else {
			Timestamp::from_second(millis).ok()
		}
	};
	match value {
		SqlValue::Integer(n) => numeric(n),
		SqlValue::Real(f) => {
			if f.abs() > 1_000_000_000_000.0 {
				#[allow(clippy::cast_possible_truncation)]
				let whole = f as i64;
				numeric(whole)
			} else {
				numeric(real_millis(f))
			}
		}
		SqlValue::Text(text) => {
			text.trim()
				.parse::<i64>()
				.ok()
				.and_then(numeric)
				.or_else(|| parse_text_ts(&text))
		}
		_ => None,
	}
}

/// `timestamp <op> ?` clauses for a start and end bound.
fn where_clause(
	column: &str,
	start: StartBound,
	until: Option<Timestamp>,
	kind: TsKind,
	params: &mut Vec<SqlValue>,
) -> String {
	let mut parts: Vec<String> = Vec::new();
	match start {
		StartBound::At(from) => {
			parts.push(format!("\"{column}\" >= ?"));
			params.push(bound_value(kind, from));
		}
		StartBound::After(mark) => {
			parts.push(format!("\"{column}\" > ?"));
			params.push(bound_value(kind, mark));
		}
		StartBound::Unbounded => {}
	}
	if let Some(until) = until {
		parts.push(format!("\"{column}\" <= ?"));
		params.push(bound_value(kind, until));
	}
	if parts.is_empty() {
		String::new()
	} else {
		format!(" WHERE {}", parts.join(" AND "))
	}
}

/// Seconds between two times, as a float.
fn secs(from: Timestamp, to: Timestamp) -> f64 {
	(to.as_millisecond() - from.as_millisecond()) as f64 / 1000.0
}

/// One frame row.
struct Frame {
	id: i64,
	at: Timestamp,
	app: String,
	window: String,
	url: Option<String>,
}

impl Frame {
	fn reference(&self) -> FrameRef {
		FrameRef {
			id: self.id,
			at: self.at,
		}
	}
}

/// Shared frame decoding for streaming and point lookups.
struct FrameTable {
	select: String,
	url: bool,
	focused: bool,
}

impl FrameTable {
	fn decode(&self, row: &Row<'_>) -> Result<Option<Frame>, ImportError> {
		let id = row.get(0)?;
		let Some(at) = parse_ts(row.get(1)?) else {
			return Ok(None);
		};
		let app = row.get::<_, Option<String>>(2)?.unwrap_or_default();
		let window = row.get::<_, Option<String>>(3)?.unwrap_or_default();
		let url = if self.url {
			row.get::<_, Option<String>>(4)
				.unwrap_or_default()
				.filter(|url| !url.is_empty())
		} else {
			None
		};

		if self.focused {
			let focused = match row.get::<_, SqlValue>(4 + usize::from(self.url))? {
				SqlValue::Integer(n) => n != 0,
				SqlValue::Real(f) => f != 0.0,
				SqlValue::Text(text) => matches!(text.trim(), "1" | "t" | "true"),
				SqlValue::Null | SqlValue::Blob(_) => true,
			};
			if !focused {
				return Ok(None);
			}
		}

		Ok(Some(Frame {
			id,
			at,
			app,
			window,
			url,
		}))
	}

	fn lookup(&self, conn: &Connection, reference: FrameRef) -> Result<Frame, ImportError> {
		let mut statement = conn.prepare(&format!("{} WHERE \"id\" = ?", self.select))?;
		let mut rows = statement.query([reference.id])?;
		let frame = rows.next()?.ok_or_else(stale_span)?;
		let frame = self.decode(frame)?.ok_or_else(stale_span)?;

		if frame.at != reference.at || frame.app.is_empty() {
			return Err(stale_span());
		}

		Ok(frame)
	}
}

fn stale_span() -> ImportError {
	ImportError::Other(
		concat!(
			"the Screenpipe span no longer matches its checkpoint. ",
			"Restore the original source and importer identity or replay with --since"
		)
		.into(),
	)
}

impl SpanCheckpoint {
	fn restore(
		&self,
		conn: &Connection,
		table: &FrameTable,
		key: &CheckpointKey,
	) -> Result<OpenSpan, ImportError> {
		let first = table.lookup(conn, self.first)?;
		let last = table.lookup(conn, self.last)?;
		let url = self.url.map(|at| table.lookup(conn, at)).transpose()?;
		let same_window = |frame: &Frame| frame.app == first.app && frame.window == first.window;

		if !same_window(&last)
			|| (self.url != Some(self.last) && last.url.is_some())
			|| url
				.as_ref()
				.is_some_and(|frame| !same_window(frame) || frame.url.is_none())
		{
			return Err(stale_span());
		}

		let span = OpenSpan {
			app: first.app,
			window: first.window,
			first: self.first,
			last: self.last,
			url: url.and_then(|frame| {
				let reference = frame.reference();
				frame.url.map(|url| (reference, url))
			}),
		};

		if span.tag(key) != self.tag {
			return Err(stale_span());
		}

		Ok(span)
	}
}

impl LegacySpan {
	/// Old checkpoints kept only the starting frame ID. Recover the final
	/// frame and latest URL from the source once, during migration.
	fn restore(
		&self,
		conn: &Connection,
		table: &FrameTable,
		kind: TsKind,
	) -> Result<OpenSpan, ImportError> {
		let first = FrameRef {
			id: self.first_id,
			at: self.start,
		};
		let opening = table.lookup(conn, first)?;

		if opening.app != self.app || opening.window != self.window {
			return Err(stale_span());
		}

		let mut params = vec![
			SqlValue::Text(self.app.clone()),
			SqlValue::Text(self.window.clone()),
		];
		let mut sql = format!(
			"{} WHERE \"app_name\" = ? AND coalesce(\"window_name\", '') = ?",
			table.select
		);
		// Compare text timestamps after parsing to allow different UTC
		// spellings.
		if kind != TsKind::Text {
			sql.push_str(" AND \"timestamp\" <= ?");
			params.push(bound_value(kind, self.last));
		}
		sql.push_str(" ORDER BY \"timestamp\" DESC, \"id\" DESC");
		let mut statement = conn.prepare(&sql)?;
		let mut rows = statement.query(rusqlite::params_from_iter(&params))?;
		let mut last = None;
		let mut url = None;

		while let Some(row) = rows.next()? {
			let Some(frame) = table.decode(row)? else {
				continue;
			};
			if (frame.at, frame.id) < (self.start, self.first_id)
				|| frame.at > self.last
				|| frame.app != self.app
				|| frame.window != self.window
			{
				continue;
			}
			let reference = frame.reference();
			if frame.at == self.last {
				last.get_or_insert(reference);
			}
			if url.is_none()
				&& let Some(address) = frame.url
			{
				url = Some((reference, address));
			}
			if last.is_some() && (self.url.is_none() || url.is_some()) {
				break;
			}
		}

		if url.as_ref().map(|(_, url)| url) != self.url.as_ref() {
			return Err(stale_span());
		}

		Ok(OpenSpan {
			app: opening.app,
			window: opening.window,
			first,
			last: last.ok_or_else(stale_span)?,
			url,
		})
	}
}

/// Records gathered for one device until a batch is full.
struct Batch<'a> {
	sender: &'a mpsc::Sender<Item>,
	label: String,
	records: Vec<Record>,
}

impl Batch<'_> {
	fn push(&mut self, record: Record) -> Result<(), ImportError> {
		self.records.push(record);
		if self.records.len() >= BATCH {
			self.flush()?;
		}
		Ok(())
	}

	fn flush(&mut self) -> Result<(), ImportError> {
		if self.records.is_empty() {
			return Ok(());
		}
		let records = std::mem::replace(&mut self.records, Vec::with_capacity(BATCH));
		self.sender
			.blocking_send(Item {
				label: self.label.clone(),
				records,
			})
			.map_err(|_| ImportError::Other("the import was cancelled".into()))
	}
}

/// The record a closed focus span becomes. `end` is capped at the frame that
/// ended the span, so consecutive spans never overlap.
fn span_record(span: &OpenSpan, end: Timestamp, device: DeviceId) -> Option<Record> {
	if end <= span.first.at {
		return None;
	}
	let excluded = exclusions();
	let private =
		excluded.excludes_name(Some(&span.app)) || excluded.excludes_title(Some(&span.window));
	let mut record = Record {
		id: derived_id_i64(
			"screenpipe",
			"frame-span:",
			span.first.id,
			span.first.at,
			"apps.focus",
		),
		stream: APPS_FOCUS.clone(),
		device,
		start: span.first.at,
		end: Some(end),
		text: None,
		data: serde_json::Map::new(),
		media: None,
	};
	record.data.insert("app".into(), clean(&span.app).into());
	record.data.insert("source".into(), "screenpipe".into());
	if !private {
		if !span.window.is_empty() {
			record
				.data
				.insert("title".into(), clean(&span.window).into());
		}
		if let Some((_, url)) = &span.url {
			record.data.insert("url".into(), clean(url).into());
		}
	}
	Some(record)
}

/// The OCR text of one frame, as a `screen.frame` record. Frames whose app
/// or window is excluded are skipped entirely, the way native capture skips
/// the frame itself.
fn ocr_record(frame: &Frame, text: &str, device: DeviceId) -> Option<Record> {
	if text.trim().is_empty() {
		return None;
	}
	let excluded = exclusions();
	if excluded.excludes_name(Some(&frame.app)) || excluded.excludes_title(Some(&frame.window)) {
		return None;
	}
	let mut record = Record {
		id: derived_id_i64(
			"screenpipe",
			"frame-text:",
			frame.id,
			frame.at,
			"screen.frame",
		),
		stream: SCREEN_FRAME.clone(),
		device,
		start: frame.at,
		end: None,
		text: Some(clean(text)),
		data: serde_json::Map::new(),
		media: None,
	};
	record.data.insert("source".into(), "screenpipe".into());
	if !frame.app.is_empty() {
		record.data.insert("app".into(), clean(&frame.app).into());
	}
	if !frame.window.is_empty() {
		record
			.data
			.insert("title".into(), clean(&frame.window).into());
	}
	if let Some(url) = frame.url.as_deref().filter(|url| !url.is_empty()) {
		record.data.insert("url".into(), clean(url).into());
	}
	Some(record)
}

/// One audio transcription row, as an `audio.transcript` record.
fn audio_record(
	id: i64,
	at: Timestamp,
	transcription: &str,
	device_name: Option<&str>,
	input: Option<bool>,
	speaker: Option<i64>,
	device: DeviceId,
) -> Option<Record> {
	if transcription.trim().is_empty() {
		return None;
	}
	let mut record = Record {
		id: derived_id_i64("screenpipe", "audio:", id, at, "audio.transcript"),
		stream: AUDIO_TRANSCRIPT.clone(),
		device,
		start: at,
		end: None,
		text: Some(clean(transcription)),
		data: serde_json::Map::new(),
		media: None,
	};
	record.data.insert("source".into(), "screenpipe".into());
	if let Some(name) = device_name.filter(|name| !name.is_empty()) {
		record.data.insert("device".into(), clean(name).into());
	}
	if let Some(input) = input {
		record.data.insert(
			"direction".into(),
			if input { "input" } else { "output" }.into(),
		);
	}
	if let Some(speaker) = speaker {
		record.data.insert("speaker".into(), speaker.into());
	}
	Some(record)
}

/// Read one pass of Screenpipe history and send the records it maps to.
///
/// Frames stream out of the database row by row; only one span, one OCR
/// chunk, and one batch of records are held at a time. Returns the marks
/// and span state the caller should keep.
fn produce(
	db: &Path,
	options: &ScreenpipeOptions,
	mut state: ScreenpipeState,
	legacy_open: Option<&LegacySpan>,
	key: &CheckpointKey,
	sender: &mpsc::Sender<Item>,
) -> Result<ScreenpipeState, ImportError> {
	let connection = open_readonly(db)?;
	// The saved references and incoming rows must come from one source
	// snapshot.
	let conn = connection.unchecked_transaction()?;
	let frames = find_table(&conn, &["frames"])
		.ok_or_else(|| ImportError::Other("the Screenpipe database has no frames table".into()))?;
	let ocr = find_table(&conn, &["ocr_text", "ocr_texts"]);
	let audio = find_table(
		&conn,
		&[
			"audio_transcriptions",
			"audio_transcription",
			"audio_transcripts",
		],
	);

	let frames_info = table_info(&conn, &frames);
	let frames_has = |name: &str| frames_info.iter().any(|(column, _)| column == name);
	let ts_column = "timestamp";
	let app_column = "app_name";
	let window_column = "window_name";
	for column in [ts_column, app_column, window_column] {
		if !frames_has(column) {
			return Err(ImportError::Other(format!(
				"the frames table has no {column} column"
			)));
		}
	}
	let url_column = frames_has("browser_url");
	let focused_column = frames_has("focused");
	let frames_ts = detect_ts_kind(&conn, &frames, ts_column);
	let mut columns = ["id", ts_column, app_column, window_column]
		.iter()
		.map(|column| format!("\"{column}\""))
		.collect::<Vec<_>>();
	if url_column {
		columns.push("\"browser_url\"".into());
	}
	if focused_column {
		columns.push("\"focused\"".into());
	}
	let table = FrameTable {
		select: format!("SELECT {} FROM \"{frames}\"", columns.join(", ")),
		url: url_column,
		focused: focused_column,
	};
	let frames_start = StartBound::new(options.since, state.frames);
	let audio_start = StartBound::new(options.since, state.audio);
	let until = options.until;

	// A plain re-run picks up the open span left by a stopped follow run.
	// An explicit replay starts without either pending state or OCR dedup.
	let (mut open, mut last_ocr) = if options.since.is_some() {
		(None, None)
	} else {
		let open = match (state.open.as_ref(), legacy_open) {
			(Some(span), _) => Some(span.restore(&conn, &table, key)?),
			(_, Some(span)) => Some(span.restore(&conn, &table, frames_ts)?),
			(None, None) => None,
		};
		(open, state.last_ocr)
	};

	let label = hostname();
	let device = device_for("screenpipe", &label);
	let mut batch = Batch {
		sender,
		label,
		records: Vec::with_capacity(BATCH),
	};

	// The median frame interval, sampled from the start of the window: the
	// span gap threshold and the span tail both follow the source's rhythm.
	let mut params = Vec::new();
	let frames_where = where_clause(ts_column, frames_start, until, frames_ts, &mut params);
	let sample_sql = format!(
		"SELECT \"{ts_column}\" FROM \"{frames}\"{frames_where} ORDER BY \"{ts_column}\", \"id\" \
		 LIMIT {}",
		MEDIAN_SAMPLE + 1
	);
	let mut gaps: Vec<f64> = Vec::with_capacity(MEDIAN_SAMPLE);
	{
		let mut statement = conn.prepare(&sample_sql)?;
		let mut rows = statement.query(rusqlite::params_from_iter(params.iter()))?;
		let mut previous: Option<Timestamp> = None;
		while let Some(row) = rows.next()? {
			let Some(at) = parse_ts(row.get::<_, SqlValue>(0)?) else {
				continue;
			};
			if let Some(previous) = previous {
				let gap = secs(previous, at);
				if gap > 0.0 {
					gaps.push(gap);
				}
			}
			previous = Some(at);
			if gaps.len() >= MEDIAN_SAMPLE {
				break;
			}
		}
	}
	gaps.sort_unstable_by(f64::total_cmp);
	let median = if gaps.is_empty() {
		1.0
	} else if gaps.len() % 2 == 1 {
		gaps[gaps.len() / 2]
	} else {
		f64::midpoint(gaps[gaps.len() / 2 - 1], gaps[gaps.len() / 2])
	};
	// A gap of more than twice the median interval ends a span, capped at a
	// minute; the floor keeps sparse clocks from shredding every frame into
	// its own span.
	let threshold = (2.0 * median).clamp(2.0, 60.0);
	let tail = span_tail(median);

	// Frames, in order, merged into spans.
	let frames_sql = format!(
		"{}{frames_where} ORDER BY \"{ts_column}\", \"id\"",
		table.select
	);
	let mut frames_mark: Option<Timestamp> = None;
	{
		let mut statement = conn.prepare(&frames_sql)?;
		let mut rows = statement.query(rusqlite::params_from_iter(params.iter()))?;
		let mut ocr_chunk: Vec<Frame> = if ocr.is_some() {
			Vec::with_capacity(OCR_CHUNK)
		} else {
			Vec::new()
		};
		while let Some(row) = rows.next()? {
			let Some(frame) = table.decode(row)? else {
				continue;
			};
			let at = frame.at;
			frames_mark = Some(frames_mark.map_or(at, |mark| mark.max(at)));

			// The span machine: same app and window extends the span; a gap
			// beyond the threshold or a change closes it.
			if !frame.app.is_empty() {
				let reference = frame.reference();
				let extends = open.as_ref().is_some_and(|span| {
					span.app == frame.app
						&& span.window == frame.window
						&& secs(span.last.at, at) <= threshold
				});
				if extends {
					let span = open.as_mut().expect("checked above");
					span.last = reference;
					if let Some(url) = &frame.url {
						span.url = Some((reference, url.clone()));
					}
				} else {
					if let Some(span) = open.take() {
						let last = span.last.at;
						let end = at.min(last.checked_add(tail).unwrap_or(last));
						if let Some(record) = span_record(&span, end, device) {
							batch.push(record)?;
						}
					}
					open = Some(OpenSpan {
						app: frame.app.clone(),
						window: frame.window.clone(),
						first: reference,
						last: reference,
						url: frame.url.as_ref().map(|url| (reference, url.clone())),
					});
				}
			}

			// OCR text, buffered a chunk at a time and joined per frame.
			if let Some(ocr) = ocr.as_deref() {
				ocr_chunk.push(frame);
				if ocr_chunk.len() >= OCR_CHUNK {
					emit_ocr(
						&conn,
						ocr,
						&mut ocr_chunk,
						&mut last_ocr,
						key,
						&mut batch,
						device,
					)?;
				}
			}
		}
		if let Some(ocr) = ocr.as_deref() {
			emit_ocr(
				&conn,
				ocr,
				&mut ocr_chunk,
				&mut last_ocr,
				key,
				&mut batch,
				device,
			)?;
		}
	}

	if !options.follow
		&& let Some(span) = open.take()
	{
		let last = span.last.at;
		let end = last.checked_add(tail).unwrap_or(last);
		if let Some(record) = span_record(&span, end, device) {
			batch.push(record)?;
		}
	}
	batch.flush()?;

	// Audio transcriptions, streamed like frames.
	let mut audio_mark: Option<Timestamp> = None;
	if let Some(audio_table) = audio.as_deref() {
		let audio_info = table_info(&conn, audio_table);
		let audio_has = |name: &str| audio_info.iter().any(|(column, _)| column == name);
		let text_column = if audio_has("transcription") {
			Some("transcription")
		} else if audio_has("text") {
			Some("text")
		} else {
			None
		};
		if let Some(text_column) = text_column {
			let has_id = audio_has("id");
			let has_device = audio_has("device");
			let has_input = audio_has("is_input_device");
			let has_speaker = audio_has("speaker_id");
			let audio_ts = detect_ts_kind(&conn, audio_table, ts_column);
			let mut params = Vec::new();
			let audio_where = where_clause(ts_column, audio_start, until, audio_ts, &mut params);
			let mut columns: Vec<&str> = Vec::with_capacity(6);
			if has_id {
				columns.push("id");
			}
			columns.push(ts_column);
			columns.push(text_column);
			if has_device {
				columns.push("device");
			}
			if has_input {
				columns.push("is_input_device");
			}
			if has_speaker {
				columns.push("speaker_id");
			}
			let audio_sql = format!(
				"SELECT {} FROM \"{audio_table}\"{audio_where} ORDER BY \"{ts_column}\"",
				columns
					.iter()
					.map(|column| format!("\"{column}\""))
					.collect::<Vec<_>>()
					.join(", ")
			);
			let mut statement = conn.prepare(&audio_sql)?;
			let mut rows = statement.query(rusqlite::params_from_iter(params.iter()))?;
			while let Some(row) = rows.next()? {
				let mut column = 0;
				let id = if has_id {
					let id = row.get::<_, Option<i64>>(0)?.unwrap_or_default();
					column += 1;
					id
				} else {
					0
				};
				let Some(at) = parse_ts(row.get::<_, SqlValue>(column)?) else {
					continue;
				};
				column += 1;
				let transcription: String =
					row.get::<_, Option<String>>(column)?.unwrap_or_default();
				let device_name = if has_device {
					column += 1;
					row.get::<_, Option<String>>(column).unwrap_or_default()
				} else {
					None
				};
				let input = if has_input {
					column += 1;
					match row.get::<_, SqlValue>(column)? {
						SqlValue::Integer(n) => Some(n != 0),
						SqlValue::Real(f) => Some(f != 0.0),
						SqlValue::Text(text) => Some(matches!(text.trim(), "1" | "t" | "true")),
						_ => None,
					}
				} else {
					None
				};
				let speaker = if has_speaker {
					column += 1;
					row.get::<_, Option<i64>>(column).unwrap_or_default()
				} else {
					None
				};
				if let Some(record) = audio_record(
					id,
					at,
					&transcription,
					device_name.as_deref(),
					input,
					speaker,
					device,
				) {
					batch.push(record)?;
				}
				audio_mark = Some(audio_mark.map_or(at, |mark| mark.max(at)));
			}
		}
	}
	batch.flush()?;

	// A bounded replay behind the saved mark must not replace its context
	// with an earlier span or OCR frame.
	if options.since.is_none() || options.until.is_none() || frames_mark >= state.frames {
		state.open = open.as_ref().map(|span| span.checkpoint(key));
		state.last_ocr = last_ocr;
	} else if let Some(span) = legacy_open {
		state.open = Some(span.restore(&conn, &table, frames_ts)?.checkpoint(key));
	}
	state.frames = state.frames.max(frames_mark);
	state.audio = state.audio.max(audio_mark);
	Ok(state)
}

/// How long a closed span runs past its last frame.
fn span_tail(median: f64) -> jiff::SignedDuration {
	jiff::SignedDuration::from_secs_f64(median)
}

/// Look up the OCR text of a chunk of frames and emit one record per frame,
/// skipping frames whose text repeats the previous frame's.
fn emit_ocr(
	conn: &Connection,
	ocr: &str,
	chunk: &mut Vec<Frame>,
	last_ocr: &mut Option<[u8; 32]>,
	key: &CheckpointKey,
	batch: &mut Batch<'_>,
	device: DeviceId,
) -> Result<(), ImportError> {
	if chunk.is_empty() {
		return Ok(());
	}
	let ids = chunk.iter().map(|frame| SqlValue::Integer(frame.id));
	let mut sql = String::with_capacity(64 + ocr.len() + chunk.len() * 3);
	sql.push_str("SELECT \"frame_id\", \"text\" FROM \"");
	sql.push_str(ocr);
	sql.push_str("\" WHERE \"frame_id\" IN (");
	for i in 0..chunk.len() {
		if i > 0 {
			sql.push_str(", ");
		}
		sql.push('?');
	}
	sql.push(')');
	let mut texts: std::collections::HashMap<i64, String> =
		std::collections::HashMap::with_capacity(chunk.len());
	{
		let mut statement = conn.prepare_cached(&sql)?;
		let mut rows = statement.query(rusqlite::params_from_iter(ids))?;
		while let Some(row) = rows.next()? {
			let frame_id: i64 = row.get::<_, Option<i64>>(0)?.unwrap_or_default();
			let text: String = row.get::<_, Option<String>>(1)?.unwrap_or_default();
			texts
				.entry(frame_id)
				.and_modify(|existing| {
					existing.push('\n');
					existing.push_str(&text);
				})
				.or_insert(text);
		}
	}
	for frame in chunk.drain(..) {
		let text = texts.remove(&frame.id).unwrap_or_default();
		let tag = ocr_tag(key, &frame.app, &frame.window, &text);
		if *last_ocr != Some(tag)
			&& let Some(record) = ocr_record(&frame, &text, device)
		{
			batch.push(record)?;
		}
		*last_ocr = Some(tag);
	}
	Ok(())
}

fn ocr_tag(key: &CheckpointKey, app: &str, window: &str, text: &str) -> [u8; 32] {
	*key.tag(&["ocr", app, window, text]).as_bytes()
}
