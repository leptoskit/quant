//! Embedding vectors for records and claims, and the vector search built on
//! them.
//!
//! Vectors are stored per embedding `space`: a short hash of the embedding
//! model, its dimensions, and the chunking version, so switching models
//! re-embeds everything into a fresh space instead of mixing vectors. A
//! vector is a run of little-endian f32s, L2-normalised, and is never served
//! to clients: it is only ever compared on this machine.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::collections::HashMap;
use std::hash::Hash;

use quant_core::Claim;
use quant_core::Record;
use quant_core::RecordId;
use rusqlite::OptionalExtension;
use rusqlite::params_from_iter;
use rusqlite::types::Value;

use crate::ClaimFilter;
use crate::RecordQuery;
use crate::Result;
use crate::SearchHit;
use crate::Selector;
use crate::Store;
use crate::claims::COLUMNS as CLAIM_COLUMNS;
use crate::claims::attach_evidence;
use crate::claims::claim_from_row;
use crate::claims::filter_sql;
use crate::records::COLUMNS;
use crate::records::record_from_row;

/// Fuse two ranked lists of items with reciprocal rank fusion: an item's
/// fused score is the sum of `1 / (k + rank)` over the lists that rank it,
/// ranks counting from one, best first. The result is sorted by fused score
/// descending; ties keep the smaller item first so the order is
/// deterministic.
pub fn rrf_fuse<T: Ord + Hash + Clone>(a: &[T], b: &[T], k: u32) -> Vec<(T, f64)> {
	let mut scores: HashMap<T, f64> = HashMap::with_capacity(a.len() + b.len());
	for (index, item) in a.iter().enumerate() {
		*scores.entry(item.clone()).or_default() += 1.0 / (f64::from(k) + index as f64 + 1.0);
	}
	for (index, item) in b.iter().enumerate() {
		*scores.entry(item.clone()).or_default() += 1.0 / (f64::from(k) + index as f64 + 1.0);
	}
	let mut fused: Vec<(T, f64)> = scores.into_iter().collect();
	fused.sort_unstable_by(|(a, sa), (b, sb)| sb.total_cmp(sa).then_with(|| a.cmp(b)));
	fused
}

/// A short hash naming one embedding space: the model, its dimensions, and
/// the chunking version that produced the texts. Two vaults share a space
/// only when they embed the same texts the same way; changing any of the
/// three starts a fresh space.
pub fn space_hash(model: &str, dims: usize, chunking: u32) -> String {
	let mut hasher = blake3::Hasher::new_derive_key("quant embedding space v1");
	hasher.update(model.as_bytes());
	hasher.update(&[0]);
	hasher.update(dims.to_string().as_bytes());
	hasher.update(&[0]);
	hasher.update(chunking.to_string().as_bytes());
	let mut hex = hasher.finalize().to_hex().to_string();
	hex.truncate(16);
	hex
}

/// The L2 norm of `vector`.
pub fn l2_norm(vector: &[f32]) -> f32 {
	let mut acc = [0.0_f32; 8];
	let (chunks, rem) = vector.as_chunks::<8>();
	for c in chunks {
		for k in 0..8 {
			acc[k] += c[k] * c[k];
		}
	}
	let mut sum = (acc[0] + acc[1]) + (acc[2] + acc[3]) + (acc[4] + acc[5]) + (acc[6] + acc[7]);
	for &x in rem {
		sum += x * x;
	}
	sum.sqrt()
}

/// Scale `vector` in place to unit L2 length. A zero-length vector stays as
/// it is.
pub fn l2_normalize(vector: &mut [f32]) {
	let norm = l2_norm(vector);
	if norm > 0.0 && norm.is_finite() {
		let inv = 1.0 / norm;
		for value in vector {
			*value *= inv;
		}
	}
}

