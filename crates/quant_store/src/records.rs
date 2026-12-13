use std::collections::HashMap;

use jiff::Timestamp;
use quant_core::DeviceId;
use quant_core::MediaRef;
use quant_core::Record;
use quant_core::RecordId;
use quant_core::StreamId;
use quant_core::TimeRange;
use rusqlite::OptionalExtension;
use rusqlite::Row;
use rusqlite::params;
use rusqlite::params_from_iter;
use rusqlite::types::Value;
use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;

use crate::Result;
use crate::Selector;
use crate::Store;
use crate::StoreError;
use crate::from_micros;
use crate::micros;

/// The Rewind buffer's stream.
const AUDIO_BUFFER: &str = "audio.buffer";
const CALL: &str = "comms.call";

/// What happened to a batch of records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsertReport {
	/// Newly stored.
	pub stored: usize,
	/// Already present (same id), so skipped.
	pub duplicate: usize,
}

/// A query over records.
#[derive(Clone, Debug)]
pub struct RecordQuery {
	/// Which streams.
	pub selector: Selector,
	/// When.
	pub range: TimeRange,
	/// Full-text search terms, if any.
	pub search: Option<String>,
	/// Most records to return.
	pub limit: usize,
	/// Newest first (the default) or oldest first.
	pub newest_first: bool,
}

impl RecordQuery {
	/// Records from `selector` within `range`, newest first.
	pub fn new(selector: Selector, range: TimeRange) -> Self {
		Self {
			selector,
			range,
			search: None,
			limit: 100,
			newest_first: true,
		}
	}

	/// Only records whose text matches `terms`.
	#[must_use]
	pub fn search(mut self, terms: impl Into<String>) -> Self {
		self.search = Some(terms.into());
		self
	}

	/// At most `limit` records.
	#[must_use]
	pub fn limit(mut self, limit: usize) -> Self {
		self.limit = limit;
		self
	}

	/// Oldest first.
	#[must_use]
	pub fn oldest_first(mut self) -> Self {
		self.newest_first = false;
		self
	}
}

/// A record found by search, with the matching passage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
	/// The record.
	pub record: Record,
	/// The text around the match, with matches in `[` `]`.
	pub snippet: String,
	/// BM25 rank; lower is better.
	pub rank: f64,
}

/// How many records and series rows a stream holds in a range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreamCount {
	/// The stream.
	pub stream: StreamId,
	/// Records, or series rows.
	pub count: u64,
	/// Earliest sample in the range.
	pub first: Timestamp,
	/// Latest sample in the range.
	pub last: Timestamp,
}

/// Time spent and records counted for one group in one bucket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DurationBucket {
	/// Start of the bucket.
	pub start: Timestamp,
	/// The grouping value, such as an app name, or `None` when ungrouped.
	pub group: Option<String>,
	/// Records counted.
	pub count: u64,
	/// Seconds covered, clipped to the queried range.
	pub seconds: f64,
}

/// Turn free text into an FTS5 query that cannot inject operators: each term
/// is quoted, a trailing `*` keeps prefix search, and every term must match.
pub fn fts_query(terms: &str) -> Option<String> {
	let quoted: Vec<String> = terms
		.split_whitespace()
		.filter_map(|term| {
			let (body, prefix) = match term.strip_suffix('*') {
				Some(body) => (body, true),
				None => (term, false),
			};
			let body: String = body.chars().filter(|c| !matches!(c, '"' | '\0')).collect();
			if body.trim_matches(|c: char| !c.is_alphanumeric()).is_empty() {
				return None;
			}
			Some(if prefix {
				format!("\"{body}\"*")
			} else {
				format!("\"{body}\"")
			})
		})
		.collect();
	(!quoted.is_empty()).then(|| quoted.join(" "))
}

/// Turn free text into an FTS5 query that matches any of its terms, each
/// quoted exactly the way [`fts_query`] quotes one, so nothing the caller
/// writes is interpreted as FTS syntax.
pub fn fts_any(terms: &str) -> Option<String> {
	let quoted: Vec<String> = terms.split_whitespace().filter_map(fts_query).collect();
	(!quoted.is_empty()).then(|| quoted.join(" OR "))
}

pub(crate) const COLUMNS: &str = "r.id, r.stream, r.device, r.start_us, r.end_us, r.text, r.data, \
                                  r.media_hash, r.media_mime, r.media_size";

pub(crate) fn record_from_row(row: &Row<'_>) -> rusqlite::Result<Result<Record>> {
	record_from_row_offset(row, 0)
}

pub(crate) fn record_from_row_offset(
	row: &Row<'_>,
	off: usize,
) -> rusqlite::Result<Result<Record>> {
	let id = row.get_ref(off)?.as_blob()?;
	let stream: String = row.get(off + 1)?;
	let device = row.get_ref(off + 2)?.as_blob()?;
	let start: i64 = row.get(off + 3)?;
	let end: Option<i64> = row.get(off + 4)?;
	let text: Option<String> = row.get(off + 5)?;
	let data = row.get_ref(off + 6)?.as_str_or_null()?;
	let media_hash: Option<String> = row.get(off + 7)?;
	let media_mime: Option<String> = row.get(off + 8)?;
	let media_size: Option<i64> = row.get(off + 9)?;
	Ok((|| {
		Ok(Record {
			id: RecordId(Uuid::from_slice(id).map_err(|_| StoreError::Corrupt("record id"))?),
			stream: StreamId::new(stream).map_err(|_| StoreError::Corrupt("stream"))?,
			device: DeviceId(Uuid::from_slice(device).map_err(|_| StoreError::Corrupt("device"))?),
			start: from_micros(start)?,
			end: end.map(from_micros).transpose()?,
			text,
			data: match data {
				Some(json) => serde_json::from_str(json)?,
				None => serde_json::Map::new(),
			},
			media: match (media_hash, media_mime, media_size) {
				(Some(hash), Some(mime), Some(size)) => {
					Some(MediaRef {
						hash,
						mime,
						size: u64::try_from(size).map_err(|_| StoreError::Corrupt("media size"))?,
					})
				}
				_ => None,
			},
		})
	})())
}

fn snippet_terms(raw: &str) -> Vec<(String, bool)> {
	let mut out = Vec::new();
	for term in raw.split_whitespace() {
		let (body, prefix) = match term.strip_suffix('*') {
			Some(body) => (body, true),
			None => (term, false),
		};
		let mut cur = String::new();
		for c in body.chars() {
			if c.is_alphanumeric() {
				for lc in c.to_lowercase() {
					cur.push(lc);
				}
			} else if !cur.is_empty() {
				out.push((std::mem::take(&mut cur), false));
			}
		}
		if !cur.is_empty() {
			out.push((cur, prefix));
		}
	}
	out
}

fn token_matches(word: &str, terms: &[(String, bool)]) -> bool {
	if word.is_ascii() {
		let wb = word.as_bytes();
		return terms.iter().any(|(needle, prefix)| {
			if !needle.is_ascii() {
				return false;
			}
			let nb = needle.as_bytes();
			if *prefix {
				wb.len() >= nb.len() && wb[..nb.len()].eq_ignore_ascii_case(nb)
			} else {
				wb.eq_ignore_ascii_case(nb)
			}
		});
	}
	let lower = word.to_lowercase();
	terms.iter().any(|(needle, prefix)| {
		if *prefix {
			lower.starts_with(needle.as_str())
		} else {
			lower == *needle
		}
	})
}

