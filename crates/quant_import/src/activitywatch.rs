//! Reads `ActivityWatch` history and turns it into Quant records.
//!
//! History comes either from the aw-server REST API (`GET /api/0/buckets`,
//! then each bucket's `/events`) or from an exported JSON file for offline
//! import. Buckets are classified by type: `aw-watcher-window` events
//! (`data.app`, `data.title`) become `apps.focus` spans, `aw-watcher-afk`
//! events become `device.state` idle and active spans, and `aw-watcher-web`
//! events become `apps.focus` spans carrying the page URL — the closest
//! existing stream, since native focus spans have no URL of their own.
//! Events from another host keep that hostname as their device label.
//!
//! When a host also has a web watcher, the window watcher's events for that
//! browser are skipped, so browser focus time is not counted twice.

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;

use http_body_util::BodyExt;
use http_body_util::Full;
use hyper::Method;
use hyper::Request;
use hyper_util::rt::TokioIo;
use jiff::Timestamp;
use quant_core::DeviceId;
use quant_core::Record;
use quant_core::StreamId;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::BATCH;
use crate::CHANNEL_CAPACITY;
use crate::ImportError;
use crate::ImportReport;
use crate::Importer;
use crate::Item;
use crate::clean;
use crate::derived_id;
use crate::device_for;
use crate::exclusions;
use crate::parse_text_ts;
use crate::state_file;
use crate::watermark;
use crate::watermark::Checkpoint;
use crate::watermark::CheckpointKey;

/// Events per REST page.
const PAGE: usize = 1_000;

/// The aw-server REST API's default location.
pub const DEFAULT_URL: &str = "http://localhost:5600";

static APPS_FOCUS: LazyLock<StreamId> =
	LazyLock::new(|| "apps.focus".parse().expect("a built-in stream id"));
static DEVICE_STATE: LazyLock<StreamId> =
	LazyLock::new(|| "device.state".parse().expect("a built-in stream id"));

/// Options for one `ActivityWatch` import.
#[derive(Clone, Debug)]
pub struct ActivityWatchOptions {
	/// The aw-server REST API. Defaults to `http://localhost:5600`.
	pub url: Option<String>,
	/// An exported JSON file, imported offline instead of over REST.
	pub file: Option<PathBuf>,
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

impl ActivityWatchOptions {
	/// Options reading from `url` or, when `file` is set, from an export.
	pub fn new(url: Option<String>, file: Option<PathBuf>) -> Self {
		Self {
			url,
			file,
			since: None,
			until: None,
			follow: false,
			every: crate::DEFAULT_EVERY,
			dry_run: false,
		}
	}
}

/// Which watcher a bucket belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BucketKind {
	/// `aw-watcher-window`: the focused app and window.
	Window,
	/// `aw-watcher-afk`: whether anyone was at the machine.
	Afk,
	/// `aw-watcher-web`: the focused browser tab.
	Web,
}

/// One `ActivityWatch` bucket worth importing.
struct Bucket {
	id: String,
	kind: BucketKind,
	/// The host the watcher ran on.
	hostname: String,
	/// For web buckets, the browser the id names (`chrome`, `firefox`, …).
	browser: Option<String>,
}

/// One `ActivityWatch` event.
struct AwEvent {
	id: Option<i64>,
	at: Timestamp,
	/// Seconds, often fractional.
	duration: f64,
	data: Map<String, Value>,
}

impl AwEvent {
	/// When the event ended.
	fn end(&self) -> Timestamp {
		self.at
			.checked_add(jiff::SignedDuration::from_secs_f64(self.duration.max(0.0)))
			.unwrap_or(self.at)
	}
}

#[derive(Default, Serialize, Deserialize)]
struct ActivityWatchState {
	/// Keyed bucket identifiers, whose source names often contain hostnames.
	buckets: BTreeMap<String, Timestamp>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyState {
	#[serde(default)]
	marks: BTreeMap<String, Timestamp>,
	#[serde(default, rename = "follow")]
	_follow: bool,
}

impl ActivityWatchState {
	fn migrate(old: LegacyState, key: &CheckpointKey) -> Self {
		Self {
			buckets: old
				.marks
				.into_iter()
				.filter_map(|(name, at)| {
					let id = name.strip_prefix("bucket:")?;
					Some((bucket_key(key, id), at))
				})
				.collect(),
		}
	}

