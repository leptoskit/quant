//! Compact binary wire codec for [`IngestSeries`] and [`Series`] payloads.
//!
//! Numeric sensor series are stored as packed little-endian floats (`f32` for
//! non-location streams, `f64` for `location.*`) rather than verbose ASCII JSON
//! floats. Columnar byte-plane shuffling groups IEEE-754 exponent bytes
//! together so HTTP gzip/deflate compresses sensor traffic 10x-20x smaller
//! than JSON while encoding and decoding an order of magnitude faster.

use std::collections::BTreeMap;

use jiff::Timestamp;
use quant_core::DeviceId;
use quant_core::Family;
use quant_core::SeriesBatch;
use quant_core::StreamId;

use crate::Bucket;
use crate::ChannelSummary;
use crate::IngestSeries;
use crate::Series;

/// Media type negotiated for binary series ingest and query payloads.
pub const SERIES_BIN_MIME: &str = "application/vnd.quant.series+bin";

const MAGIC_INGEST: &[u8; 4] = b"QSI1";
const MAGIC_SERIES: &[u8; 4] = b"QSR1";

const ENC_F32_SHUFFLED: u8 = 1;
const ENC_F64_SHUFFLED: u8 = 2;

const OFF_RAW: u8 = 0;
const OFF_DELTA_VARINT: u8 = 1;

const MAX_BATCHES: usize = 10_000;
const MAX_CHANNELS: usize = 256;
const MAX_ROWS_PER_BATCH: usize = 2_000_000;
const MAX_VALUES_PER_BATCH: usize = 4_000_000;
const MAX_BUCKETS: usize = 100_000;

#[allow(clippy::cast_possible_truncation)]
fn push_varint(out: &mut Vec<u8>, mut value: u64) {
	while value >= 0x80 {
		out.push(((value as u8) & 0x7F) | 0x80);
		value >>= 7;
	}
	out.push(value as u8);
}

fn push_str(out: &mut Vec<u8>, s: &str) {
	push_varint(out, s.len() as u64);
	out.extend_from_slice(s.as_bytes());
}

fn push_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
	match s {
		Some(text) => {
			out.push(1);
			push_str(out, text);
		}
		None => out.push(0),
	}
}

fn push_timestamp(out: &mut Vec<u8>, ts: Timestamp) {
	out.extend_from_slice(&ts.as_nanosecond().to_le_bytes());
}

fn encode_batch(out: &mut Vec<u8>, batch: &SeriesBatch) {
	push_str(out, batch.stream.as_str());
	out.extend_from_slice(batch.device.as_bytes());
	push_timestamp(out, batch.start);
	push_varint(out, batch.channels.len() as u64);
	for ch in &batch.channels {
		push_str(out, ch);
	}
	let rows = batch.offsets_ms.len();
	let vals = batch.values.len();
	push_varint(out, rows as u64);
	push_varint(out, vals as u64);

	// Offsets: delta-varint when monotonically non-decreasing.
	let monotonic = batch.offsets_ms.windows(2).all(|w| w[1] >= w[0]);
	if monotonic {
		out.push(OFF_DELTA_VARINT);
		let mut prev = 0u32;
		for &off in &batch.offsets_ms {
			push_varint(out, u64::from(off - prev));
			prev = off;
		}
	} else {
		out.push(OFF_RAW);
		for &off in &batch.offsets_ms {
			out.extend_from_slice(&off.to_le_bytes());
		}
	}

	let use_f64 = batch.stream.family() == Family::Location;
	let width = batch.channels.len();
	let regular = width > 0 && vals == rows.saturating_mul(width);

	if use_f64 {
		out.push(ENC_F64_SHUFFLED);
		let start = out.len();
		out.resize(start + vals * 8, 0);
		let dst = &mut out[start..];
		if regular {
			// Columnar byte-plane shuffle per channel.
			for ch in 0..width {
				let ch_off = ch * rows * 8;
				for r in 0..rows {
					let bytes = batch.values[r * width + ch].to_le_bytes();
					for plane in 0..8 {
						dst[ch_off + plane * rows + r] = bytes[plane];
					}
				}
			}
		} else {
			for (i, &v) in batch.values.iter().enumerate() {
				let bytes = v.to_le_bytes();
				for plane in 0..8 {
					dst[plane * vals + i] = bytes[plane];
				}
			}
		}
	} else {
		out.push(ENC_F32_SHUFFLED);
		let start = out.len();
		out.resize(start + vals * 4, 0);
		let dst = &mut out[start..];
		if regular {
			for ch in 0..width {
				let ch_off = ch * rows * 4;
				for r in 0..rows {
					#[allow(clippy::cast_possible_truncation)]
					let bytes = (batch.values[r * width + ch] as f32).to_le_bytes();
					dst[ch_off + r] = bytes[0];
					dst[ch_off + rows + r] = bytes[1];
					dst[ch_off + 2 * rows + r] = bytes[2];
					dst[ch_off + 3 * rows + r] = bytes[3];
				}
			}
		} else {
			for (i, &v) in batch.values.iter().enumerate() {
				#[allow(clippy::cast_possible_truncation)]
				let bytes = (v as f32).to_le_bytes();
				dst[i] = bytes[0];
				dst[vals + i] = bytes[1];
				dst[2 * vals + i] = bytes[2];
				dst[3 * vals + i] = bytes[3];
			}
		}
	}
}