fn make_snippet(text: &str, terms: &[(String, bool)], max_tokens: usize) -> String {
	if text.is_empty() {
		return String::new();
	}
	let mut tokens: Vec<(usize, usize, bool)> = Vec::new();
	let mut tok_start: Option<usize> = None;
	for (idx, ch) in text.char_indices() {
		if ch.is_alphanumeric() {
			if tok_start.is_none() {
				tok_start = Some(idx);
			}
		} else if let Some(s) = tok_start.take() {
			tokens.push((s, idx, token_matches(&text[s..idx], terms)));
		}
	}
	if let Some(s) = tok_start {
		tokens.push((s, text.len(), token_matches(&text[s..], terms)));
	}
	if tokens.is_empty() {
		return text.to_owned();
	}
	let (win_start, win_end) = if tokens.len() <= max_tokens {
		(0, tokens.len())
	} else {
		let anchor = tokens.iter().position(|t| t.2).unwrap_or(0);
		let start = anchor
			.saturating_sub(max_tokens / 3)
			.min(tokens.len() - max_tokens);
		(start, start + max_tokens)
	};
	let span_start = tokens[win_start].0;
	let span_end = tokens[win_end - 1].1;
	let mut out = String::with_capacity((span_end - span_start) + 16);
	if win_start > 0 {
		out.push('…');
	} else {
		out.push_str(&text[..span_start]);
	}
	for i in win_start..win_end {
		if i > win_start {
			out.push_str(&text[tokens[i - 1].1..tokens[i].0]);
		}
		let (s, e, matched) = tokens[i];
		if matched {
			out.push('[');
			out.push_str(&text[s..e]);
			out.push(']');
		} else {
			out.push_str(&text[s..e]);
		}
	}
	if win_end < tokens.len() {
		out.push('…');
	} else {
		out.push_str(&text[span_end..]);
	}
	out
}

fn insert_records_in_tx(
	tx: &rusqlite::Transaction<'_>,
	records: &[Record],
) -> Result<InsertReport> {
	let mut report = InsertReport::default();
	let observed = micros(Timestamp::now());
	let mut insert = tx.prepare_cached(
		"INSERT OR IGNORE INTO records
		 (id, stream, family, device, start_us, end_us, observed_us, text, data, media_hash, media_mime, \
		 media_size)
		 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
	)?;
	for record in records {
		if record.end.is_some_and(|end| end < record.start) {
			return Err(StoreError::Invalid(format!(
				"record {} ends before it starts",
				record.id
			)));
		}
		let data = (!record.data.is_empty())
			.then(|| serde_json::to_string(&record.data))
			.transpose()?;
		let changed = insert.execute(params![
			record.id.0.as_bytes().as_slice(),
			record.stream.as_str(),
			record.stream.family().as_str(),
			record.device.0.as_bytes().as_slice(),
			micros(record.start),
			record.end.map(micros),
			observed,
			record.text.as_deref().filter(|t| !t.is_empty()),
			data,
			record.media.as_ref().map(|m| m.hash.as_str()),
			record.media.as_ref().map(|m| m.mime.as_str()),
			record
				.media
				.as_ref()
				.map(|m| i64::try_from(m.size).unwrap_or(i64::MAX)),
		])?;
		if changed == 0 {
			report.duplicate += 1;
		} else {
			report.stored += 1;
		}
	}
	Ok(report)
}

