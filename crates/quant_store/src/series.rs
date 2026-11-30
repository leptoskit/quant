use std::collections::BTreeMap;

use jiff::SignedDuration;
use jiff::Timestamp;
use quant_core::DeviceId;
use quant_core::Family;
use quant_core::SeriesBatch;
use quant_core::StreamId;
use quant_core::TimeRange;
use rusqlite::params;
use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;

use crate::Result;
use crate::Store;
use crate::StoreError;
use crate::from_micros;
use crate::micros;

/// Running statistics for one channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelStats {
	/// Samples seen.
	pub count: u64,
	/// Smallest value.
	pub min: f64,
	/// Largest value.
	pub max: f64,
	/// Sum of values.
	pub sum: f64,
}

impl Default for ChannelStats {
	fn default() -> Self {
		Self {
			count: 0,
			min: f64::INFINITY,
			max: f64::NEG_INFINITY,
			sum: 0.0,
		}
	}
}

impl ChannelStats {
	fn push(&mut self, value: f64) {
		if value.is_finite() {
			self.count += 1;
			self.min = self.min.min(value);
			self.max = self.max.max(value);
			self.sum += value;
		}
	}

	fn merge(&mut self, other: &ChannelStats) {
		self.count += other.count;
		self.min = self.min.min(other.min);
		self.max = self.max.max(other.max);
		self.sum += other.sum;
	}

	/// The mean, if any samples were seen.
	pub fn mean(&self) -> Option<f64> {
		#[allow(clippy::cast_precision_loss)]
		(self.count > 0).then(|| self.sum / self.count as f64)
	}
}

/// Aggregated samples over one time bucket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeriesBucket {
	/// Start of the bucket.
	pub start: Timestamp,
	/// Per-channel statistics, by channel name.
	pub channels: BTreeMap<String, ChannelStats>,
}

const F32: u8 = 1;
const F64: u8 = 2;

/// Location needs f64 to stay accurate to the metre; every other sensor is
/// well inside f32's precision and halves its size.
fn encoding_for(stream: &StreamId) -> u8 {
	if stream.family() == Family::Location {
		F64
	} else {
		F32
	}
}

fn encode(batch: &SeriesBatch) -> Vec<u8> {
	let encoding = encoding_for(&batch.stream);
	let width = if encoding == F64 { 8 } else { 4 };
	let mut body = Vec::with_capacity(1 + batch.offsets_ms.len() * 4 + batch.values.len() * width);
	body.push(encoding);
	for offset in &batch.offsets_ms {
		body.extend_from_slice(&offset.to_le_bytes());
	}
	if encoding == F64 {
		for value in &batch.values {
			body.extend_from_slice(&value.to_le_bytes());
		}
	} else {
		for value in &batch.values {
			#[allow(clippy::cast_possible_truncation)]
			body.extend_from_slice(&(*value as f32).to_le_bytes());
		}
	}
	body
}

fn decode(body: &[u8], rows: usize, channels: usize) -> Result<(Vec<u32>, Vec<f64>)> {
	let corrupt = || StoreError::Corrupt("series body");
	let (&encoding, rest) = body.split_first().ok_or_else(corrupt)?;
	let width = match encoding {
		F32 => 4,
		F64 => 8,
		_ => return Err(corrupt()),
	};
	if rest.len() != rows * 4 + rows * channels * width {
		return Err(corrupt());
	}
	let (offsets_raw, values_raw) = rest.split_at(rows * 4);
	let offsets = offsets_raw
		.as_chunks::<4>()
		.0
		.iter()
		.map(|c| u32::from_le_bytes(*c))
		.collect();
	let values = if encoding == F64 {
		values_raw
			.as_chunks::<8>()
			.0
			.iter()
			.map(|c| f64::from_le_bytes(*c))
			.collect()
	} else {
		values_raw
			.as_chunks::<4>()
			.0
			.iter()
			.map(|c| f64::from(f32::from_le_bytes(*c)))
			.collect()
	};
	Ok((offsets, values))
}

fn stats(batch: &SeriesBatch) -> Vec<ChannelStats> {
	let width = batch.channels.len();
	let mut stats = vec![ChannelStats::default(); width];
	if width == 0 {
		return stats;
	}
	for row in batch.values.chunks_exact(width) {
		for (stat, value) in stats.iter_mut().zip(row) {
			stat.push(*value);
		}
	}
	stats
}