/// Encode [`IngestSeries`] into the compact binary wire representation.
pub fn encode_ingest_series(req: &IngestSeries) -> Vec<u8> {
	let est: usize = 32
		+ req
			.batches
			.iter()
			.map(|b| 64 + b.offsets_ms.len() * 2 + b.values.len() * 4)
			.sum::<usize>();
	let mut out = Vec::with_capacity(est);
	out.extend_from_slice(MAGIC_INGEST);
	push_opt_str(&mut out, req.device_name.as_deref());
	push_opt_str(&mut out, req.platform.as_deref());
	push_varint(&mut out, req.batches.len() as u64);
	for batch in &req.batches {
		encode_batch(&mut out, batch);
	}
	out
}

/// Encode [`Series`] query response into the compact binary wire
/// representation.
pub fn encode_series_response(resp: &Series) -> Vec<u8> {
	let est: usize = 96
		+ resp.buckets.len() * 64
		+ resp
			.batches
			.iter()
			.map(|b| 64 + b.offsets_ms.len() * 2 + b.values.len() * 4)
			.sum::<usize>();
	let mut out = Vec::with_capacity(est);
	out.extend_from_slice(MAGIC_SERIES);
	push_str(&mut out, resp.stream.as_str());
	push_timestamp(&mut out, resp.from);
	push_timestamp(&mut out, resp.to);
	match resp.bucket_seconds {
		Some(secs) => {
			out.push(1);
			push_varint(&mut out, secs);
		}
		None => out.push(0),
	}
	out.push(u8::from(resp.truncated));
	push_opt_str(&mut out, resp.note.as_deref());

	push_varint(&mut out, resp.buckets.len() as u64);
	for bucket in &resp.buckets {
		push_timestamp(&mut out, bucket.start);
		push_varint(&mut out, bucket.channels.len() as u64);
		for (name, summary) in &bucket.channels {
			push_str(&mut out, name);
			push_varint(&mut out, summary.count);
			out.extend_from_slice(&summary.min.to_le_bytes());
			out.extend_from_slice(&summary.max.to_le_bytes());
			out.extend_from_slice(&summary.mean.to_le_bytes());
		}
	}

	push_varint(&mut out, resp.batches.len() as u64);
	for batch in &resp.batches {
		encode_batch(&mut out, batch);
	}
	out
}

struct Reader<'a> {
	buf: &'a [u8],
	pos: usize,
}

impl<'a> Reader<'a> {
	fn new(buf: &'a [u8]) -> Self {
		Self { buf, pos: 0 }
	}

	fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
		let end = self
			.pos
			.checked_add(n)
			.ok_or_else(|| "binary series overflow".to_owned())?;
		if end > self.buf.len() {
			return Err("truncated binary series payload".to_owned());
		}
		let slice = &self.buf[self.pos..end];
		self.pos = end;
		Ok(slice)
	}

	fn u8(&mut self) -> Result<u8, String> {
		Ok(self.take(1)?[0])
	}

	fn varint(&mut self) -> Result<u64, String> {
		let mut value = 0u64;
		let mut shift = 0u32;
		loop {
			let b = self.u8()?;
			if shift >= 64 || (shift == 63 && b > 1) {
				return Err("invalid varint in binary series".to_owned());
			}
			value |= u64::from(b & 0x7F) << shift;
			if b & 0x80 == 0 {
				return Ok(value);
			}
			shift += 7;
		}
	}

	fn usize(&mut self, max: usize, label: &str) -> Result<usize, String> {
		let raw = self.varint()?;
		let n = usize::try_from(raw).map_err(|_| format!("{label} exceeds usize"))?;
		if n > max {
			return Err(format!("{label} exceeds limit ({max})"));
		}
		Ok(n)
	}

	fn string(&mut self, max_len: usize) -> Result<String, String> {
		let len = self.usize(max_len, "string length")?;
		let bytes = self.take(len)?;
		std::str::from_utf8(bytes)
			.map(ToOwned::to_owned)
			.map_err(|_| "invalid utf-8 in binary series".to_owned())
	}

	fn opt_string(&mut self, max_len: usize) -> Result<Option<String>, String> {
		match self.u8()? {
			0 => Ok(None),
			1 => Ok(Some(self.string(max_len)?)),
			_ => Err("invalid optional string tag".to_owned()),
		}
	}

	fn timestamp(&mut self) -> Result<Timestamp, String> {
		let bytes: [u8; 16] = self
			.take(16)?
			.try_into()
			.map_err(|_| "bad timestamp".to_owned())?;
		Timestamp::from_nanosecond(i128::from_le_bytes(bytes))
			.map_err(|_| "invalid timestamp in binary series".to_owned())
	}

	fn f64(&mut self) -> Result<f64, String> {
		let bytes: [u8; 8] = self.take(8)?.try_into().map_err(|_| "bad f64".to_owned())?;
		Ok(f64::from_le_bytes(bytes))
	}

	fn batch(&mut self) -> Result<SeriesBatch, String> {
		let stream_str = self.string(256)?;
		let stream: StreamId = stream_str
			.parse()
			.map_err(|_| format!("invalid stream id `{stream_str}`"))?;
		let dev_bytes: [u8; 16] = self
			.take(16)?
			.try_into()
			.map_err(|_| "bad device id".to_owned())?;
		let device = DeviceId::from_bytes(dev_bytes);
		let start = self.timestamp()?;

		let ch_count = self.usize(MAX_CHANNELS, "channel count")?;
		let mut channels = Vec::with_capacity(ch_count);
		for _ in 0..ch_count {
			channels.push(self.string(128)?);
		}

		let rows = self.usize(MAX_ROWS_PER_BATCH, "row count")?;
		let vals = self.usize(MAX_VALUES_PER_BATCH, "value count")?;

		let mut offsets_ms = Vec::with_capacity(rows);
		match self.u8()? {
			OFF_DELTA_VARINT => {
				let mut cur = 0u32;
				for _ in 0..rows {
					let delta = u32::try_from(self.varint()?)
						.map_err(|_| "offset delta overflow".to_owned())?;
					cur = cur
						.checked_add(delta)
						.ok_or_else(|| "offset overflow".to_owned())?;
					offsets_ms.push(cur);
				}
			}
			OFF_RAW => {
				let raw = self.take(rows * 4)?;
				for chunk in raw.as_chunks::<4>().0 {
					offsets_ms.push(u32::from_le_bytes(*chunk));
				}
			}
			_ => return Err("unknown offset encoding".to_owned()),
		}

		let enc = self.u8()?;
		let width = channels.len();
		let regular = width > 0 && vals == rows.saturating_mul(width);
		let mut values = vec![0.0f64; vals];
		match enc {
			ENC_F32_SHUFFLED => {
				let raw = self.take(vals * 4)?;
				if regular {
					for ch in 0..width {
						let ch_off = ch * rows * 4;
						let p0 = &raw[ch_off..ch_off + rows];
						let p1 = &raw[ch_off + rows..ch_off + 2 * rows];
						let p2 = &raw[ch_off + 2 * rows..ch_off + 3 * rows];
						let p3 = &raw[ch_off + 3 * rows..ch_off + 4 * rows];
						for r in 0..rows {
							values[r * width + ch] =
								f64::from(f32::from_le_bytes([p0[r], p1[r], p2[r], p3[r]]));
						}
					}
				} else {
					for (i, slot) in values.iter_mut().enumerate() {
						*slot = f64::from(f32::from_le_bytes([
							raw[i],
							raw[vals + i],
							raw[2 * vals + i],
							raw[3 * vals + i],
						]));
					}
				}
			}
			ENC_F64_SHUFFLED => {
				let raw = self.take(vals * 8)?;
				if regular {
					for ch in 0..width {
						let ch_off = ch * rows * 8;
						for r in 0..rows {
							let mut bytes = [0u8; 8];
							for plane in 0..8 {
								bytes[plane] = raw[ch_off + plane * rows + r];
							}
							values[r * width + ch] = f64::from_le_bytes(bytes);
						}
					}
				} else {
					for (i, slot) in values.iter_mut().enumerate() {
						let mut bytes = [0u8; 8];
						for plane in 0..8 {
							bytes[plane] = raw[plane * vals + i];
						}
						*slot = f64::from_le_bytes(bytes);
					}
				}
			}
			_ => return Err("unknown float encoding".to_owned()),
		}

		Ok(SeriesBatch {
			stream,
			device,
			start,
			channels,
			offsets_ms,
			values,
		})
	}
}