impl Store {
	/// Store records, skipping ids already present.
	pub fn insert_records(&self, records: &[Record]) -> Result<InsertReport> {
		if records.is_empty() {
			return Ok(InsertReport::default());
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let report = insert_records_in_tx(&tx, records)?;
		tx.commit()?;
		Ok(report)
	}

	/// Store records, replacing any with the same id in a single transaction.
	/// Derived records use stable ids so recomputing them overwrites the old
	/// version.
	pub fn replace_records(&self, records: &[Record]) -> Result<InsertReport> {
		if records.is_empty() {
			return Ok(InsertReport::default());
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		{
			let mut delete = tx.prepare_cached("DELETE FROM records WHERE id = ?1")?;
			for record in records {
				delete.execute([record.id.0.as_bytes().as_slice()])?;
			}
		}
		let report = insert_records_in_tx(&tx, records)?;
		tx.commit()?;
		Ok(report)
	}

	/// Replace only the records that are still stored, skipping ids deleted
	/// since they were read. Background work — a transcript finishing, a note
	/// on a call — uses this so a record the owner forgot while it ran cannot
	/// be written back. Returns how many records were replaced.
	pub fn replace_existing_records(&self, records: &[Record]) -> Result<usize> {
		if records.is_empty() {
			return Ok(0);
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let mut present = Vec::with_capacity(records.len());
		{
			let mut delete = tx.prepare_cached("DELETE FROM records WHERE id = ?1")?;
			for record in records {
				if delete.execute([record.id.0.as_bytes().as_slice()])? > 0 {
					present.push(record.clone());
				}
			}
		}
		insert_records_in_tx(&tx, &present)?;
		tx.commit()?;
		Ok(present.len())
	}

	/// Delete records Quant derived itself (from the nil device) in `stream`
	/// starting at or after `from`, whose `derived_from` attribute is
	/// `source`. Used before recomputing a stretch.
	pub fn delete_derived(
		&self,
		stream: &StreamId,
		source: &str,
		from: Timestamp,
	) -> Result<usize> {
		Ok(self
			.conn()
			.prepare_cached(
				"DELETE FROM records WHERE stream = ?1 AND device = ?2 AND start_us >= ?3
				 AND json_extract(data, '$.derived_from') = ?4",
			)?
			.execute(params![
				stream.as_str(),
				Uuid::nil().as_bytes().as_slice(),
				micros(from),
				source
			])?)
	}

	/// Count stored records and series batches without loading their payloads.
	/// Used for phone spool status, whose memory use must not grow with
	/// backlog.
	pub fn backlog_counts(&self) -> Result<(usize, usize)> {
		let (records, batches) = self
			.read_conn()
			.prepare_cached("SELECT (SELECT count(*) FROM records), (SELECT count(*) FROM series)")?
			.query_row([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?;
		Ok((
			usize::try_from(records).unwrap_or(usize::MAX),
			usize::try_from(batches).unwrap_or(usize::MAX),
		))
	}

	/// The oldest `limit` records with their row numbers, for draining a
	/// spool in order.
	pub fn oldest_records(&self, limit: usize) -> Result<Vec<(i64, Record)>> {
		self.oldest_records_bounded(limit, usize::MAX)
	}

	/// Read a bounded number of spool records, rejecting an oversized item
	/// before decoding its JSON. Nothing is deleted when a limit is exceeded.
	pub fn oldest_records_bounded(
		&self,
		limit: usize,
		max_bytes: usize,
	) -> Result<Vec<(i64, Record)>> {
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(&format!(
			"SELECT {COLUMNS}, r.rowid, coalesce(octet_length(r.text), 0) + \
			 coalesce(octet_length(r.data), 0) FROM records r ORDER BY r.rowid LIMIT ?1"
		))?;
		let rows = statement.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
			let size: i64 = row.get(11)?;
			if size > i64::try_from(max_bytes).unwrap_or(i64::MAX) {
				return Ok(Err(StoreError::Invalid(
					"spool record exceeds transfer limit".into(),
				)));
			}
			let record = record_from_row(row)?;
			let rowid: i64 = row.get(10)?;
			Ok(record.map(|record| (rowid, record)))
		})?;
		rows.map(|row| row?).collect()
	}

	/// Delete records by row number.
	pub fn delete_record_rows(&self, rows: &[i64]) -> Result<()> {
		if rows.is_empty() {
			return Ok(());
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		{
			let mut delete = tx.prepare_cached("DELETE FROM records WHERE rowid = ?1")?;
			for row in rows {
				delete.execute([row])?;
			}
		}
		tx.commit()?;
		Ok(())
	}

	/// Read a value from the store's key/value state.
	pub fn meta(&self, key: &str) -> Result<Option<String>> {
		Ok(self
			.read_conn()
			.prepare_cached("SELECT value FROM meta WHERE key = ?1")?
			.query_row([key], |r| r.get(0))
			.optional()?)
	}

	/// Write a value to the store's key/value state.
	pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
		self.conn()
			.prepare_cached(
				"INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET \
				 value = excluded.value",
			)?
			.execute(params![key, value])?;
		Ok(())
	}

	/// Remove a value from the store's key/value state.
	pub fn remove_meta(&self, key: &str) -> Result<()> {
		self.conn()
			.prepare_cached("DELETE FROM meta WHERE key = ?1")?
			.execute([key])?;
		Ok(())
	}

	/// Distinct devices that sent `stream` (or its children) in `range`.
	pub fn series_devices(
		&self,
		stream: &StreamId,
		range: TimeRange,
	) -> Result<Vec<(StreamId, DeviceId)>> {
		let (lo, hi) = crate::stream_prefix_bounds(stream.as_str());
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(
			"SELECT DISTINCT stream, device FROM series
			 WHERE (stream = ?1 OR (stream >= ?2 AND stream < ?3)) AND start_us < ?4 AND end_us >= ?5",
		)?;
		let mut rows = statement.query(params![
			stream.as_str(),
			lo,
			hi,
			micros(range.end),
			micros(range.start)
		])?;
		let mut out = Vec::new();
		while let Some(row) = rows.next()? {
			let stream: String = row.get(0)?;
			let device = row.get_ref(1)?.as_blob()?;
			out.push((
				StreamId::new(stream).map_err(|_| StoreError::Corrupt("stream"))?,
				DeviceId(Uuid::from_slice(device).map_err(|_| StoreError::Corrupt("device"))?),
			));
		}
		Ok(out)
	}

	/// One record by id.
	pub fn record(&self, id: RecordId) -> Result<Option<Record>> {
		let conn = self.read_conn();
		let mut statement =
			conn.prepare_cached(&format!("SELECT {COLUMNS} FROM records r WHERE r.id = ?1"))?;
		statement
			.query_row([id.0.as_bytes().as_slice()], record_from_row)
			.optional()?
			.transpose()
	}

	/// Fetch only `(id, stream)` for a batch of record ids without decoding
	/// text or JSON data. Used to authorize claim evidence and question
	/// citations in one query instead of N+1 full record reads.
	pub fn record_streams(
		&self,
		ids: &[RecordId],
	) -> Result<std::collections::HashMap<RecordId, StreamId>> {
		if ids.is_empty() {
			return Ok(std::collections::HashMap::new());
		}
		let conn = self.read_conn();
		let mut out = std::collections::HashMap::with_capacity(ids.len());
		for chunk in ids.chunks(500) {
			let placeholders = vec!["?"; chunk.len()].join(", ");
			let sql = format!("SELECT id, stream FROM records WHERE id IN ({placeholders})");
			let params: Vec<&[u8]> = chunk.iter().map(|id| id.0.as_bytes().as_slice()).collect();
			let mut stmt = conn.prepare(&sql)?;
			let mut rows = stmt.query(params_from_iter(params))?;
			while let Some(row) = rows.next()? {
				let id = RecordId(
					Uuid::from_slice(row.get_ref(0)?.as_blob()?)
						.map_err(|_| StoreError::Corrupt("record id"))?,
				);
				let stream = StreamId::new(row.get::<_, String>(1)?)
					.map_err(|_| StoreError::Corrupt("stream"))?;
				out.insert(id, stream);
			}
		}
		Ok(out)
	}

	/// Records matching a query. Overlapping spans count: a focus span that
	/// started before the range but ended inside it is included.
	pub fn records(&self, query: &RecordQuery) -> Result<Vec<Record>> {
		if query.selector.is_empty() || query.limit == 0 {
			return Ok(Vec::new());
		}
		if query.search.is_some() {
			return Ok(self
				.search(query)?
				.into_iter()
				.map(|hit| hit.record)
				.collect());
		}
		let dir = if query.newest_first { "DESC" } else { "ASC" };
		let limit = i64::try_from(query.limit).unwrap_or(i64::MAX);
		let start = micros(query.range.start);
		let end = micros(query.range.end);

		// Partition the overlap predicate into two disjoint indexed branches:
		// 1. Records starting inside [start, end) -> tight B-tree range scan.
		// 2. Spans starting before start and ending after start -> partial
		//    index `records_spans_by_end` / `records_spans_all_by_end`.
		let mut params: Vec<Value> = Vec::new();
		params.push(start.into());
		params.push(end.into());
		let sel1 = query.selector.sql("r.", &mut params);
		params.push(limit.into());

		params.push(start.into());
		params.push(start.into());
		let sel2 = query.selector.sql("r.", &mut params);
		params.push(limit.into());
		params.push(limit.into());

		let sql = format!(
			"SELECT id, stream, device, start_us, end_us, text, data, media_hash, media_mime, \
			 media_size FROM (
				SELECT * FROM (
					SELECT {COLUMNS} FROM records r
					WHERE r.start_us >= ? AND r.start_us < ? AND {sel1}
					ORDER BY r.start_us {dir} LIMIT ?
				)
				UNION ALL
				SELECT * FROM (
					SELECT {COLUMNS} FROM records r
					WHERE r.start_us < ? AND r.end_us IS NOT NULL AND r.end_us > ? AND {sel2}
					ORDER BY r.start_us {dir} LIMIT ?
				)
			) ORDER BY start_us {dir} LIMIT ?"
		);
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(&sql)?;
		let rows = statement.query_map(params_from_iter(params), record_from_row)?;
		rows.map(|row| row?).collect()
	}

	/// Records whose text matches `query.search`, with snippets, best first.
	/// Ranks via FTS5 first, then batch-fetches only the winning rows by rowid
	/// and builds highlighted snippets in Rust without re-scanning FTS5.
	pub fn search(&self, query: &RecordQuery) -> Result<Vec<SearchHit>> {
		if query.selector.is_empty() || query.limit == 0 {
			return Ok(Vec::new());
		}
		let Some(raw_search) = query.search.as_deref() else {
			return Ok(Vec::new());
		};
		let Some(fts) = fts_query(raw_search) else {
			return Ok(Vec::new());
		};
		let start = micros(query.range.start);
		let end = micros(query.range.end);
		let limit = i64::try_from(query.limit).unwrap_or(i64::MAX);

		let mut params: Vec<Value> = vec![fts.into(), end.into(), start.into(), start.into()];
		let selector = query.selector.sql("r.", &mut params);
		params.push(limit.into());

		// Stage 1: rank matching rowids without computing snippets or decoding
		// JSON payloads for rows that will be discarded by LIMIT.
		let rank_sql = format!(
			"SELECT r.rowid, f.rank FROM records_fts f JOIN records r ON r.rowid = f.rowid
			 WHERE records_fts MATCH ? AND r.start_us < ?
			 AND (r.start_us >= ? OR (r.end_us IS NOT NULL AND r.end_us > ?))
			 AND {selector}
			 ORDER BY f.rank LIMIT ?"
		);
		let conn = self.read_conn();
		let winners: Vec<(i64, f64)> = {
			let mut statement = conn.prepare_cached(&rank_sql)?;
			let rows = statement.query_map(params_from_iter(params), |row| {
				Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?))
			})?;
			rows.collect::<rusqlite::Result<_>>()?
		};
		if winners.is_empty() {
			return Ok(Vec::new());
		}

		// Stage 2: batch-fetch winning records by integer primary key (rowid).
		let mut by_rowid: HashMap<i64, Record> = HashMap::with_capacity(winners.len());
		for chunk in winners.chunks(500) {
			let placeholders = std::iter::repeat_n("?", chunk.len())
				.collect::<Vec<_>>()
				.join(",");
			let sql = format!(
				"SELECT r.rowid, {COLUMNS} FROM records r WHERE r.rowid IN ({placeholders})"
			);
			let mut stmt = conn.prepare_cached(&sql)?;
			let mut rows = stmt.query(params_from_iter(chunk.iter().map(|(id, _)| *id)))?;
			while let Some(row) = rows.next()? {
				let rowid: i64 = row.get(0)?;
				let record = record_from_row_offset(row, 1)??;
				by_rowid.insert(rowid, record);
			}
		}

		let terms = snippet_terms(raw_search);
		let mut hits = Vec::with_capacity(winners.len());
		for (rowid, rank) in winners {
			if let Some(record) = by_rowid.remove(&rowid) {
				let snippet = record
					.text
					.as_deref()
					.map_or_else(String::new, |t| make_snippet(t, &terms, 24));
				hits.push(SearchHit {
					record,
					snippet,
					rank,
				});
			}
		}
		Ok(hits)
	}