	fn advance(&mut self, bucket: String, at: Timestamp) {
		let mark = self.buckets.entry(bucket).or_insert(at);
		*mark = (*mark).max(at);
	}
}

fn bucket_key(key: &CheckpointKey, id: &str) -> String {
	key.tag(&["bucket", id]).to_hex().to_string()
}

impl Importer {
	/// One `ActivityWatch` pass: read what is new, ingest it, and advance the
	/// watermark unless this is a dry run.
	pub(crate) async fn activitywatch_once(
		&mut self,
		options: &ActivityWatchOptions,
	) -> Result<ImportReport, ImportError> {
		let file = options.file.clone();
		let url = options
			.url
			.clone()
			.unwrap_or_else(|| DEFAULT_URL.to_owned());
		let location = match &file {
			Some(path) => {
				path.canonicalize().map_or_else(
					|_| format!("file:{}", path.display()),
					|path| format!("file:{}", path.display()),
				)
			}
			None => format!("url:{url}"),
		};
		let state_path = state_file(&self.state_dir, "activitywatch", &location, &self.vault_id);
		let key = CheckpointKey::new(self.client.identity().key(), &state_path);
		let state = Checkpoint::<ActivityWatchState, LegacyState>::load(&state_path)?
			.map(|state| state.migrate(|old| ActivityWatchState::migrate(old, &key)))
			.unwrap_or_default();

		let (sender, receiver) = mpsc::channel(CHANNEL_CAPACITY);
		let since = options.since;
		let until = options.until;
		let source = match &file {
			Some(path) => Source::File(path.clone()),
			None => Source::Rest(url),
		};
		let reading = tokio::spawn(produce(source, since, until, state, key, sender));
		let report = self.consume(receiver, options.dry_run).await?;
		let state = reading
			.await
			.map_err(|error| ImportError::Other(error.to_string()))??;

		if !options.dry_run {
			watermark::save(&state_path, &state)?;
		}
		Ok(report)
	}
}

/// Where `ActivityWatch` history comes from.
enum Source {
	/// The aw-server REST API.
	Rest(String),
	/// An exported JSON file.
	File(PathBuf),
}

/// Reusable plain-HTTP/1.1 client for a local aw-server, keeping one TCP
/// connection open across bucket listing and paginated event fetches.
struct AwClient {
	host: String,
	port: u16,
	authority: String,
	base_path: String,
	sender: Option<hyper::client::conn::http1::SendRequest<Full<bytes::Bytes>>>,
}

impl AwClient {
	fn new(base: &str) -> Result<Self, ImportError> {
		let uri: hyper::Uri = base
			.parse()
			.map_err(|_| ImportError::Other("invalid ActivityWatch URL".into()))?;
		if uri.scheme_str() != Some("http") {
			return Err(ImportError::Other(
				"the ActivityWatch URL must be plain http on this machine".into(),
			));
		}
		let host = uri
			.host()
			.ok_or_else(|| ImportError::Other("the ActivityWatch URL names no host".into()))?
			.to_owned();
		let port = uri.port_u16().unwrap_or(80);
		let authority = uri.authority().map(ToString::to_string).unwrap_or_default();
		let base_path = uri.path().trim_end_matches('/').to_owned();
		Ok(Self {
			host,
			port,
			authority,
			base_path,
			sender: None,
		})
	}

	async fn connect(&mut self) -> Result<(), ImportError> {
		let tcp = tokio::net::TcpStream::connect((self.host.as_str(), self.port))
			.await
			.map_err(|error| ImportError::Other(format!("cannot reach ActivityWatch: {error}")))?;
		let _ = tcp.set_nodelay(true);
		let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
			.await
			.map_err(|error| ImportError::Other(format!("http: {error}")))?;
		tokio::spawn(async move {
			let _ = connection.await;
		});
		self.sender = Some(sender);
		Ok(())
	}

