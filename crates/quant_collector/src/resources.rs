//! Admission limits keep one upload allocation independent of backlog size.

use std::io;
use std::io::Write;

use quant_core::Record;
use quant_core::SeriesBatch;
use quant_core::SinkError;

/// Largest phone media item. Default five-minute 24 kbps audio is about 0.9 MB.
pub const MAX_MEDIA_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_RECORD_BYTES: usize = 64 * 1024;
pub(crate) const MAX_SERIES_BYTES: usize = 256 * 1024;

struct Counter(usize);

impl Write for Counter {
	fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
		self.0 = self.0.saturating_add(bytes.len());
		if self.0 > MAX_RECORD_BYTES {
			return Err(io::Error::other("phone record exceeds 64 KiB"));
		}
		Ok(bytes.len())
	}

	fn flush(&mut self) -> io::Result<()> {
		Ok(())
	}
}

/// Conservative upper bound on the JSON-encoded size of `record`. Returns
/// `true` only when `record` is guaranteed to encode under `MAX_RECORD_BYTES`
/// (64 KiB) even under worst-case `\uXXXX` escaping.
fn record_fits_fast(record: &Record) -> bool {
	// Fixed fields (`id`, `stream`, `device`, `start`, `end`, `media`, keys)
	// take well under 1 KiB for normal records; add a generous 2 KiB margin.
	let mut bound: usize = 2048;
	if let Some(text) = &record.text {
		bound = bound.saturating_add(text.len().saturating_mul(6));
		if bound > MAX_RECORD_BYTES {
			return false;
		}
	}
	if let Some(media) = &record.media {
		bound = bound.saturating_add((media.hash.len() + media.mime.len()).saturating_mul(6));
		if bound > MAX_RECORD_BYTES {
			return false;
		}
	}
	for (k, v) in &record.data {
		let v_bound = match v {
			serde_json::Value::Null | serde_json::Value::Bool(_) => 8,
			serde_json::Value::Number(_) => 32,
			serde_json::Value::String(s) => s.len().saturating_mul(6).saturating_add(4),
			serde_json::Value::Array(_) | serde_json::Value::Object(_) => return false,
		};
		bound = bound.saturating_add(k.len().saturating_mul(6) + v_bound + 8);
		if bound > MAX_RECORD_BYTES {
			return false;
		}
	}
	true
}

pub(crate) fn check_record(record: &Record) -> Result<(), SinkError> {
	if record_fits_fast(record) {
		return Ok(());
	}
	// Count encoded bytes without constructing another large JSON buffer.
	serde_json::to_writer(Counter(0), record).map_err(SinkError::from_display)
}

pub(crate) fn check_series(batch: &SeriesBatch) -> Result<(), SinkError> {
	if batch.values.len() > 16_384
		|| batch.offsets_ms.len() > 16_384
		|| batch.channels.len() > 32
		|| batch.channels.iter().any(|name| name.len() > 64)
	{
		return Err(SinkError::from_display(
			"phone sensor batch is too large; flush smaller batches",
		));
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use quant_core::DeviceId;
	use quant_core::Sink;
	use quant_crypto::VaultKey;

	use super::*;
	use crate::Spool;

	#[test]
	fn oversized_capture_payloads_are_rejected_before_storage() {
		let dir = tempfile::tempdir().unwrap();
		let spool = Spool::open(dir.path(), &VaultKey::generate()).unwrap();
		let record = Record::new("apps.focus".parse().unwrap(), DeviceId::new())
			.with_text("a".repeat(MAX_RECORD_BYTES));
		assert!(spool.record(record).is_err());
		let batch = SeriesBatch {
			stream: "motion.orientation".parse().unwrap(),
			device: DeviceId::new(),
			start: jiff::Timestamp::now(),
			channels: vec!["pitch".into()],
			offsets_ms: vec![0; 16_385],
			values: vec![0.0; 16_385],
		};
		assert!(spool.series(batch).is_err());
		assert_eq!(spool.pending().unwrap(), crate::Pending::default());
	}
}