	/// How much each selected stream holds in `range`, records and series
	/// rows together.
	pub fn overview(&self, selector: &Selector, range: TimeRange) -> Result<Vec<StreamCount>> {
		if selector.is_empty() {
			return Ok(Vec::new());
		}
		let mut params: Vec<Value> = vec![micros(range.start).into(), micros(range.end).into()];
		let records_selector = selector.sql("", &mut params);
		params.push(micros(range.start).into());
		params.push(micros(range.end).into());
		let series_selector = selector.sql("", &mut params);
		let sql = format!(
			"SELECT stream, sum(n), min(first), max(last) FROM (
				SELECT stream, count(*) AS n, min(start_us) AS first, max(coalesce(end_us, start_us)) AS last
				FROM records WHERE start_us >= ? AND start_us < ? AND {records_selector} GROUP BY stream
				UNION ALL
				SELECT stream, sum(rows), min(start_us), max(end_us)
				FROM series WHERE start_us >= ? AND start_us < ? AND {series_selector} GROUP BY stream
			) GROUP BY stream ORDER BY stream"
		);
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(&sql)?;
		let rows = statement.query_map(params_from_iter(params), |row| {
			Ok((
				row.get::<_, String>(0)?,
				row.get::<_, i64>(1)?,
				row.get::<_, i64>(2)?,
				row.get::<_, i64>(3)?,
			))
		})?;
		rows.map(|row| {
			let (stream, count, first, last) = row?;
			Ok(StreamCount {
				stream: StreamId::new(stream).map_err(|_| StoreError::Corrupt("stream"))?,
				count: u64::try_from(count).unwrap_or(0),
				first: from_micros(first)?,
				last: from_micros(last)?,
			})
		})
		.collect()
	}

	/// Permanently delete records and series rows in `range` from the
	/// selected streams, any derived records that summarised them, and any
	/// media only they referenced. Returns how many source records, series
	/// batches, and derived records went.
	pub fn purge(&self, selector: &Selector, range: TimeRange) -> Result<(usize, usize, usize)> {
		self.purge_with(selector, range, false)
	}

	/// [`Store::purge`], also deleting records and series batches that only
	/// overlap `range`: a span that began before it and ran into it, or one
	/// still open. This is what "delete this part of my day" means, so
	/// nothing captured during the range survives at its edges.
	pub fn purge_overlapping(
		&self,
		selector: &Selector,
		range: TimeRange,
	) -> Result<(usize, usize, usize)> {
		self.purge_with(selector, range, true)
	}

	fn purge_with(
		&self,
		selector: &Selector,
		range: TimeRange,
		overlapping: bool,
	) -> Result<(usize, usize, usize)> {
		if selector.is_empty() {
			return Ok((0, 0, 0));
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		// Claims whose evidence is about to go: Observed and Inferred claims
		// that cited purged records are deleted with them, owner claims are
		// not.
		let had_evidence: Vec<i64> = {
			let mut statement = tx.prepare_cached("SELECT DISTINCT claim FROM claim_evidence")?;
			let rows = statement.query_map([], |r| r.get(0))?;
			rows.map(|row| row.map_err(Into::into))
				.collect::<Result<_>>()?
		};
		let (records, series) = if overlapping {
			// A record overlaps when it starts before the end and ends (or,
			// for an instant, starts) at or after the start.
			let mut params: Vec<Value> = vec![micros(range.end).into(), micros(range.start).into()];
			let condition = selector.sql("", &mut params);
			let records = tx.execute(
				&format!(
					"DELETE FROM records WHERE start_us < ? AND coalesce(end_us, start_us) >= ? \
					 AND {condition}"
				),
				params_from_iter(params.iter()),
			)?;
			let series = tx.execute(
				&format!("DELETE FROM series WHERE start_us < ? AND end_us >= ? AND {condition}"),
				params_from_iter(params.iter()),
			)?;
			(records, series)
		} else {
			let mut params: Vec<Value> = vec![micros(range.start).into(), micros(range.end).into()];
			let condition = selector.sql("", &mut params);
			let records = tx.execute(
				&format!(
					"DELETE FROM records WHERE start_us >= ? AND start_us < ? AND {condition}"
				),
				params_from_iter(params.iter()),
			)?;
			let series = tx.execute(
				&format!("DELETE FROM series WHERE start_us >= ? AND start_us < ? AND {condition}"),
				params_from_iter(params.iter()),
			)?;
			(records, series)
		};
		let derived = Self::delete_derived_after_purge(&tx, selector, range)?;
		tx.execute(
			"UPDATE media SET expires_us = 0
			 WHERE hash NOT IN (SELECT media_hash FROM records WHERE media_hash IS NOT NULL)",
			[],
		)?;
		Self::prune_claims_after_purge(&tx, &had_evidence)?;
		if records > 0 || series > 0 || derived > 0 {
			Self::reset_derive_watermarks(&tx, selector, range)?;
		}
		tx.commit()?;
		Ok((records, series, derived))
	}

	/// How many records of `selector` start in each `bucket`-wide slice of
	/// `range`, from its start. The last bucket may be partial.
	pub fn bucket_counts(
		&self,
		selector: &Selector,
		range: TimeRange,
		bucket: jiff::SignedDuration,
	) -> Result<Vec<u64>> {
		let width = i64::try_from(bucket.as_micros()).unwrap_or(i64::MAX);
		if width <= 0 || selector.is_empty() {
			return Ok(Vec::new());
		}
		let span = micros(range.end) - micros(range.start);
		let len = usize::try_from((span + width - 1) / width).unwrap_or(0);
		if len > 10_000 {
			return Err(StoreError::Invalid("too many buckets".into()));
		}
		let mut counts = vec![0; len];
		let conn = self.read_conn();
		let mut params: Vec<Value> = vec![
			micros(range.start).into(),
			width.into(),
			micros(range.start).into(),
			micros(range.end).into(),
		];
		let condition = selector.sql("", &mut params);
		let mut statement = conn.prepare(&format!(
			"SELECT (start_us - ?) / ? AS bucket, count(*) FROM records
			 WHERE start_us >= ? AND start_us < ? AND {condition} GROUP BY bucket"
		))?;
		let rows = statement.query_map(params_from_iter(params.iter()), |r| {
			Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
		})?;
		for row in rows {
			let (bucket, count) = row?;
			if let Some(slot) = usize::try_from(bucket).ok().and_then(|b| counts.get_mut(b)) {
				*slot = u64::try_from(count).unwrap_or(0);
			}
		}
		Ok(counts)
	}

	/// Permanently delete the records with these ids, the derived records
	/// that summarised their streams over their spans, and media only they
	/// referenced. Unknown ids are skipped. Returns how many records and
	/// derived records went.
	pub fn forget(&self, ids: &[RecordId]) -> Result<(usize, usize)> {
		if ids.is_empty() {
			return Ok((0, 0));
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let had_evidence: Vec<i64> = {
			let mut statement = tx.prepare_cached("SELECT DISTINCT claim FROM claim_evidence")?;
			let rows = statement.query_map([], |r| r.get(0))?;
			rows.map(|row| row.map_err(Into::into))
				.collect::<Result<_>>()?
		};
		let mut records = 0;
		let mut derived = 0;
		let mut queue: Vec<RecordId> = ids.to_vec();
		while let Some(id) = queue.pop() {
			let found = tx
				.query_row(
					"SELECT stream, start_us, end_us, data FROM records WHERE id = ?1",
					[id.0.as_bytes().as_slice()],
					|r| {
						Ok((
							r.get::<_, String>(0)?,
							r.get::<_, i64>(1)?,
							r.get::<_, Option<i64>>(2)?,
							r.get::<_, Option<String>>(3)?,
						))
					},
				)
				.optional()?;
			let Some((stream, start, end, data)) = found else {
				continue;
			};
			records += tx.execute(
				"DELETE FROM records WHERE id = ?1",
				[id.0.as_bytes().as_slice()],
			)?;
			// Forgetting a call forgets the audio kept from it.
			if stream == CALL
				&& let Some(clip) = data
					.and_then(|data| serde_json::from_str::<serde_json::Value>(&data).ok())
					.and_then(|data| data.get("clip").cloned())
					.and_then(|clip| serde_json::from_value::<RecordId>(clip).ok())
			{
				queue.push(clip);
			}
			// Forgetting what was said also forgets the sound of it: the
			// Rewind buffer's chunks under the span go too.
			if (stream.starts_with("audio.") && stream != AUDIO_BUFFER) || stream == CALL {
				records += tx.execute(
					"DELETE FROM records WHERE stream = ?1 AND start_us <= ?3
					 AND coalesce(end_us, start_us) >= ?2",
					params![AUDIO_BUFFER, start, end.unwrap_or(start)],
				)?;
			}
			let stream: StreamId = stream.parse().map_err(|_| StoreError::Corrupt("stream"))?;
			let start = from_micros(start)?;
			// An instant still covers the microsecond it happened in.
			let end = end
				.map(from_micros)
				.transpose()?
				.filter(|end| *end > start)
				.unwrap_or(start + jiff::SignedDuration::from_micros(1));
			let range =
				TimeRange::new(start, end).map_err(|e| StoreError::Invalid(e.to_string()))?;
			let selector = Selector::stream(stream);
			derived += Self::delete_derived_after_purge(&tx, &selector, range)?;
			Self::reset_derive_watermarks(&tx, &selector, range)?;
		}
		tx.execute(
			"UPDATE media SET expires_us = 0
			 WHERE hash NOT IN (SELECT media_hash FROM records WHERE media_hash IS NOT NULL)",
			[],
		)?;
		Self::prune_claims_after_purge(&tx, &had_evidence)?;
		tx.commit()?;
		Ok((records, derived))
	}

	/// Delete derived records whose time span overlaps `range` and whose
	/// `derived_from` attribute names a stream or family the purge deleted
	/// (daily, weekly, and episode summaries, posture and gait spans, and
	/// anything Quant derived from the purged source).
	fn delete_derived_after_purge(
		tx: &rusqlite::Transaction<'_>,
		selector: &Selector,
		range: TimeRange,
	) -> Result<usize> {
		let mut params: Vec<Value> = vec![
			Uuid::nil().as_bytes().to_vec().into(),
			micros(range.end).into(),
			micros(range.start).into(),
		];
		let named = Self::derived_condition(selector, &mut params);
		let sql = format!(
			"DELETE FROM records WHERE device = ?1
			 AND start_us < ?2 AND coalesce(end_us, start_us) > ?3
			 AND (stream IN ('memory.daily', 'memory.episode', 'memory.weekly', 'motion.posture', \
			 'motion.gait')
			   OR (json_extract(data, '$.derived_from') IS NOT NULL AND {named}))"
		);
		Ok(tx.execute(&sql, params_from_iter(params))?)
	}

	/// A SQL condition matching a record's `derived_from` attribute against
	/// the purge's selector: a derived record goes when its source stream
	/// (or family) was purged.
	fn derived_condition(selector: &Selector, params: &mut Vec<Value>) -> String {
		if selector.all {
			return "1".into();
		}
		let mut clauses = Vec::new();
		for family in &selector.families {
			params.push(format!("{}.%", family.as_str()).into());
			clauses.push("json_extract(data, '$.derived_from') LIKE ?".to_owned());
		}
		for stream in &selector.streams {
			params.push(stream.as_str().to_owned().into());
			params.push(format!("{}.%", stream.as_str()).into());
			clauses.push(
				"(json_extract(data, '$.derived_from') = ? OR json_extract(data, \
				 '$.derived_from') LIKE ?)"
					.to_owned(),
			);
		}
		if clauses.is_empty() {
			"0".to_owned()
		} else {
			format!("({})", clauses.join(" OR "))
		}
	}

	/// Point the derivation watermarks back at the start of a purged range,
	/// so the next run recomputes derived records from what remains.
	fn reset_derive_watermarks(
		tx: &rusqlite::Transaction<'_>,
		selector: &Selector,
		range: TimeRange,
	) -> Result<()> {
		let reset = |tx: &rusqlite::Transaction<'_>, key: &str| -> Result<()> {
			let existing = tx
				.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| {
					r.get::<_, String>(0)
				})
				.optional()?;
			let earliest = existing
				.and_then(|value| value.parse::<Timestamp>().ok())
				.map_or(range.start, |watermark| watermark.min(range.start));
			tx.execute(
				"INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET \
				 value = excluded.value",
				params![key, earliest.to_string()],
			)?;
			Ok(())
		};
		// Posture and gait watermarks, for sources the purge named.
		let keys: Vec<String> = {
			let mut statement = tx.prepare(
				"SELECT key FROM meta WHERE key LIKE 'derive.posture.%' OR key LIKE \
				 'derive.gait.%'",
			)?;
			let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
			rows.map(|row| row.map_err(Into::into))
				.collect::<Result<_>>()?
		};
		for key in keys {
			let source = key
				.strip_prefix("derive.posture.")
				.or_else(|| key.strip_prefix("derive.gait."))
				.unwrap_or_default();
			if source
				.parse::<StreamId>()
				.is_ok_and(|stream| selector.selects(&stream))
			{
				reset(tx, &key)?;
			}
		}
		// Episodes quote everything, so any purge that touched their span
		// restarts them. Daily summaries have no watermark: the last two
		// days are always recomputed.
		reset(tx, "derive.episode")?;
		Ok(())
	}

	/// Sum the time event records in `stream` cover, grouped by the record
	/// attribute `group_by` and bucketed by start time. Instants count with
	/// zero duration.
	pub fn durations(
		&self,
		stream: &StreamId,
		range: TimeRange,
		group_by: Option<&str>,
		bucket: jiff::SignedDuration,
	) -> Result<Vec<DurationBucket>> {
		if let Some(key) = group_by
			&& (key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
		{
			return Err(StoreError::Invalid(format!("bad group key `{key}`")));
		}
		let width = i64::try_from(bucket.as_micros())
			.unwrap_or(i64::MAX)
			.max(1_000_000);
		let (start, end) = (micros(range.start), micros(range.end));
		let group_expr = group_by.map_or_else(
			|| "NULL".to_owned(),
			|key| format!("json_extract(data, '$.{key}')"),
		);
		let range_group_clause = if group_by.is_some() {
			"GROUP BY slot, grp"
		} else {
			"GROUP BY slot"
		};
		let straddle_group_clause = if group_by.is_some() {
			"GROUP BY grp"
		} else {
			""
		};

		let mut buckets: HashMap<(i64, Option<String>), (u64, i64)> = HashMap::new();
		let mut fold = |mut rows: rusqlite::Rows<'_>| -> Result<()> {
			while let Some(row) = rows.next()? {
				let count = u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0);
				if count == 0 {
					continue;
				}
				let slot: i64 = row.get(0)?;
				let group = match row.get_ref(1)? {
					rusqlite::types::ValueRef::Text(bytes) => {
						Some(
							std::str::from_utf8(bytes)
								.map_err(|_| StoreError::Corrupt("group"))?
								.to_owned(),
						)
					}
					rusqlite::types::ValueRef::Integer(n) => Some(n.to_string()),
					rusqlite::types::ValueRef::Real(n) => Some(n.to_string()),
					_ => None,
				};
				let covered: i64 = row.get::<_, Option<i64>>(3)?.unwrap_or(0);
				let entry = buckets.entry((slot, group)).or_insert((0, 0));
				entry.0 += count;
				entry.1 += covered;
			}
			Ok(())
		};

		let conn = self.read_conn();

		// 1. Exact stream, records starting inside [start, end).
		// Uses records_stream_time_cover directly without UNION ALL temp
		// materialization.
		let exact_in_sql = format!(
			"SELECT (start_us - ?1) / ?3 AS slot, {group_expr} AS grp, count(*),
				sum(max(0, min(coalesce(end_us, start_us), ?2) - start_us))
			 FROM records
			 WHERE stream = ?4 AND start_us >= ?1 AND start_us < ?2
			 {range_group_clause}"
		);
		{
			let mut stmt = conn.prepare_cached(&exact_in_sql)?;
			fold(stmt.query(params![start, end, width, stream.as_str()])?)?;
		}

		// 2. Exact stream, spans straddling `start` (uses
		//    records_spans_by_stream_end).
		let exact_straddle_sql = format!(
			"SELECT 0 AS slot, {group_expr} AS grp, count(*),
				sum(max(0, min(end_us, ?2) - ?1))
			 FROM records
			 WHERE stream = ?3 AND start_us < ?1 AND end_us IS NOT NULL AND end_us >= ?1
			 {straddle_group_clause}"
		);
		{
			let mut stmt = conn.prepare_cached(&exact_straddle_sql)?;
			fold(stmt.query(params![start, end, stream.as_str()])?)?;
		}

		// 3. Child streams (`stream.*`), only if any exist in the table.
		let (lo, hi) = crate::stream_prefix_bounds(stream.as_str());
		let has_children = conn
			.prepare_cached("SELECT 1 FROM records WHERE stream >= ?1 AND stream < ?2 LIMIT 1")?
			.query_row(params![&lo, &hi], |_| Ok(()))
			.optional()?
			.is_some();
		if has_children {
			let child_in_sql = format!(
				"SELECT (start_us - ?1) / ?3 AS slot, {group_expr} AS grp, count(*),
					sum(max(0, min(coalesce(end_us, start_us), ?2) - start_us))
				 FROM records
				 WHERE stream >= ?4 AND stream < ?5 AND start_us >= ?1 AND start_us < ?2
				 {range_group_clause}"
			);
			{
				let mut stmt = conn.prepare_cached(&child_in_sql)?;
				fold(stmt.query(params![start, end, width, &lo, &hi])?)?;
			}

			let child_straddle_sql = format!(
				"SELECT 0 AS slot, {group_expr} AS grp, count(*),
					sum(max(0, min(end_us, ?2) - ?1))
				 FROM records
				 WHERE stream >= ?3 AND stream < ?4
				   AND start_us < ?1 AND end_us IS NOT NULL AND end_us >= ?1
				 {straddle_group_clause}"
			);
			{
				let mut stmt = conn.prepare_cached(&child_straddle_sql)?;
				fold(stmt.query(params![start, end, &lo, &hi])?)?;
			}
		}

		let mut entries: Vec<(i64, Option<String>, u64, i64)> = buckets
			.into_iter()
			.map(|((slot, group), (count, covered))| (slot, group, count, covered))
			.collect();
		entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.3.cmp(&a.3)));

		entries
			.into_iter()
			.map(|(slot, group, count, covered)| {
				#[allow(clippy::cast_precision_loss)]
				let seconds = covered as f64 / 1_000_000.0;
				Ok(DurationBucket {
					start: from_micros(start + slot * width)?,
					group,
					count,
					seconds,
				})
			})
			.collect()
	}

	/// The stream and time of the earliest record referencing media `hash`.
	pub fn media_owner(&self, hash: &str) -> Result<Option<(StreamId, Timestamp)>> {
		let row: Option<(String, i64)> = self
			.read_conn()
			.prepare_cached(
				"SELECT stream, start_us FROM records WHERE media_hash = ?1 ORDER BY start_us \
				 LIMIT 1",
			)?
			.query_row([hash], |r| Ok((r.get(0)?, r.get(1)?)))
			.optional()?;
		row.map(|(stream, start)| {
			Ok((
				StreamId::new(stream).map_err(|_| StoreError::Corrupt("stream"))?,
				from_micros(start)?,
			))
		})
		.transpose()
	}

	/// Remember a custom stream's spec.
	pub fn register_stream(&self, spec: &quant_core::StreamSpec) -> Result<()> {
		self.conn()
			.prepare_cached(
				"INSERT INTO streams (id, spec) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET \
				 spec = excluded.spec",
			)?
			.execute(params![spec.id.as_str(), serde_json::to_string(spec)?])?;
		Ok(())
	}

	/// Custom stream specs.
	pub fn custom_streams(&self) -> Result<Vec<quant_core::StreamSpec>> {
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached("SELECT spec FROM streams ORDER BY id")?;
		let mut rows = statement.query([])?;
		let mut out = Vec::new();
		while let Some(row) = rows.next()? {
			out.push(serde_json::from_str(row.get_ref(0)?.as_str()?)?);
		}
		Ok(out)
	}

	/// Record that `device` was heard from.
	pub fn touch_device(&self, device: DeviceId, name: &str, platform: &str) -> Result<()> {
		let now = micros(Timestamp::now());
		self.conn()
			.prepare_cached(
				"INSERT INTO devices (id, name, platform, first_seen_us, last_seen_us) VALUES \
				 (?1, ?2, ?3, ?4, ?4)
				 ON CONFLICT (id) DO UPDATE SET name = excluded.name, platform = excluded.platform, \
				 last_seen_us = excluded.last_seen_us",
			)?
			.execute(params![device.0.as_bytes().as_slice(), name, platform, now])?;
		Ok(())
	}

	/// The last recorded `(name, platform)` for `device`, if any.
	pub fn device_info(&self, device: DeviceId) -> Result<Option<(String, String)>> {
		let conn = self.read_conn();
		let mut stmt = conn.prepare_cached("SELECT name, platform FROM devices WHERE id = ?1")?;
		let mut rows = stmt.query(params![device.0.as_bytes().as_slice()])?;
		let Some(row) = rows.next()? else {
			return Ok(None);
		};
		Ok(Some((row.get(0)?, row.get(1)?)))
	}
}