	async fn send_once(
		&mut self,
		path_and_query: &str,
	) -> Result<hyper::Response<hyper::body::Incoming>, ImportError> {
		if self
			.sender
			.as_ref()
			.is_none_or(hyper::client::conn::http1::SendRequest::is_closed)
		{
			self.connect().await?;
		}
		let full_path = format!("{}{path_and_query}", self.base_path);
		let request = Request::builder()
			.method(Method::GET)
			.uri(&full_path)
			.header("host", &self.authority)
			.header("connection", "keep-alive")
			.body(Full::new(bytes::Bytes::new()))
			.map_err(|error| ImportError::Other(format!("http: {error}")))?;
		let sender = self.sender.as_mut().expect("connected above");
		sender
			.send_request(request)
			.await
			.map_err(|error| ImportError::Other(format!("http: {error}")))
	}

	async fn get_json(&mut self, path_and_query: &str) -> Result<Value, ImportError> {
		let reused = self.sender.is_some();
		let response = match self.send_once(path_and_query).await {
			Ok(response) => response,
			Err(_) if reused => {
				self.sender = None;
				self.send_once(path_and_query).await?
			}
			Err(error) => return Err(error),
		};
		let status = response.status();

		if !status.is_success() {
			return Err(ImportError::Other(format!(
				"ActivityWatch answered {status}"
			)));
		}

		let body = response
			.into_body()
			.collect()
			.await
			.map_err(|error| ImportError::Other(format!("http: {error}")))?
			.to_bytes();
		decode_source_json(&body)
	}
}

/// Invalid source data can end up in CLI errors, so report its location only.
fn decode_source_json(bytes: &[u8]) -> Result<Value, ImportError> {
	serde_json::from_slice(bytes).map_err(|error| {
		ImportError::Other(format!(
			"invalid ActivityWatch JSON at line {}, column {}",
			error.line(),
			error.column()
		))
	})
}

/// Read every relevant bucket's new events and send the records they map
/// to. Returns the newest event time per bucket, for the watermark.
async fn produce(
	source: Source,
	since: Option<Timestamp>,
	until: Option<Timestamp>,
	mut state: ActivityWatchState,
	key: CheckpointKey,
	sender: mpsc::Sender<Item>,
) -> Result<ActivityWatchState, ImportError> {
	let mark_for = |bucket: &Bucket| {
		if since.is_some() {
			return None;
		}
		state.buckets.get(&bucket_key(&key, &bucket.id)).copied()
	};
	let buckets: Vec<(Bucket, Vec<AwEvent>)> = match &source {
		Source::File(path) => buckets_from_file(path).await?,
		Source::Rest(base) => {
			let mut client = AwClient::new(base)?;
			let mut pairs = Vec::new();
			for bucket in buckets_from_rest(&mut client).await? {
				// An explicit --since reprocesses from there, so it ignores
				// the watermark; without one, the watermark is the start.
				let mark = mark_for(&bucket);
				let events = fetch_events(&mut client, &bucket.id, since.or(mark), until).await?;
				pairs.push((bucket, events));
			}
			pairs
		}
	};
	// The window is applied to REST answers too, in case a server ignores a
	// bound, and to file exports, which carry everything.
	let windowed: Vec<(Bucket, Vec<AwEvent>)> = buckets
		.into_iter()
		.map(|(bucket, events)| {
			let mark = mark_for(&bucket);
			let events = events
				.into_iter()
				.filter(|event| {
					since.is_none_or(|since| event.at >= since)
						&& mark.is_none_or(|mark| event.at > mark)
						&& until.is_none_or(|until| event.at <= until)
				})
				.collect();
			(bucket, events)
		})
		.collect();

	// A web watcher covers its browser's focus time in finer detail, so the
	// window watcher's events for that browser are skipped.
	let mut browsers: BTreeMap<String, HashSet<String>> = BTreeMap::new();
	for (bucket, _) in &windowed {
		if bucket.kind == BucketKind::Web
			&& let Some(browser) = bucket.browser.as_deref()
		{
			browsers
				.entry(bucket.hostname.clone())
				.or_default()
				.insert(browser.to_lowercase());
		}
	}

	for (bucket, events) in &windowed {
		let records = match bucket.kind {
			BucketKind::Window => window_records(bucket, events, &browsers),
			BucketKind::Afk => afk_records(bucket, events),
			BucketKind::Web => web_records(bucket, events),
		};
		let mut iter = records.into_iter();
		loop {
			let chunk: Vec<Record> = iter.by_ref().take(BATCH).collect();
			if chunk.is_empty() {
				break;
			}
			sender
				.send(Item {
					label: bucket.hostname.clone(),
					records: chunk,
				})
				.await
				.map_err(|_| ImportError::Other("the import was cancelled".into()))?;
		}
		if let Some(last) = events.iter().map(|event| event.at).max() {
			state.advance(bucket_key(&key, &bucket.id), last);
		}
	}
	Ok(state)
}

/// Percent-encode a path segment or query value.
fn escape(part: &str) -> String {
	let mut out = String::with_capacity(part.len());
	for byte in part.bytes() {
		if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
			out.push(byte as char);
		} else {
			let _ = std::fmt::Write::write_fmt(&mut out, format_args!("%{byte:02X}"));
		}
	}
	out
}