fn insert_one_series(
	stmt: &mut rusqlite::CachedStatement<'_>,
	batch: &SeriesBatch,
) -> Result<bool> {
	batch
		.validate()
		.map_err(|e| StoreError::Invalid(e.to_string()))?;
	if batch.is_empty() {
		return Ok(false);
	}
	let body = encode(batch);
	let channels_json = serde_json::to_string(&batch.channels)?;
	let stats_json = serde_json::to_string(&stats(batch))?;
	let start_us = micros(batch.start);
	let mut hasher = blake3::Hasher::new();
	hasher.update(batch.stream.as_str().as_bytes());
	hasher.update(batch.device.0.as_bytes());
	hasher.update(&start_us.to_le_bytes());
	hasher.update(channels_json.as_bytes());
	hasher.update(&body);
	let changed = stmt.execute(params![
		hasher.finalize().as_bytes().as_slice(),
		batch.stream.as_str(),
		batch.stream.family().as_str(),
		batch.device.0.as_bytes().as_slice(),
		start_us,
		micros(batch.end()),
		i64::try_from(batch.len()).unwrap_or(i64::MAX),
		channels_json,
		stats_json,
		body,
	])?;
	Ok(changed > 0)
}

const INSERT_SERIES_SQL: &str = "INSERT OR IGNORE INTO series (hash, stream, family, device, \
                                 start_us, end_us, rows, channels, stats, body)
                                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)";

/// Stream samples of a straddling batch directly from its raw encoded body into
/// `buckets` without allocating intermediate `Vec<u32>`/`Vec<f64>` vectors or
/// cloning channel names per sample.
#[expect(
	clippy::too_many_arguments,
	reason = "internal zero-alloc decoder loop"
)]
fn accumulate_straddling_body(
	body: &[u8],
	rows: usize,
	batch_start_us: i64,
	channels: &[String],
	range_start_us: i64,
	range_end_us: i64,
	width_us: i64,
	buckets: &mut BTreeMap<i64, BTreeMap<String, ChannelStats>>,
) -> Result<()> {
	let corrupt = || StoreError::Corrupt("series body");
	let (&encoding, rest) = body.split_first().ok_or_else(corrupt)?;
	let sample_width = match encoding {
		F32 => 4usize,
		F64 => 8usize,
		_ => return Err(corrupt()),
	};
	let n_ch = channels.len();
	if rest.len() != rows * 4 + rows * n_ch * sample_width {
		return Err(corrupt());
	}
	let (offsets_raw, values_raw) = rest.split_at(rows * 4);
	let offsets = offsets_raw.as_chunks::<4>().0;
	let row_bytes = n_ch * sample_width;
	for (i, off_bytes) in offsets.iter().enumerate() {
		let t_us = batch_start_us.saturating_add(i64::from(u32::from_le_bytes(*off_bytes)) * 1_000);
		if t_us < range_start_us || t_us >= range_end_us {
			continue;
		}
		let bucket_idx = (t_us - range_start_us).div_euclid(width_us);
		let slot = buckets.entry(bucket_idx).or_default();
		let row_slice = &values_raw[i * row_bytes..(i + 1) * row_bytes];
		if encoding == F64 {
			for (name, chunk) in channels.iter().zip(row_slice.as_chunks::<8>().0) {
				let value = f64::from_le_bytes(*chunk);
				if let Some(stat) = slot.get_mut(name.as_str()) {
					stat.push(value);
				} else {
					let mut stat = ChannelStats::default();
					stat.push(value);
					slot.insert(name.clone(), stat);
				}
			}
		} else {
			for (name, chunk) in channels.iter().zip(row_slice.as_chunks::<4>().0) {
				let value = f64::from(f32::from_le_bytes(*chunk));
				if let Some(stat) = slot.get_mut(name.as_str()) {
					stat.push(value);
				} else {
					let mut stat = ChannelStats::default();
					stat.push(value);
					slot.insert(name.clone(), stat);
				}
			}
		}
	}
	Ok(())
}

impl Store {
	/// Store a series batch. Sending the same batch twice stores it once.
	/// Returns whether it was new.
	pub fn insert_series(&self, batch: &SeriesBatch) -> Result<bool> {
		let conn = self.conn();
		let mut stmt = conn.prepare_cached(INSERT_SERIES_SQL)?;
		insert_one_series(&mut stmt, batch)
	}