#[cfg(test)]
mod tests {
	use jiff::SignedDuration;
	use quant_core::Family;

	use super::*;
	use crate::test_support::store;

	fn at(minutes: i64) -> Timestamp {
		Timestamp::UNIX_EPOCH
			+ SignedDuration::from_hours(500_000)
			+ SignedDuration::from_mins(minutes)
	}

	fn range(from: i64, to: i64) -> TimeRange {
		TimeRange::new(at(from), at(to)).unwrap()
	}

	fn frame(minute: i64, text: &str) -> Record {
		Record::new("screen.frame".parse().unwrap(), DeviceId::new())
			.starting(at(minute))
			.with_text(text)
			.with("app", "Zed")
	}

	#[test]
	fn stores_and_reads_back_records() {
		let store = store();
		let record = frame(1, "hello world").with_media(MediaRef::of(b"img", "image/jpeg"));
		let report = store.insert_records(std::slice::from_ref(&record)).unwrap();
		assert_eq!(
			report,
			InsertReport {
				stored: 1,
				duplicate: 0
			}
		);
		assert_eq!(store.record(record.id).unwrap(), Some(record.clone()));

		let again = store.insert_records(std::slice::from_ref(&record)).unwrap();
		assert_eq!(
			again,
			InsertReport {
				stored: 0,
				duplicate: 1
			}
		);
	}