/// Classify a single bucket object.
fn classify_one(bucket: &Value) -> Option<Bucket> {
	let id = bucket.get("id")?.as_str()?;
	let watcher = bucket
		.get("type")
		.and_then(Value::as_str)
		.unwrap_or_default();
	let kind = match watcher {
		"currentwindow" => Some(BucketKind::Window),
		"afkstatus" => Some(BucketKind::Afk),
		"web.tab.current" => Some(BucketKind::Web),
		_ => {
			if id.starts_with("aw-watcher-window") {
				Some(BucketKind::Window)
			} else if id.starts_with("aw-watcher-afk") {
				Some(BucketKind::Afk)
			} else if id.starts_with("aw-watcher-web") {
				Some(BucketKind::Web)
			} else {
				None
			}
		}
	}?;
	let hostname = bucket
		.get("hostname")
		.and_then(Value::as_str)
		.or_else(|| bucket.get("host").and_then(Value::as_str))
		.map(ToOwned::to_owned)
		.or_else(|| {
			id.split_once('_')
				.map(|(_, host)| host.trim_end_matches('_').to_owned())
		})
		.unwrap_or_else(|| "unknown host".into());
	let browser = (kind == BucketKind::Web)
		.then(|| {
			// The id is `aw-watcher-web-<browser>_<hostname>`, so the
			// host's suffix is stripped to leave the browser alone.
			let suffix = format!("_{hostname}");
			id.strip_prefix("aw-watcher-web-")
				.or_else(|| id.rsplit('-').next())
				.unwrap_or_default()
				.trim_end_matches(&suffix)
				.to_owned()
		})
		.filter(|browser| !browser.is_empty());
	Some(Bucket {
		id: id.to_owned(),
		kind,
		hostname,
		browser,
	})
}

/// Extract raw bucket objects from a top-level JSON response by ownership,
/// avoiding deep clones of large export files.
fn take_raw_buckets(mut value: Value) -> Option<Vec<Value>> {
	let buckets = value.as_object_mut()?.remove("buckets")?;
	match buckets {
		Value::Array(list) => Some(list),
		Value::Object(map) => {
			Some(
				map.into_iter()
					.map(|(id, mut info)| {
						if let Value::Object(obj) = &mut info
							&& !obj.contains_key("id")
						{
							obj.insert("id".into(), Value::String(id));
						}
						info
					})
					.collect(),
			)
		}
		_ => None,
	}
}