/// The cosine similarity of two vectors, in `-1..=1`. Vectors of different
/// lengths compare only their shared prefix; a zero-length side scores 0.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
	let len = a.len().min(b.len());
	let (a_chunks, a_rem) = a[..len].as_chunks::<8>();
	let (b_chunks, b_rem) = b[..len].as_chunks::<8>();
	let mut dot = [0.0_f32; 8];
	let mut aa = [0.0_f32; 8];
	let mut bb = [0.0_f32; 8];
	for (ac, bc) in a_chunks.iter().zip(b_chunks.iter()) {
		for k in 0..8 {
			dot[k] += ac[k] * bc[k];
			aa[k] += ac[k] * ac[k];
			bb[k] += bc[k] * bc[k];
		}
	}
	let mut dot_sum = (dot[0] + dot[1]) + (dot[2] + dot[3]) + (dot[4] + dot[5]) + (dot[6] + dot[7]);
	let mut aa_sum = (aa[0] + aa[1]) + (aa[2] + aa[3]) + (aa[4] + aa[5]) + (aa[6] + aa[7]);
	let mut bb_sum = (bb[0] + bb[1]) + (bb[2] + bb[3]) + (bb[4] + bb[5]) + (bb[6] + bb[7]);
	for (&x, &y) in a_rem.iter().zip(b_rem.iter()) {
		dot_sum += x * y;
		aa_sum += x * x;
		bb_sum += y * y;
	}
	if aa_sum == 0.0 || bb_sum == 0.0 {
		0.0
	} else {
		dot_sum / (aa_sum.sqrt() * bb_sum.sqrt())
	}
}

/// Zero-allocation, auto-vectorizable cosine similarity between an already
/// unit-normalized query vector and a borrowed little-endian `f32` SQLite blob.
#[inline]
fn cosine_unit_vs_blob(unit_query: &[f32], query_nonzero: bool, blob: &[u8]) -> f32 {
	if !query_nonzero || blob.len() % 4 != 0 {
		return 0.0;
	}
	let dims = unit_query.len().min(blob.len() / 4);
	if dims == 0 {
		return 0.0;
	}
	let q = &unit_query[..dims];
	let (q_chunks, q_rem) = q.as_chunks::<8>();
	let (b_chunks, b_rem) = blob[..dims * 4].as_chunks::<32>();

	let mut dot = [0.0_f32; 8];
	let mut bb = [0.0_f32; 8];
	for (qc, bc) in q_chunks.iter().zip(b_chunks.iter()) {
		let floats = bc.as_chunks::<4>().0;
		for k in 0..8 {
			let y = f32::from_le_bytes(floats[k]);
			dot[k] += qc[k] * y;
			bb[k] += y * y;
		}
	}
	let mut dot_sum = (dot[0] + dot[1]) + (dot[2] + dot[3]) + (dot[4] + dot[5]) + (dot[6] + dot[7]);
	let mut bb_sum = (bb[0] + bb[1]) + (bb[2] + bb[3]) + (bb[4] + bb[5]) + (bb[6] + bb[7]);
	for (&x, bytes) in q_rem.iter().zip(b_rem.as_chunks::<4>().0) {
		let y = f32::from_le_bytes(*bytes);
		dot_sum += x * y;
		bb_sum += y * y;
	}
	if bb_sum == 0.0 {
		0.0
	} else {
		dot_sum / bb_sum.sqrt()
	}
}

/// Encode `vector` as little-endian f32 bytes, the on-disk form.
pub fn vector_to_bytes(vector: &[f32]) -> Vec<u8> {
	let mut out = Vec::with_capacity(vector.len() * 4);
	for value in vector {
		out.extend_from_slice(&value.to_le_bytes());
	}
	out
}

/// Decode little-endian f32 bytes back into a vector. A byte length that is
/// not a multiple of four decodes as an empty vector.
pub fn vector_from_bytes(bytes: &[u8]) -> Vec<f32> {
	if bytes.len() % 4 != 0 {
		return Vec::new();
	}
	bytes
		.as_chunks::<4>()
		.0
		.iter()
		.map(|chunk| f32::from_le_bytes(*chunk))
		.collect()
}

/// Min-heap element keeping the *worst* of the top-K at the top so we can
/// evict in O(log K) without allocating a full candidate vector.
#[derive(Clone, Copy)]
struct TopCandidate {
	score: f32,
	start_us: i64,
	rowid: i64,
}

impl PartialEq for TopCandidate {
	fn eq(&self, other: &Self) -> bool {
		self.score.to_bits() == other.score.to_bits()
			&& self.start_us == other.start_us
			&& self.rowid == other.rowid
	}
}

impl Eq for TopCandidate {}

impl PartialOrd for TopCandidate {
	fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
		Some(self.cmp(other))
	}
}