/// Decode [`IngestSeries`] from the compact binary wire representation.
pub fn decode_ingest_series(bytes: &[u8]) -> Result<IngestSeries, String> {
	let mut r = Reader::new(bytes);
	if r.take(4)? != MAGIC_INGEST {
		return Err("invalid binary series ingest magic".to_owned());
	}
	let device_name = r.opt_string(256)?;
	let platform = r.opt_string(128)?;
	let count = r.usize(MAX_BATCHES, "batch count")?;
	let mut batches = Vec::with_capacity(count);
	for _ in 0..count {
		batches.push(r.batch()?);
	}
	if r.pos != bytes.len() {
		return Err("trailing bytes in binary series ingest".to_owned());
	}
	Ok(IngestSeries {
		batches,
		device_name,
		platform,
	})
}

/// Decode [`Series`] query response from the compact binary wire
/// representation.
pub fn decode_series_response(bytes: &[u8]) -> Result<Series, String> {
	let mut r = Reader::new(bytes);
	if r.take(4)? != MAGIC_SERIES {
		return Err("invalid binary series response magic".to_owned());
	}
	let stream_str = r.string(256)?;
	let stream: StreamId = stream_str
		.parse()
		.map_err(|_| format!("invalid stream id `{stream_str}`"))?;
	let from = r.timestamp()?;
	let to = r.timestamp()?;
	let bucket_seconds = match r.u8()? {
		0 => None,
		1 => Some(r.varint()?),
		_ => return Err("invalid bucket_seconds tag".to_owned()),
	};
	let truncated = match r.u8()? {
		0 => false,
		1 => true,
		_ => return Err("invalid truncated flag".to_owned()),
	};
	let note = r.opt_string(1024)?;

	let bucket_count = r.usize(MAX_BUCKETS, "bucket count")?;
	let mut buckets = Vec::with_capacity(bucket_count);
	for _ in 0..bucket_count {
		let start = r.timestamp()?;
		let ch_count = r.usize(MAX_CHANNELS, "bucket channel count")?;
		let mut channels = BTreeMap::new();
		for _ in 0..ch_count {
			let name = r.string(128)?;
			let count = r.varint()?;
			let min = r.f64()?;
			let max = r.f64()?;
			let mean = r.f64()?;
			channels.insert(
				name,
				ChannelSummary {
					count,
					min,
					max,
					mean,
				},
			);
		}
		buckets.push(Bucket { start, channels });
	}

	let batch_count = r.usize(MAX_BATCHES, "batch count")?;
	let mut batches = Vec::with_capacity(batch_count);
	for _ in 0..batch_count {
		batches.push(r.batch()?);
	}
	if r.pos != bytes.len() {
		return Err("trailing bytes in binary series response".to_owned());
	}
	Ok(Series {
		stream,
		from,
		to,
		bucket_seconds,
		buckets,
		batches,
		truncated,
		note,
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn ingest_round_trips_f32_and_location_f64() {
		let dev = DeviceId::new();
		let now = Timestamp::now();
		let accel = SeriesBatch {
			stream: "motion.accelerometer".parse().unwrap(),
			device: dev,
			start: now,
			channels: vec!["x".into(), "y".into(), "z".into()],
			offsets_ms: vec![0, 100, 200, 300],
			values: vec![
				0.5, 9.75, -0.25, 1.0, 9.5, 0.0, -0.5, 10.0, 0.25, 0.0, 9.75, 0.5,
			],
		};
		let loc = SeriesBatch {
			stream: "location.fix".parse().unwrap(),
			device: dev,
			start: now,
			channels: vec!["lat".into(), "lon".into()],
			offsets_ms: vec![500, 100], // non-monotonic fallback
			values: vec![51.500_729_199_999_99, -0.124_625_400_000_01, 51.501, -0.125],
		};
		let req = IngestSeries {
			batches: vec![accel, loc],
			device_name: Some("Pixel".into()),
			platform: Some("android".into()),
		};
		let wire = encode_ingest_series(&req);
		let decoded = decode_ingest_series(&wire).unwrap();
		assert_eq!(decoded, req);
	}

	#[test]
	fn series_response_round_trips_raw_and_buckets() {
		let dev = DeviceId::new();
		let now = Timestamp::now();
		let mut channels = BTreeMap::new();
		channels.insert(
			"bpm".into(),
			ChannelSummary {
				count: 60,
				min: 55.0,
				max: 92.0,
				mean: 68.5,
			},
		);
		let resp = Series {
			stream: "health.heart_rate".parse().unwrap(),
			from: now,
			to: now,
			bucket_seconds: Some(60),
			buckets: vec![Bucket {
				start: now,
				channels,
			}],
			batches: vec![SeriesBatch {
				stream: "health.heart_rate".parse().unwrap(),
				device: dev,
				start: now,
				channels: vec!["bpm".into()],
				offsets_ms: vec![0, 1000, 2000],
				values: vec![64.0, 65.5, 67.0],
			}],
			truncated: true,
			note: Some("partial".into()),
		};
		let wire = encode_series_response(&resp);
		let decoded = decode_series_response(&wire).unwrap();
		assert_eq!(decoded, resp);
	}
}