	/// Store multiple series batches in a single transaction, returning
	/// `(stored_batches, duplicate_batches, stored_rows)`.
	pub fn insert_series_batch(&self, batches: &[SeriesBatch]) -> Result<(usize, usize, u64)> {
		if batches.is_empty() {
			return Ok((0, 0, 0));
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let mut stored = 0usize;
		let mut duplicate = 0usize;
		let mut rows = 0u64;
		{
			let mut stmt = tx.prepare_cached(INSERT_SERIES_SQL)?;
			for batch in batches {
				if insert_one_series(&mut stmt, batch)? {
					stored += 1;
					rows += batch.len() as u64;
				} else {
					duplicate += 1;
				}
			}
		}
		tx.commit()?;
		Ok((stored, duplicate, rows))
	}

	/// The oldest `limit` series batches with their row numbers, for
	/// draining a spool in order.
	pub fn oldest_series(&self, limit: usize) -> Result<Vec<(i64, SeriesBatch)>> {
		self.oldest_series_bounded(limit, usize::MAX)
	}

	/// Read spool batches with a size check before allocating their payloads.
	pub fn oldest_series_bounded(
		&self,
		limit: usize,
		max_bytes: usize,
	) -> Result<Vec<(i64, SeriesBatch)>> {
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(
			"SELECT rowid, stream, device, start_us, rows, channels, body, length(body) + \
			 octet_length(channels) FROM series ORDER BY rowid LIMIT ?1",
		)?;
		let mut rows_cursor = statement.query([i64::try_from(limit).unwrap_or(i64::MAX)])?;
		let mut out = Vec::new();
		while let Some(row) = rows_cursor.next()? {
			let size: i64 = row.get(7)?;
			if size > i64::try_from(max_bytes).unwrap_or(i64::MAX) {
				return Err(StoreError::Invalid(
					"spool sensor batch exceeds transfer limit".into(),
				));
			}
			let rowid: i64 = row.get(0)?;
			let stream: String = row.get(1)?;
			let device = row.get_ref(2)?.as_blob()?;
			let start_us: i64 = row.get(3)?;
			let nrows = usize::try_from(row.get::<_, i64>(4)?)
				.map_err(|_| StoreError::Corrupt("series rows"))?;
			let channels: Vec<String> = serde_json::from_str(row.get_ref(5)?.as_str()?)?;
			let body = row.get_ref(6)?.as_blob()?;
			let (offsets_ms, values) = decode(body, nrows, channels.len())?;
			out.push((
				rowid,
				SeriesBatch {
					stream: StreamId::new(stream).map_err(|_| StoreError::Corrupt("stream"))?,
					device: DeviceId(
						Uuid::from_slice(device).map_err(|_| StoreError::Corrupt("device"))?,
					),
					start: from_micros(start_us)?,
					channels,
					offsets_ms,
					values,
				},
			));
		}
		Ok(out)
	}

	/// Delete series batches by row number.
	pub fn delete_series_rows(&self, rows: &[i64]) -> Result<()> {
		if rows.is_empty() {
			return Ok(());
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		{
			let mut delete = tx.prepare_cached("DELETE FROM series WHERE rowid = ?1")?;
			for row in rows {
				delete.execute([row])?;
			}
		}
		tx.commit()?;
		Ok(())
	}

	/// Raw samples of `stream` (and its children) in `range`, trimmed to the
	/// range and to at most `max_rows` rows in total. Streams rows from SQLite
	/// and stops reading as soon as `max_rows` is satisfied.
	pub fn series(
		&self,
		stream: &StreamId,
		range: TimeRange,
		max_rows: usize,
	) -> Result<Vec<SeriesBatch>> {
		if max_rows == 0 {
			return Ok(Vec::new());
		}
		let (lo, hi) = crate::stream_prefix_bounds(stream.as_str());
		let range_start_us = micros(range.start);
		let range_end_us = micros(range.end);
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(
			"SELECT stream, device, start_us, end_us, rows, channels, body FROM series
			 WHERE (stream = ?1 OR (stream >= ?2 AND stream < ?3)) AND start_us < ?4 AND end_us >= ?5
			 ORDER BY start_us",
		)?;
		let mut rows_cursor = statement.query(params![
			stream.as_str(),
			lo,
			hi,
			range_end_us,
			range_start_us
		])?;
		let mut out = Vec::new();
		let mut budget = max_rows;
		while budget > 0 {
			let Some(row) = rows_cursor.next()? else {
				break;
			};
			let batch_stream: String = row.get(0)?;
			let device = row.get_ref(1)?.as_blob()?;
			let start_us: i64 = row.get(2)?;
			let end_us: i64 = row.get(3)?;
			let nrows = usize::try_from(row.get::<_, i64>(4)?)
				.map_err(|_| StoreError::Corrupt("series rows"))?;
			let channels: Vec<String> = serde_json::from_str(row.get_ref(5)?.as_str()?)?;
			let body = row.get_ref(6)?.as_blob()?;
			let width = channels.len();
			let (offsets_ms, values) = decode(body, nrows, width)?;
			let parsed_stream =
				StreamId::new(batch_stream).map_err(|_| StoreError::Corrupt("stream"))?;
			let parsed_device =
				DeviceId(Uuid::from_slice(device).map_err(|_| StoreError::Corrupt("device"))?);
			let parsed_start = from_micros(start_us)?;

			// Fast path: whole batch fits inside range and within remaining
			// budget.
			if start_us >= range_start_us && end_us < range_end_us && nrows <= budget {
				budget -= nrows;
				if nrows > 0 {
					out.push(SeriesBatch {
						stream: parsed_stream,
						device: parsed_device,
						start: parsed_start,
						channels,
						offsets_ms,
						values,
					});
				}
				continue;
			}

			let mut trimmed_offsets = Vec::with_capacity(nrows.min(budget));
			let mut trimmed_values = Vec::with_capacity(nrows.min(budget) * width);
			for (i, &off_ms) in offsets_ms.iter().enumerate() {
				if budget == 0 {
					break;
				}
				let t_us = start_us.saturating_add(i64::from(off_ms) * 1_000);
				if t_us >= range_start_us && t_us < range_end_us {
					trimmed_offsets.push(off_ms);
					trimmed_values.extend_from_slice(&values[i * width..(i + 1) * width]);
					budget -= 1;
				}
			}
			if !trimmed_offsets.is_empty() {
				out.push(SeriesBatch {
					stream: parsed_stream,
					device: parsed_device,
					start: parsed_start,
					channels,
					offsets_ms: trimmed_offsets,
					values: trimmed_values,
				});
			}
		}
		Ok(out)
	}

	/// Statistics of `stream` in `range`, in buckets of `bucket` width. A
	/// batch that falls wholly inside one bucket is summarised from its stored
	/// statistics without fetching or decoding its sample blob.
	pub fn series_summary(
		&self,
		stream: &StreamId,
		range: TimeRange,
		bucket: SignedDuration,
	) -> Result<Vec<SeriesBucket>> {
		let width = micros_of(bucket).max(1_000_000);
		let origin = micros(range.start);
		let range_end = micros(range.end);
		let (lo, hi) = crate::stream_prefix_bounds(stream.as_str());
		let mut buckets: BTreeMap<i64, BTreeMap<String, ChannelStats>> = BTreeMap::new();

		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(
			"SELECT start_us, end_us, rows, channels, stats,
			 CASE WHEN start_us < ?5 OR end_us >= ?4 OR ((start_us - ?5) / ?6) != ((end_us - ?5) / ?6)
			      THEN body ELSE x'' END
			 FROM series
			 WHERE (stream = ?1 OR (stream >= ?2 AND stream < ?3)) AND start_us < ?4 AND end_us >= ?5
			 ORDER BY start_us",
		)?;
		let mut rows_cursor =
			statement.query(params![stream.as_str(), lo, hi, range_end, origin, width])?;
		while let Some(row) = rows_cursor.next()? {
			let start_us: i64 = row.get(0)?;
			let end_us: i64 = row.get(1)?;
			let nrows = usize::try_from(row.get::<_, i64>(2)?)
				.map_err(|_| StoreError::Corrupt("series rows"))?;
			let channels: Vec<String> = serde_json::from_str(row.get_ref(3)?.as_str()?)?;
			let straddles = start_us < origin
				|| end_us >= range_end
				|| (start_us - origin).div_euclid(width) != (end_us - origin).div_euclid(width);
			if straddles {
				let body = row.get_ref(5)?.as_blob()?;
				accumulate_straddling_body(
					body,
					nrows,
					start_us,
					&channels,
					origin,
					range_end,
					width,
					&mut buckets,
				)?;
			} else {
				let batch_stats: Vec<ChannelStats> =
					serde_json::from_str(row.get_ref(4)?.as_str()?)?;
				let slot = buckets
					.entry((start_us - origin).div_euclid(width))
					.or_default();
				for (name, stat) in channels.iter().zip(&batch_stats) {
					if let Some(existing) = slot.get_mut(name.as_str()) {
						existing.merge(stat);
					} else {
						slot.insert(name.clone(), *stat);
					}
				}
			}
		}

		buckets
			.into_iter()
			.map(|(i, channels)| {
				Ok(SeriesBucket {
					start: from_micros(origin + i * width)?,
					channels,
				})
			})
			.collect()
	}
}

fn micros_of(duration: SignedDuration) -> i64 {
	i64::try_from(duration.as_micros()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::test_support::store;

	fn at(seconds: i64) -> Timestamp {
		Timestamp::UNIX_EPOCH
			+ SignedDuration::from_hours(500_000)
			+ SignedDuration::from_secs(seconds)
	}

	fn heart_rate(start: i64, bpm: &[f64]) -> SeriesBatch {
		SeriesBatch {
			stream: "health.heart_rate".parse().unwrap(),
			device: DeviceId(Uuid::nil()),
			start: at(start),
			channels: vec!["bpm".into()],
			offsets_ms: (0..bpm.len())
				.map(|i| u32::try_from(i).unwrap() * 1000)
				.collect(),
			values: bpm.to_vec(),
		}
	}

	#[test]
	fn bounded_spool_reads_reject_large_series_without_deleting_them() {
		let store = store();
		store.insert_series(&heart_rate(0, &[60.0; 1000])).unwrap();
		assert!(store.oldest_series_bounded(1, 100).is_err());
		assert_eq!(store.backlog_counts().unwrap(), (0, 1));
		assert_eq!(
			store.oldest_series_bounded(1, 16_384).unwrap()[0].1.len(),
			1000
		);
	}

	#[test]
	fn stores_once_and_reads_back_within_range() {
		let store = store();
		let batch = heart_rate(0, &[60.0, 61.0, 62.0, 63.0, 64.0]);
		assert!(store.insert_series(&batch).unwrap());
		assert!(!store.insert_series(&batch).unwrap());

		let range = TimeRange::new(at(1), at(4)).unwrap();
		let back = store.series(&batch.stream, range, 100).unwrap();
		assert_eq!(back.len(), 1);
		assert_eq!(back[0].values, vec![61.0, 62.0, 63.0]);
		assert_eq!(back[0].offsets_ms, vec![1000, 2000, 3000]);

		let capped = store.series(&batch.stream, range, 2).unwrap();
		assert_eq!(capped[0].values.len(), 2);
	}

	#[test]
	fn location_keeps_full_precision() {
		let store = store();
		let fix = SeriesBatch {
			stream: "location.fix".parse().unwrap(),
			device: DeviceId(Uuid::nil()),
			start: at(0),
			channels: vec!["lat".into(), "lon".into()],
			offsets_ms: vec![0],
			values: vec![51.507_351_234, -0.127_758_987],
		};
		store.insert_series(&fix).unwrap();
		let range = TimeRange::new(at(0), at(10)).unwrap();
		let back = store.series(&fix.stream, range, 10).unwrap();
		assert_eq!(back[0].values, fix.values);
	}

	#[test]
	fn summaries_bucket_and_match_raw_statistics() {
		let store = store();
		// Two batches inside the first minute (fast path), one straddling the
		// minute boundary (decoded path).
		store.insert_series(&heart_rate(0, &[60.0, 70.0])).unwrap();
		store.insert_series(&heart_rate(10, &[80.0])).unwrap();
		store
			.insert_series(&heart_rate(59, &[90.0, 100.0]))
			.unwrap();
		let range = TimeRange::new(at(0), at(120)).unwrap();
		let buckets = store
			.series_summary(
				&"health.heart_rate".parse().unwrap(),
				range,
				SignedDuration::from_mins(1),
			)
			.unwrap();
		assert_eq!(buckets.len(), 2);
		let first = &buckets[0].channels["bpm"];
		assert_eq!((first.count, first.min, first.max), (4, 60.0, 90.0));
		assert_eq!(first.mean(), Some(75.0));
		let second = &buckets[1].channels["bpm"];
		assert_eq!((second.count, second.min), (1, 100.0));
		assert_eq!(buckets[1].start, at(60));
	}

	#[test]
	fn rejects_ragged_batches() {
		let store = store();
		let mut bad = heart_rate(0, &[60.0]);
		bad.values.push(1.0);
		assert!(matches!(
			store.insert_series(&bad),
			Err(StoreError::Invalid(_))
		));
	}
}