impl Ord for TopCandidate {
	fn cmp(&self, other: &Self) -> Ordering {
		// Reversed so BinaryHeap (a max-heap) pops the lowest-ranked item
		// first.
		other
			.score
			.total_cmp(&self.score)
			.then_with(|| other.start_us.cmp(&self.start_us))
			.then_with(|| other.rowid.cmp(&self.rowid))
	}
}

fn prepare_unit_query(vector: &[f32]) -> (Vec<f32>, bool) {
	let norm = l2_norm(vector);
	if norm > 0.0 && norm.is_finite() {
		let inv = 1.0 / norm;
		(vector.iter().map(|&x| x * inv).collect(), true)
	} else {
		(Vec::new(), false)
	}
}

impl Store {
	/// Records with text and no embedding in `space`, oldest first, at most
	/// `limit`. Uses a monotonic per-`(space, selector)` rowid floor to skip
	/// already-embedded prefixes in O(log N) instead of rescanning the table.
	pub fn pending_embeddings(
		&self,
		space: &str,
		selector: &Selector,
		limit: usize,
	) -> Result<Vec<(i64, String)>> {
		if selector.is_empty() || limit == 0 {
			return Ok(Vec::new());
		}
		let sel_key = selector.cache_key();
		let floor = {
			let cache = self
				.pending_floor
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner);
			let specific = cache
				.get(&(space.to_owned(), sel_key.clone()))
				.copied()
				.unwrap_or(0);
			let global = cache
				.get(&(space.to_owned(), "*".to_owned()))
				.copied()
				.unwrap_or(0);
			specific.max(global)
		};
		let mut params: Vec<Value> = vec![space.to_owned().into(), floor.into()];
		let condition = selector.sql("r.", &mut params);
		params.push(i64::try_from(limit).unwrap_or(i64::MAX).into());
		let limit_index = params.len();
		let sql = format!(
			"SELECT r.rowid, r.text FROM records r
			 WHERE r.rowid >= ?2 AND r.text IS NOT NULL
			 AND NOT EXISTS (SELECT 1 FROM embeddings e WHERE e.record = r.rowid AND e.space = ?1)
			 AND {condition}
			 ORDER BY r.rowid LIMIT ?{limit_index}"
		);
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(&sql)?;
		let rows: Vec<(i64, String)> = statement
			.query_map(params_from_iter(params), |row| {
				Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
			})?
			.collect::<rusqlite::Result<_>>()?;