	#[test]
	fn queries_respect_range_order_limit_and_selector() {
		let store = store();
		let records: Vec<_> = (0..10).map(|m| frame(m, &format!("frame {m}"))).collect();
		store.insert_records(&records).unwrap();
		let hr = Record::new("health.sleep".parse().unwrap(), DeviceId::new()).starting(at(5));
		store.insert_records(&[hr]).unwrap();

		let found = store
			.records(&RecordQuery::new(
				Selector::family(Family::Screen),
				range(2, 6),
			))
			.unwrap();
		let minutes: Vec<_> = found.iter().map(|r| r.text.clone().unwrap()).collect();
		assert_eq!(minutes, ["frame 5", "frame 4", "frame 3", "frame 2"]);

		let oldest = store
			.records(
				&RecordQuery::new(Selector::all(), range(0, 100))
					.oldest_first()
					.limit(2),
			)
			.unwrap();
		assert_eq!(oldest.len(), 2);
		assert_eq!(oldest[0].text.as_deref(), Some("frame 0"));

		let none = store
			.records(&RecordQuery::new(Selector::default(), range(0, 100)))
			.unwrap();
		assert!(none.is_empty());
	}

	#[test]
	fn spans_overlapping_the_range_start_are_included() {
		let store = store();
		let span = Record::new("apps.focus".parse().unwrap(), DeviceId::new())
			.starting(at(0))
			.ending(at(30));
		store.insert_records(std::slice::from_ref(&span)).unwrap();
		let found = store
			.records(&RecordQuery::new(Selector::all(), range(10, 20)))
			.unwrap();
		assert_eq!(found, vec![span]);
	}