/// Every bucket from an exported JSON file, with its events inline.
async fn buckets_from_file(path: &Path) -> Result<Vec<(Bucket, Vec<AwEvent>)>, ImportError> {
	let path = path.to_owned();
	let exported = tokio::task::spawn_blocking(move || std::fs::read(&path))
		.await
		.map_err(|error| ImportError::Other(error.to_string()))?
		.map_err(|error| ImportError::Other(format!("cannot read the export: {error}")))?;
	let value = decode_source_json(&exported)?;
	let raw = take_raw_buckets(value).ok_or_else(|| {
		ImportError::Other("the export has no buckets; is it an ActivityWatch export?".into())
	})?;
	let mut out = Vec::with_capacity(raw.len());
	for mut info in raw {
		let Some(bucket) = classify_one(&info) else {
			continue;
		};
		let events = info
			.as_object_mut()
			.and_then(|obj| obj.remove("events"))
			.and_then(|v| {
				match v {
					Value::Array(list) => Some(list),
					_ => None,
				}
			})
			.map(|list| list.into_iter().filter_map(parse_event_owned).collect())
			.unwrap_or_default();
		out.push((bucket, events));
	}
	Ok(out)
}

/// Every bucket the REST server has.
async fn buckets_from_rest(client: &mut AwClient) -> Result<Vec<Bucket>, ImportError> {
	let value = client.get_json("/api/0/buckets").await?;
	let raw = take_raw_buckets(value)
		.ok_or_else(|| ImportError::Other("the server listed no buckets".into()))?;
	Ok(raw.iter().filter_map(classify_one).collect())
}

/// One event out of the export's or server's JSON, moving `data` without
/// cloning.
fn parse_event_owned(mut value: Value) -> Option<AwEvent> {
	let obj = value.as_object_mut()?;
	let at = parse_text_ts(obj.get("timestamp")?.as_str()?)?;
	let duration = match obj.get("duration") {
		Some(Value::Number(number)) => number.as_f64().unwrap_or_default(),
		Some(Value::String(text)) => text.trim().parse().unwrap_or_default(),
		_ => 0.0,
	};
	let id = obj.get("id").and_then(Value::as_i64);
	let data = match obj.remove("data") {
		Some(Value::Object(map)) => map,
		_ => Map::new(),
	};
	Some(AwEvent {
		id,
		at,
		duration,
		data,
	})
}

/// A bucket's events from the REST server, paged so a long history never
/// loads at once. The window is `[start, until]`, exclusive of nothing.
async fn fetch_events(
	client: &mut AwClient,
	bucket: &str,
	start: Option<Timestamp>,
	until: Option<Timestamp>,
) -> Result<Vec<AwEvent>, ImportError> {
	let escaped_bucket = escape(bucket);
	let escaped_until = until.map(|u| escape(&u.to_string()));
	let mut events: Vec<AwEvent> = Vec::new();
	let mut cursor = start;
	let mut boundary_seen: Vec<i64> = Vec::new();
	let mut boundary: Option<Timestamp> = None;
	loop {
		let mut path = format!("/api/0/buckets/{escaped_bucket}/events?limit={PAGE}");
		if let Some(start) = cursor {
			path.push_str("&start=");
			path.push_str(&escape(&start.to_string()));
		}
		if let Some(end) = &escaped_until {
			path.push_str("&end=");
			path.push_str(end);
		}
		let page = client.get_json(&path).await?;
		let Value::Array(raw_rows) = page else {
			return Err(ImportError::Other(
				"the server's events are not a list".into(),
			));
		};
		let mut rows: Vec<AwEvent> = raw_rows.into_iter().filter_map(parse_event_owned).collect();
		if rows.is_empty() {
			break;
		}
		rows.sort_unstable_by(|a, b| {
			a.at.cmp(&b.at)
				.then_with(|| a.id.unwrap_or_default().cmp(&b.id.unwrap_or_default()))
		});
		let page_len = rows.len();
		let page_end = rows.last().expect("rows is not empty").at;
		let next_boundary_seen: Vec<i64> = rows
			.iter()
			.rev()
			.take_while(|event| event.at == page_end)
			.filter_map(|event| event.id)
			.collect();
		events.reserve(page_len);
		for event in rows {
			let seen_here = event
				.id
				.is_some_and(|id| boundary == Some(event.at) && boundary_seen.contains(&id));
			if !seen_here {
				events.push(event);
			}
		}
		boundary = Some(page_end);
		boundary_seen = next_boundary_seen;
		if page_len < PAGE || cursor == Some(page_end) {
			break;
		}
		cursor = Some(page_end);
	}
	events.sort_unstable_by(|a, b| {
		a.at.cmp(&b.at)
			.then_with(|| a.id.unwrap_or_default().cmp(&b.id.unwrap_or_default()))
	});
	Ok(events)
}