		// Advance monotonic floor: rowids strictly before the first unembedded
		// row (or past max(rowid) when empty) can never become unembedded later
		// because record rowids increase monotonically on insert.
		let next_floor = if let Some(&(first_rowid, _)) = rows.first() {
			first_rowid
		} else {
			let max_rowid: i64 = conn
				.prepare_cached("SELECT coalesce(max(rowid), 0) FROM records")?
				.query_row([], |r| r.get(0))?;
			max_rowid.saturating_add(1)
		};
		if next_floor > floor {
			let mut cache = self
				.pending_floor
				.lock()
				.unwrap_or_else(std::sync::PoisonError::into_inner);
			let entry = cache.entry((space.to_owned(), sel_key)).or_insert(0);
			if next_floor > *entry {
				*entry = next_floor;
			}
		}
		Ok(rows)
	}

	/// Store the embedding vector of record `rowid` in `space`, replacing
	/// any earlier one.
	pub fn set_embedding(&self, space: &str, rowid: i64, bytes: &[u8]) -> Result<()> {
		self.conn()
			.prepare_cached(
				"INSERT INTO embeddings (record, space, vector) VALUES (?1, ?2, ?3)
				 ON CONFLICT (record, space) DO UPDATE SET vector = excluded.vector",
			)?
			.execute(rusqlite::params![rowid, space, bytes])?;
		Ok(())
	}

	/// Store a batch of record embeddings in `space` inside a single
	/// transaction.
	pub fn set_embeddings_batch(&self, space: &str, items: &[(i64, Vec<u8>)]) -> Result<()> {
		if items.is_empty() {
			return Ok(());
		}
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		{
			let mut stmt = tx.prepare_cached(
				"INSERT INTO embeddings (record, space, vector) VALUES (?1, ?2, ?3)
				 ON CONFLICT (record, space) DO UPDATE SET vector = excluded.vector",
			)?;
			for (rowid, bytes) in items {
				stmt.execute(rusqlite::params![rowid, space, bytes.as_slice()])?;
			}
		}
		tx.commit()?;
		Ok(())
	}

	/// Store the embedding vector of claim `rowid` in `space`, replacing
	/// any earlier one.
	pub fn set_claim_embedding(&self, space: &str, rowid: i64, bytes: &[u8]) -> Result<()> {
		self.conn()
			.prepare_cached(
				"INSERT INTO claim_embeddings (claim, space, vector) VALUES (?1, ?2, ?3)
				 ON CONFLICT (claim, space) DO UPDATE SET vector = excluded.vector",
			)?
			.execute(rusqlite::params![rowid, space, bytes])?;
		Ok(())
	}

	/// Whether any record embedding exists in `space`.
	pub fn has_embeddings(&self, space: &str) -> Result<bool> {
		Ok(self
			.read_conn()
			.prepare_cached("SELECT 1 FROM embeddings WHERE space = ?1 LIMIT 1")?
			.query_row([space], |_| Ok(()))
			.optional()?
			.is_some())
	}

	/// Whether any claim embedding exists in `space`.
	pub fn has_claim_embeddings(&self, space: &str) -> Result<bool> {
		Ok(self
			.read_conn()
			.prepare_cached("SELECT 1 FROM claim_embeddings WHERE space = ?1 LIMIT 1")?
			.query_row([space], |_| Ok(()))
			.optional()?
			.is_some())
	}

	/// Records most similar to `vector` in `space`, within `query`'s
	/// selector and range, best first. Streams blobs directly from SQLite
	/// without allocating per-vector `Vec<u8>`/`Vec<f32>` buffers and loads
	/// only the top-K winning records in one batched query.
	pub fn similar(
		&self,
		query: &RecordQuery,
		space: &str,
		vector: &[f32],
	) -> Result<Vec<SearchHit>> {
		if query.selector.is_empty() || query.limit == 0 {
			return Ok(Vec::new());
		}
		let (unit_q, nonzero) = prepare_unit_query(vector);
		let mut params: Vec<Value> = vec![
			space.to_owned().into(),
			crate::micros(query.range.end).into(),
			crate::micros(query.range.start).into(),
			crate::micros(query.range.start).into(),
		];
		let selector = query.selector.sql("r.", &mut params);
		params.push(2_000_i64.into());
		let limit_index = params.len();
		// Sort only lightweight (rowid, start_us) pairs inside SQLite before
		// joining e.vector so the temp sorter never copies megabytes of BLOBs.
		let sql = format!(
			"WITH top AS (
				SELECT r.rowid, r.start_us FROM embeddings e JOIN records r ON r.rowid = e.record
				WHERE e.space = ?1 AND r.start_us < ?2
				  AND (r.start_us >= ?3 OR (r.end_us IS NOT NULL AND r.end_us > ?4))
				  AND {selector}
				ORDER BY r.start_us DESC LIMIT ?{limit_index}
			 )
			 SELECT top.rowid, top.start_us, e.vector
			 FROM top JOIN embeddings e ON e.record = top.rowid AND e.space = ?1"
		);
		let conn = self.read_conn();
		let mut heap: BinaryHeap<TopCandidate> = BinaryHeap::with_capacity(query.limit + 1);
		{
			let mut statement = conn.prepare_cached(&sql)?;
			let mut rows = statement.query(params_from_iter(params))?;
			while let Some(row) = rows.next()? {
				let rowid: i64 = row.get(0)?;
				let start_us: i64 = row.get(1)?;
				let blob = row.get_ref(2)?.as_blob()?;
				let score = cosine_unit_vs_blob(&unit_q, nonzero, blob);
				let candidate = TopCandidate {
					score,
					start_us,
					rowid,
				};
				if heap.len() < query.limit {
					heap.push(candidate);
				} else if let Some(worst) = heap.peek()
					&& candidate < *worst
				{
					heap.pop();
					heap.push(candidate);
				}
			}
		}
		if heap.is_empty() {
			return Ok(Vec::new());
		}
		let mut winners = heap.into_vec();
		winners.sort_unstable();

		let placeholders = vec!["?"; winners.len()].join(", ");
		let fetch_sql =
			format!("SELECT {COLUMNS}, r.rowid FROM records r WHERE r.rowid IN ({placeholders})");
		let rowids: Vec<i64> = winners.iter().map(|c| c.rowid).collect();
		let mut by_rowid: HashMap<i64, Record> = HashMap::with_capacity(winners.len());
		{
			let mut stmt = conn.prepare(&fetch_sql)?;
			let mut rows = stmt.query(params_from_iter(rowids))?;
			while let Some(row) = rows.next()? {
				let record = record_from_row(row)??;
				let rowid: i64 = row.get(10)?;
				by_rowid.insert(rowid, record);
			}
		}

		let mut hits = Vec::with_capacity(winners.len());
		for winner in winners {
			if let Some(record) = by_rowid.remove(&winner.rowid) {
				hits.push(SearchHit {
					record,
					snippet: String::new(),
					rank: 0.0,
				});
			}
		}
		Ok(hits)
	}

	/// Hybrid search: keyword matches and vector matches over `query`,
	/// fused with reciprocal rank fusion. Keyword hits keep their snippets;
	/// vector hits have none. The result is at most `query.limit` records,
	/// best first.
	pub fn hybrid(
		&self,
		query: &RecordQuery,
		space: &str,
		vector: &[f32],
	) -> Result<Vec<SearchHit>> {
		let keyword = self.search(query)?;
		let similar = self.similar(query, space, vector)?;
		if keyword.is_empty() {
			return Ok(similar);
		}
		if similar.is_empty() {
			return Ok(keyword);
		}
		let keyword_ids: Vec<RecordId> = keyword.iter().map(|hit| hit.record.id).collect();
		let similar_ids: Vec<RecordId> = similar.iter().map(|hit| hit.record.id).collect();
		let mut keyword_map: HashMap<RecordId, SearchHit> = keyword
			.into_iter()
			.map(|hit| (hit.record.id, hit))
			.collect();
		let mut similar_map: HashMap<RecordId, SearchHit> = similar
			.into_iter()
			.map(|hit| (hit.record.id, hit))
			.collect();
		let mut hits = Vec::with_capacity(query.limit);
		for (id, _) in rrf_fuse(&keyword_ids, &similar_ids, 60) {
			if let Some(hit) = keyword_map.remove(&id).or_else(|| similar_map.remove(&id)) {
				hits.push(hit);
				if hits.len() >= query.limit {
					break;
				}
			}
		}
		Ok(hits)
	}

	/// Claims matching `filter` whose embeddings in `space` are most similar
	/// to `vector`, best first, with their evidence.
	pub fn similar_claims(
		&self,
		space: &str,
		filter: &ClaimFilter,
		vector: &[f32],
		limit: usize,
	) -> Result<Vec<Claim>> {
		if limit == 0 {
			return Ok(Vec::new());
		}
		let (unit_q, nonzero) = prepare_unit_query(vector);
		let mut params: Vec<Value> = vec![space.to_owned().into()];
		let condition = filter_sql(filter, &mut params);
		params.push(2_000_i64.into());
		let limit_index = params.len();
		let sql = format!(
			"WITH top AS (
				SELECT c.rowid, c.updated_at_us FROM claim_embeddings ce
				JOIN claims c ON c.rowid = ce.claim
				WHERE ce.space = ?1 AND {condition}
				ORDER BY c.updated_at_us DESC LIMIT ?{limit_index}
			 )
			 SELECT top.rowid, top.updated_at_us, ce.vector
			 FROM top JOIN claim_embeddings ce ON ce.claim = top.rowid AND ce.space = ?1"
		);
		let conn = self.read_conn();
		let mut heap: BinaryHeap<TopCandidate> = BinaryHeap::with_capacity(limit + 1);
		{
			let mut statement = conn.prepare_cached(&sql)?;
			let mut rows = statement.query(params_from_iter(params))?;
			while let Some(row) = rows.next()? {
				let rowid: i64 = row.get(0)?;
				let updated: i64 = row.get(1)?;
				let blob = row.get_ref(2)?.as_blob()?;
				let score = cosine_unit_vs_blob(&unit_q, nonzero, blob);
				let candidate = TopCandidate {
					score,
					start_us: updated,
					rowid,
				};
				if heap.len() < limit {
					heap.push(candidate);
				} else if let Some(worst) = heap.peek()
					&& candidate < *worst
				{
					heap.pop();
					heap.push(candidate);
				}
			}
		}
		if heap.is_empty() {
			return Ok(Vec::new());
		}
		let mut winners = heap.into_vec();
		winners.sort_unstable();

		let placeholders = vec!["?"; winners.len()].join(", ");
		let fetch_sql = format!(
			"SELECT {CLAIM_COLUMNS}, c.rowid FROM claims c WHERE c.rowid IN ({placeholders})"
		);
		let rowids: Vec<i64> = winners.iter().map(|c| c.rowid).collect();
		let mut by_rowid: HashMap<i64, Claim> = HashMap::with_capacity(winners.len());
		{
			let mut stmt = conn.prepare(&fetch_sql)?;
			let mut rows = stmt.query(params_from_iter(rowids))?;
			while let Some(row) = rows.next()? {
				let claim = claim_from_row(row)??;
				let rowid: i64 = row.get(15)?;
				by_rowid.insert(rowid, claim);
			}
		}
		let mut claims: Vec<Claim> = winners
			.into_iter()
			.filter_map(|w| by_rowid.remove(&w.rowid))
			.collect();
		attach_evidence(&conn, &mut claims)?;
		Ok(claims)
	}
}