	#[test]
	fn full_text_search_finds_and_snippets() {
		let store = store();
		store
			.insert_records(&[
				frame(1, "Reviewing the quarterly budget with Ada"),
				frame(2, "Lunch order: ramen"),
				frame(3, "Budgeting app — café receipts"),
			])
			.unwrap();
		let query = RecordQuery::new(Selector::all(), range(0, 10)).search("budget*");
		let hits = store.search(&query).unwrap();
		assert_eq!(hits.len(), 2);
		assert!(hits.iter().any(|h| h.snippet.contains("[budget]")));

		let accents = store
			.search(&RecordQuery::new(Selector::all(), range(0, 10)).search("cafe"))
			.unwrap();
		assert_eq!(accents.len(), 1);
	}

	#[test]
	fn search_terms_cannot_inject_fts_syntax() {
		assert_eq!(fts_query("a OR b"), Some("\"a\" \"OR\" \"b\"".into()));
		assert_eq!(fts_query("\"); DROP"), Some("\"DROP\"".into()));
		assert_eq!(fts_query("*** --"), None);
		let store = store();
		store.insert_records(&[frame(1, "NEAR(a b)")]).unwrap();
		let query = RecordQuery::new(Selector::all(), range(0, 10)).search("NEAR( \"x");
		assert!(store.search(&query).is_ok());
	}

	#[test]
	fn overview_and_purge() {
		let store = store();
		store
			.insert_records(&(0..5).map(|m| frame(m, "x")).collect::<Vec<_>>())
			.unwrap();
		let overview = store.overview(&Selector::all(), range(0, 10)).unwrap();
		assert_eq!(overview.len(), 1);
		assert_eq!(overview[0].count, 5);
		assert_eq!(overview[0].first, at(0));

		let (records, ..) = store
			.purge(&Selector::family(Family::Screen), range(0, 3))
			.unwrap();
		assert_eq!(records, 3);
		let left = store
			.records(&RecordQuery::new(Selector::all(), range(0, 10)))
			.unwrap();
		assert_eq!(left.len(), 2);
		let hits = store
			.search(&RecordQuery::new(Selector::all(), range(0, 10)).search("x"))
			.unwrap();
		assert_eq!(hits.len(), 2);
	}

	#[test]
	fn overlapping_purge_takes_spans_that_cross_the_range_edges() {
		let store = store();
		let focus = |from: i64, to: i64| {
			Record::new("apps.focus".parse().unwrap(), DeviceId::new())
				.starting(at(from))
				.ending(at(to))
		};
		let before = focus(0, 5);
		let crossing = focus(5, 15);
		let inside = frame(12, "inside");
		let after = frame(25, "after");
		store
			.insert_records(&[before.clone(), crossing, inside, after.clone()])
			.unwrap();
		let (records, ..) = store
			.purge_overlapping(&Selector::all(), range(10, 20))
			.unwrap();
		assert_eq!(records, 2);
		let mut left: Vec<_> = store
			.records(&RecordQuery::new(Selector::all(), range(0, 30)))
			.unwrap()
			.into_iter()
			.map(|r| r.id)
			.collect();
		left.sort();
		let mut expected = vec![before.id, after.id];
		expected.sort();
		assert_eq!(left, expected);
	}

	#[test]
	fn forgets_single_records_and_their_media_and_text() {
		let store = store();
		let secret =
			frame(1, "my bank password is hunter2").with_media(MediaRef::of(b"img", "image/jpeg"));
		let kept = frame(2, "ordinary page");
		store
			.insert_records(&[secret.clone(), kept.clone()])
			.unwrap();
		let unknown = RecordId::new();
		assert_eq!(store.forget(&[secret.id, unknown]).unwrap(), (1, 0));
		assert_eq!(store.record(secret.id).unwrap(), None);
		assert_eq!(store.record(kept.id).unwrap(), Some(kept));
		let hits = store
			.search(&RecordQuery::new(Selector::all(), range(0, 10)).search("hunter2"))
			.unwrap();
		assert!(hits.is_empty());
		assert_eq!(store.forget(&[]).unwrap(), (0, 0));
	}