/// Case-insensitive substring check where `needle_lower` is already lowercased.
fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
	if needle_lower.is_empty() {
		return true;
	}
	if haystack.is_ascii() && needle_lower.is_ascii() {
		let h = haystack.as_bytes();
		let n = needle_lower.as_bytes();
		if n.len() > h.len() {
			return false;
		}
		return h
			.windows(n.len())
			.any(|w| w.iter().zip(n).all(|(a, b)| a.to_ascii_lowercase() == *b));
	}
	haystack.to_lowercase().contains(needle_lower)
}

/// Whether `app` belongs to a browser covered by a web watcher on the same
/// host.
fn is_covered_browser(app: &str, host_browsers: Option<&HashSet<String>>) -> bool {
	let Some(set) = host_browsers else {
		return false;
	};
	set.iter().any(|browser| contains_ci(app, browser))
}

/// A span still being merged out of consecutive events.
struct Run {
	source_id: String,
	start: Timestamp,
	end: Timestamp,
	app: String,
	title: String,
	url: Option<String>,
	state: &'static str,
}

/// Close one merged run into a record, when it has any duration.
fn close_run(run: &Run, stream: &StreamId, device: DeviceId) -> Option<Record> {
	if run.end <= run.start {
		return None;
	}
	let mut record = Record {
		id: derived_id("activitywatch", &run.source_id, run.start, stream.as_str()),
		stream: stream.clone(),
		device,
		start: run.start,
		end: Some(run.end),
		text: None,
		data: serde_json::Map::new(),
		media: None,
	};
	let excluded = exclusions();
	let private =
		excluded.excludes_name(Some(&run.app)) || excluded.excludes_title(Some(&run.title));
	record.data.insert("source".into(), "activitywatch".into());
	if stream.as_str() == "device.state" {
		record.data.insert("state".into(), run.state.into());
	} else {
		record.data.insert("app".into(), clean(&run.app).into());
		if !private {
			if !run.title.is_empty() {
				record.data.insert("title".into(), clean(&run.title).into());
			}
			if let Some(url) = run.url.as_deref().filter(|url| !url.is_empty()) {
				record.data.insert("url".into(), clean(url).into());
			}
		}
	}
	Some(record)
}

/// `aw-watcher-window` events: runs of the same app and window become one
/// `apps.focus` span.
fn window_records(
	bucket: &Bucket,
	events: &[AwEvent],
	browsers: &BTreeMap<String, HashSet<String>>,
) -> Vec<Record> {
	let device = device_for("activitywatch", &bucket.hostname);
	let host_browsers = browsers.get(&bucket.hostname);
	let mut records = Vec::new();
	let mut open: Option<Run> = None;
	for event in events {
		let app = event
			.data
			.get("app")
			.and_then(Value::as_str)
			.unwrap_or_default();
		// A web watcher on the same host covers this browser in finer
		// detail; counting the window too would count the time twice.
		if is_covered_browser(app, host_browsers) {
			continue;
		}
		let title = event
			.data
			.get("title")
			.and_then(Value::as_str)
			.unwrap_or_default();
		let extends = open
			.as_ref()
			.is_some_and(|run| run.app == app && run.title == title && event.at <= run.end);
		if extends {
			let run = open.as_mut().expect("checked above");
			run.end = run.end.max(event.end());
		} else {
			if let Some(run) = open.take()
				&& let Some(record) = close_run(&run, &APPS_FOCUS, device)
			{
				records.push(record);
			}
			open = Some(Run {
				source_id: format!("window:{}:{}", bucket.id, event.source_key()),
				start: event.at,
				end: event.end(),
				app: app.to_owned(),
				title: title.to_owned(),
				url: None,
				state: "",
			});
		}
	}
	if let Some(run) = open.take()
		&& let Some(record) = close_run(&run, &APPS_FOCUS, device)
	{
		records.push(record);
	}
	records
}