#[cfg(test)]
mod tests {
	use jiff::SignedDuration;
	use jiff::Timestamp;
	use quant_core::DeviceId;
	use quant_core::Record;
	use quant_core::TimeRange;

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
	}

	#[test]
	fn rrf_fuses_two_ranked_lists() {
		// A small k makes the scores easy to reason about: 2 is ranked in
		// both lists and wins outright.
		assert_eq!(
			rrf_fuse(&[1, 2], &[2], 1),
			vec![(2, 1.0 / 3.0 + 1.0 / 2.0), (1, 1.0 / 2.0)]
		);
		// With k = 60 an item ranked first in one list and third in the
		// other edges out one ranked second in both.
		let fused = rrf_fuse(&[3, 2, 1], &[1, 58, 2], 60);
		let ids: Vec<i64> = fused.iter().map(|(id, _)| *id).collect();
		assert_eq!(ids, vec![1, 2, 3, 58]);
		assert_eq!(rrf_fuse(&[1], &[2], 60).len(), 2);
		// Fusing a list with itself doubles each score but keeps the order.
		assert_eq!(rrf_fuse(&[9, 8], &[9, 8], 60)[0].0, 9);
	}

	#[test]
	fn space_hashes_differ_by_model_dims_and_chunking() {
		let base = space_hash("nomic-embed-text", 768, 1);
		assert_eq!(base, space_hash("nomic-embed-text", 768, 1));
		assert_ne!(base, space_hash("other-model", 768, 1));
		assert_ne!(base, space_hash("nomic-embed-text", 384, 1));
		assert_ne!(base, space_hash("nomic-embed-text", 768, 2));
		assert_eq!(base.len(), 16);
	}

	#[test]
	fn vectors_round_trip_through_bytes_and_normalize() {
		let mut vector = vec![3.0_f32, 4.0, 0.0];
		l2_normalize(&mut vector);
		assert!((l2_norm(&vector) - 1.0).abs() < 1e-6);
		let bytes = vector_to_bytes(&vector);
		let back = vector_from_bytes(&bytes);
		assert_eq!(back, vector);
		assert!(cosine(&vector, &back) > 0.999);
		assert!(vector_from_bytes(&[1, 2, 3]).is_empty());
		// A zero vector normalises to itself and scores nothing.
		let mut zero = vec![0.0_f32, 0.0];
		l2_normalize(&mut zero);
		assert_eq!(cosine(&zero, &vector), 0.0);
	}

	#[test]
	fn cosine_measures_direction_only() {
		let a = vec![1.0_f32, 0.0];
		let b = vec![2.0_f32, 0.0];
		let c = vec![0.0_f32, 1.0];
		assert!((cosine(&a, &b) - 1.0).abs() < 1e-6);
		assert!(cosine(&a, &c).abs() < 1e-6);
	}

	#[test]
	fn embeddings_backfill_and_search_in_one_space() {
		let store = store();
		let space = space_hash("fake", 4, 1);
		let selector = Selector::all();
		store
			.insert_records(&[
				frame(1, "espresso machine maintenance"),
				frame(2, "coffee brewing guide"),
				frame(3, "quarterly budget numbers"),
			])
			.unwrap();

		let pending = store.pending_embeddings(&space, &selector, 200).unwrap();
		assert_eq!(pending.len(), 3);
		// Oldest first.
		assert_eq!(pending[0].1, "espresso machine maintenance");

		let records = store
			.records(&RecordQuery::new(selector.clone(), range(0, 10)))
			.unwrap();
		let rowid_of = |id: quant_core::RecordId| {
			store
				.conn()
				.query_row(
					"SELECT rowid FROM records WHERE id = ?1",
					[id.0.as_bytes().as_slice()],
					|r| r.get(0),
				)
				.unwrap()
		};
		let rowids: std::collections::BTreeMap<String, i64> = records
			.iter()
			.map(|r| (r.text.clone().unwrap_or_default(), rowid_of(r.id)))
			.collect();
		// Embed the two coffee records with nearby directions, the budget
		// record far away.
		for (text, vector) in [
			("espresso machine maintenance", vec![1.0_f32, 0.0, 0.0, 0.0]),
			("coffee brewing guide", vec![0.9_f32, 0.1, 0.0, 0.0]),
			("quarterly budget numbers", vec![0.0_f32, 0.0, 0.0, 1.0]),
		] {
			store
				.set_embedding(&space, rowids[text], &vector_to_bytes(&vector))
				.unwrap();
		}
		assert!(store.has_embeddings(&space).unwrap());
		assert!(
			store
				.pending_embeddings(&space, &selector, 200)
				.unwrap()
				.is_empty()
		);

		// A query vector near the coffee records returns them first.
		let query = RecordQuery::new(selector, range(0, 10)).limit(2);
		let hits = store
			.similar(&query, &space, &[1.0_f32, 0.0, 0.0, 0.0])
			.unwrap();
		let texts: Vec<_> = hits
			.iter()
			.map(|h| h.record.text.as_deref().unwrap())
			.collect();
		assert_eq!(
			texts,
			["espresso machine maintenance", "coffee brewing guide"]
		);

		// Hybrid fuses the keyword ranking with the vector ranking; the
		// keyword-matching budget record appears among the results.
		let hybrid = store
			.hybrid(
				&RecordQuery::new(Selector::all(), range(0, 10))
					.search("budget")
					.limit(3),
				&space,
				&[1.0_f32, 0.0, 0.0, 0.0],
			)
			.unwrap();
		assert_eq!(hybrid.len(), 3);
		assert!(
			hybrid
				.iter()
				.any(|h| h.record.text.as_deref() == Some("quarterly budget numbers"))
		);
	}

	#[test]
	fn pending_embeddings_respects_multi_part_selectors() {
		let store = store();
		let space = space_hash("fake", 4, 1);
		store
			.insert_records(&[frame(1, "screen text one"), frame(2, "screen text two")])
			.unwrap();
		let mut selector = Selector::default();
		selector.families.push(quant_core::Family::Screen);
		selector.streams.push("audio.transcript".parse().unwrap());
		selector.streams.push("memory.note".parse().unwrap());
		let pending = store.pending_embeddings(&space, &selector, 200).unwrap();
		assert_eq!(pending.len(), 2, "{pending:?}");
	}

	#[test]
	fn embeddings_follow_records_on_delete() {
		let store = store();
		let record = frame(1, "grounding");
		store.insert_records(std::slice::from_ref(&record)).unwrap();
		let space = space_hash("fake", 4, 1);
		let rowid: i64 = store
			.conn()
			.query_row(
				"SELECT rowid FROM records WHERE id = ?1",
				[record.id.0.as_bytes().as_slice()],
				|r| r.get(0),
			)
			.unwrap();
		store
			.set_embedding(&space, rowid, &vector_to_bytes(&[1.0_f32, 0.0, 0.0, 0.0]))
			.unwrap();
		store.delete_record_rows(&[rowid]).unwrap();
		let left: i64 = store
			.conn()
			.query_row("SELECT count(*) FROM embeddings", [], |r| r.get(0))
			.unwrap();
		assert_eq!(left, 0);
	}
}