	#[test]
	fn forgetting_speech_forgets_the_rewind_audio_under_it() {
		let store = store();
		let chunk = |from: i64| {
			Record::new("audio.buffer".parse().unwrap(), DeviceId::new())
				.starting(at(from))
				.ending(at(from + 1))
		};
		let speech = Record::new("audio.transcript".parse().unwrap(), DeviceId::new())
			.starting(at(10))
			.ending(at(12))
			.with_text("something private");
		let (before, under, after) = (chunk(8), chunk(11), chunk(13));
		store
			.insert_records(&[speech.clone(), before.clone(), under.clone(), after.clone()])
			.unwrap();
		assert_eq!(store.forget(&[speech.id]).unwrap(), (2, 0));
		assert_eq!(store.record(under.id).unwrap(), None);
		assert!(store.record(before.id).unwrap().is_some());
		assert!(store.record(after.id).unwrap().is_some());
	}

	#[test]
	fn forgetting_a_call_forgets_its_clip_and_the_rewind_audio() {
		let store = store();
		let device = DeviceId::new();
		let chunk = |from: i64| {
			Record::new("audio.buffer".parse().unwrap(), device)
				.starting(at(from))
				.ending(at(from + 60))
		};
		let clip = Record::new("audio.clip".parse().unwrap(), device)
			.starting(at(55))
			.ending(at(182))
			.with("title", "Call on Zoom")
			.with_text("Call on Zoom\n\nthe launch slips a week")
			.with_media(MediaRef::of(b"call audio", "audio/mp4"));
		let call = Record::new("comms.call".parse().unwrap(), device)
			.starting(at(60))
			.ending(at(180))
			.with("app", "Zoom")
			.with("clip", serde_json::json!(clip.id));
		let (under, after) = (chunk(120), chunk(400));
		store
			.insert_records(&[call.clone(), clip.clone(), under.clone(), after.clone()])
			.unwrap();
		assert_eq!(store.forget(&[call.id]).unwrap().0, 3);
		assert_eq!(store.record(clip.id).unwrap(), None);
		assert_eq!(store.record(under.id).unwrap(), None);
		assert!(store.record(after.id).unwrap().is_some());
		let hits = store
			.search(&RecordQuery::new(Selector::all(), range(0, 600)).search("launch"))
			.unwrap();
		assert!(hits.is_empty());
	}

	#[test]
	fn replacing_existing_records_never_creates_a_forgotten_one() {
		let store = store();
		let kept = frame(1, "a page");
		store.insert_records(std::slice::from_ref(&kept)).unwrap();
		// A correction to a live record still lands.
		let mut corrected = kept.clone();
		corrected
			.data
			.insert("app".into(), serde_json::json!("Safari"));
		assert_eq!(
			store
				.replace_existing_records(&[corrected.clone()])
				.unwrap(),
			1
		);
		assert_eq!(store.record(kept.id).unwrap(), Some(corrected));
		// Work that read the record before the owner forgot it cannot write
		// it back.
		let mut stale = kept.clone();
		stale.text = Some("written back after the fact".into());
		assert_eq!(store.forget(&[kept.id]).unwrap(), (1, 0));
		assert_eq!(store.replace_existing_records(&[stale]).unwrap(), 0);
		assert_eq!(store.record(kept.id).unwrap(), None);
		assert_eq!(store.replace_existing_records(&[]).unwrap(), 0);
	}

	#[test]
	fn counts_records_per_bucket() {
		let store = store();
		store
			.insert_records(&[
				frame(0, "a"),
				frame(1, "b"),
				frame(65, "c"),
				frame(200, "out"),
			])
			.unwrap();
		let counts = store
			.bucket_counts(
				&Selector::all(),
				range(0, 180),
				jiff::SignedDuration::from_hours(1),
			)
			.unwrap();
		assert_eq!(counts, [2, 1, 0]);
	}

	#[test]
	fn forgetting_a_source_drops_the_summaries_that_quoted_it() {
		let store = store();
		let speech = Record::new("audio.transcript".parse().unwrap(), DeviceId::new())
			.starting(at(10))
			.ending(at(11))
			.with_text("the surprise party is on friday");
		let episode = Record::new("memory.episode".parse().unwrap(), DeviceId(Uuid::nil()))
			.starting(at(0))
			.ending(at(60))
			.with_text("talked about the surprise party")
			.with("derived_from", "audio.transcript");
		store
			.insert_records(&[speech.clone(), episode.clone()])
			.unwrap();
		assert_eq!(store.forget(&[speech.id]).unwrap(), (1, 1));
		assert_eq!(store.record(episode.id).unwrap(), None);
	}

	#[test]
	fn sums_durations_by_group_clipped_to_the_range() {
		let store = store();
		let focus = |from: i64, to: i64, app: &str| {
			Record::new("apps.focus".parse().unwrap(), DeviceId::new())
				.starting(at(from))
				.ending(at(to))
				.with("app", app)
				.with("title", "secret plans")
		};
		store
			.insert_records(&[
				focus(0, 30, "Zed"),
				focus(30, 40, "Safari"),
				focus(40, 90, "Zed"),
			])
			.unwrap();
		let stream: StreamId = "apps.focus".parse().unwrap();
		let buckets = store
			.durations(
				&stream,
				range(10, 70),
				Some("app"),
				jiff::SignedDuration::from_hours(24),
			)
			.unwrap();
		let zed = buckets
			.iter()
			.find(|b| b.group.as_deref() == Some("Zed"))
			.unwrap();
		assert_eq!(zed.count, 2);
		assert!((zed.seconds - 50.0 * 60.0).abs() < 1e-6);
		let safari = buckets
			.iter()
			.find(|b| b.group.as_deref() == Some("Safari"))
			.unwrap();
		assert!((safari.seconds - 600.0).abs() < 1e-6);
		assert!(
			store
				.durations(
					&stream,
					range(0, 1),
					Some("x') OR 1"),
					jiff::SignedDuration::from_hours(1)
				)
				.is_err()
		);
	}

	#[test]
	fn rejects_inverted_spans() {
		let store = store();
		let bad = frame(5, "x").ending(at(1));
		assert!(matches!(
			store.insert_records(&[bad]),
			Err(StoreError::Invalid(_))
		));
	}
}

#[cfg(test)]
mod spool_resource_tests {
	use quant_crypto::VaultKey;

	use super::*;

	#[test]
	fn counts_do_not_read_or_decode_corrupted_payloads() {
		let store = Store::open_in_memory(&VaultKey::generate()).unwrap();
		store
			.insert_records(&[Record::new("apps.focus".parse().unwrap(), DeviceId::new())])
			.unwrap();
		store
			.conn()
			.execute("UPDATE records SET data = 'not JSON'", [])
			.unwrap();
		assert_eq!(store.backlog_counts().unwrap(), (1, 0));
		assert!(store.oldest_records(1).is_err());
	}

	#[test]
	fn bounded_reads_leave_oversized_payloads_in_the_store() {
		let store = Store::open_in_memory(&VaultKey::generate()).unwrap();
		store
			.insert_records(
				&[Record::new("apps.focus".parse().unwrap(), DeviceId::new())
					.with_text("a".repeat(1024))],
			)
			.unwrap();
		assert!(store.oldest_records_bounded(1, 100).is_err());
		assert_eq!(store.backlog_counts().unwrap(), (1, 0));
		assert_eq!(store.oldest_records_bounded(1, 2048).unwrap().len(), 1);
	}
}