/// `aw-watcher-afk` events: afk and not-afk runs become `device.state` idle
/// and active spans.
fn afk_records(bucket: &Bucket, events: &[AwEvent]) -> Vec<Record> {
	let device = device_for("activitywatch", &bucket.hostname);
	let mut records = Vec::new();
	let mut open: Option<Run> = None;
	for event in events {
		let Some(status) = event.data.get("status").and_then(Value::as_str) else {
			continue;
		};
		let Some(state) = (match status {
			"afk" => Some("idle"),
			"not-afk" => Some("active"),
			_ => None,
		}) else {
			continue;
		};
		let extends = open
			.as_ref()
			.is_some_and(|run| run.state == state && event.at <= run.end);
		if extends {
			let run = open.as_mut().expect("checked above");
			run.end = run.end.max(event.end());
		} else {
			if let Some(run) = open.take()
				&& let Some(record) = close_run(&run, &DEVICE_STATE, device)
			{
				records.push(record);
			}
			open = Some(Run {
				source_id: format!("afk:{}:{}", bucket.id, event.source_key()),
				start: event.at,
				end: event.end(),
				app: String::new(),
				title: String::new(),
				url: None,
				state,
			});
		}
	}
	if let Some(run) = open.take()
		&& let Some(record) = close_run(&run, &DEVICE_STATE, device)
	{
		records.push(record);
	}
	records
}

/// The browser name a web watcher's bucket id carries.
fn browser_name(token: &str) -> String {
	match token.to_lowercase().as_str() {
		"chrome" => "Google Chrome".into(),
		"chromium" => "Chromium".into(),
		"firefox" => "Firefox".into(),
		"edge" => "Microsoft Edge".into(),
		"safari" => "Safari".into(),
		"opera" => "Opera".into(),
		"brave" => "Brave".into(),
		"arc" => "Arc".into(),
		"vivaldi" => "Vivaldi".into(),
		other => {
			let mut name = String::new();
			for word in other.split([' ', '_']) {
				let mut characters = word.chars();
				if let Some(first) = characters.next() {
					name.push(first.to_uppercase().next().unwrap_or(first));
					name.push_str(characters.as_str());
					name.push(' ');
				}
			}
			name.trim_end().to_owned()
		}
	}
}

/// `aw-watcher-web` events: runs of the same page become one `apps.focus`
/// span carrying the URL. Private windows are skipped whole, since the URL
/// is at least as sensitive as the title.
fn web_records(bucket: &Bucket, events: &[AwEvent]) -> Vec<Record> {
	let device = device_for("activitywatch", &bucket.hostname);
	let app = browser_name(bucket.browser.as_deref().unwrap_or("browser"));
	let excluded = exclusions();
	let mut records = Vec::new();
	let mut open: Option<Run> = None;
	for event in events {
		let title = event
			.data
			.get("title")
			.and_then(Value::as_str)
			.unwrap_or_default();
		if excluded.excludes_title(Some(title)) {
			continue;
		}
		let url = event
			.data
			.get("url")
			.and_then(Value::as_str)
			.unwrap_or_default();
		let extends = open.as_ref().is_some_and(|run| {
			run.url.as_deref() == Some(url) && run.title == title && event.at <= run.end
		});
		if extends {
			let run = open.as_mut().expect("checked above");
			run.end = run.end.max(event.end());
		} else {
			if let Some(run) = open.take()
				&& let Some(record) = close_run(&run, &APPS_FOCUS, device)
			{
				records.push(record);
			}
			open = Some(Run {
				source_id: format!("web:{}:{}", bucket.id, event.source_key()),
				start: event.at,
				end: event.end(),
				app: app.clone(),
				title: title.to_owned(),
				url: Some(url.to_owned()),
				state: "",
			});
		}
	}
	if let Some(run) = open.take()
		&& let Some(record) = close_run(&run, &APPS_FOCUS, device)
	{
		records.push(record);
	}
	records
}

impl AwEvent {
	/// What makes this event unique when it has no id.
	fn source_key(&self) -> String {
		match self.id {
			Some(id) => id.to_string(),
			None => self.at.as_millisecond().to_string(),
		}
	}
}
