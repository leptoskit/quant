use std::sync::MutexGuard;

use jiff::Timestamp;
use quant_access::audit::Actor;
use quant_access::audit::AuditEntry;
use quant_access::audit::AuditEvent;
use quant_access::audit::ChainBreak;
use quant_access::audit::ChainVerifier;
use quant_access::audit::GENESIS;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use rusqlite::Transaction;
use rusqlite::params;

use crate::Result;
use crate::Store;
use crate::from_micros;
use crate::micros;

fn append_audit(
	conn: &Connection,
	tip: &mut Option<(i64, String)>,
	event: AuditEvent,
) -> Result<AuditEntry> {
	if tip.is_none() {
		*tip = conn
			.prepare_cached("SELECT seq, hash FROM audit ORDER BY seq DESC LIMIT 1")?
			.query_row([], |r| Ok((r.get(0)?, r.get(1)?)))
			.optional()?;
	}
	let (seq, prev) = tip
		.as_ref()
		.map_or((1, GENESIS), |(seq, hash)| (seq + 1, hash.as_str()));
	let entry = event.seal(u64::try_from(seq).unwrap_or(1), Timestamp::now(), prev);
	let actor_json = serde_json::to_string(&entry.actor)?;
	let entry_json = serde_json::to_string(&entry)?;
	let mut insert = conn.prepare_cached(
		"INSERT INTO audit (seq, at_us, actor, action, entry, hash) VALUES (?1, ?2, ?3, ?4, ?5, \
		 ?6)",
	)?;
	insert.execute(params![
		seq,
		micros(entry.at),
		actor_json,
		entry.action,
		entry_json,
		entry.hash,
	])?;
	*tip = Some((seq, entry.hash.clone()));
	Ok(entry)
}

impl Store {
	fn audit_tip(&self) -> MutexGuard<'_, Option<(i64, String)>> {
		self.audit_tip
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
	}

	/// Append an event to the audit chain.
	pub fn audit(&self, event: AuditEvent) -> Result<AuditEntry> {
		let conn = self.conn();
		append_audit(&conn, &mut self.audit_tip(), event)
	}

	/// Append an event in an immediate write transaction on this store.
	/// Publish the cached tip only once the transaction commits.
	pub(crate) fn audit_and_commit(&self, tx: Transaction<'_>, event: AuditEvent) -> Result<()> {
		let mut tip = None;
		append_audit(&tx, &mut tip, event)?;
		tx.commit()?;
		*self.audit_tip() = tip;
		Ok(())
	}

	/// Audit entries at or after `since`, oldest first, at most `limit`.
	pub fn audit_log(&self, since: Timestamp, limit: usize) -> Result<Vec<AuditEntry>> {
		let conn = self.read_conn();
		let mut statement =
			conn.prepare_cached("SELECT entry FROM audit WHERE at_us >= ?1 ORDER BY seq LIMIT ?2")?;
		let mut rows = statement.query(params![
			micros(since),
			i64::try_from(limit).unwrap_or(i64::MAX)
		])?;
		let mut out = Vec::new();
		while let Some(row) = rows.next()? {
			let json = row.get_ref(0)?.as_str()?;
			out.push(serde_json::from_str(json)?);
		}
		Ok(out)
	}

	/// Audit entries for `actor` at or after `since`, oldest first, at most
	/// `limit`, filtered in SQL.
	pub fn audit_log_for_actor(
		&self,
		actor: &Actor,
		since: Timestamp,
		limit: usize,
	) -> Result<Vec<AuditEntry>> {
		let actor_json = serde_json::to_string(actor)?;
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(
			"SELECT entry FROM audit WHERE actor = ?1 AND at_us >= ?2 ORDER BY seq LIMIT ?3",
		)?;
		let mut rows = statement.query(params![
			actor_json,
			micros(since),
			i64::try_from(limit).unwrap_or(i64::MAX)
		])?;
		let mut out = Vec::new();
		while let Some(row) = rows.next()? {
			let json = row.get_ref(0)?.as_str()?;
			out.push(serde_json::from_str(json)?);
		}
		Ok(out)
	}

	/// The most recent `limit` audit entries, newest first.
	pub fn audit_tail(&self, limit: usize) -> Result<Vec<AuditEntry>> {
		let conn = self.read_conn();
		let mut statement =
			conn.prepare_cached("SELECT entry FROM audit ORDER BY seq DESC LIMIT ?1")?;
		let mut rows = statement.query([i64::try_from(limit).unwrap_or(i64::MAX)])?;
		let mut out = Vec::new();
		while let Some(row) = rows.next()? {
			let json = row.get_ref(0)?.as_str()?;
			out.push(serde_json::from_str(json)?);
		}
		Ok(out)
	}

	/// Verify the whole audit chain streaming row-by-row with O(1) memory.
	/// Returns how many entries it holds.
	pub fn verify_audit(&self) -> Result<Result<u64, ChainBreak>> {
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached("SELECT entry FROM audit ORDER BY seq")?;
		let mut rows = statement.query([])?;
		let mut verifier = ChainVerifier::new(GENESIS);
		while let Some(row) = rows.next()? {
			let json = row.get_ref(0)?.as_str()?;
			let entry: AuditEntry = serde_json::from_str(json)?;
			if let Err(broken) = verifier.push(&entry) {
				return Ok(Err(broken));
			}
		}
		Ok(Ok(verifier.count()))
	}

	/// When the first audit entry was written, if any.
	pub fn audit_started(&self) -> Result<Option<Timestamp>> {
		let first: Option<i64> = self
			.read_conn()
			.prepare_cached("SELECT min(at_us) FROM audit")?
			.query_row([], |r| r.get(0))?;
		first.map(from_micros).transpose()
	}
}

#[cfg(test)]
mod tests {
	use quant_access::audit::Actor;
	use quant_access::audit::Outcome;

	use super::*;
	use crate::test_support::store;

	#[test]
	fn appends_a_verifiable_chain_and_detects_tampering() {
		let store = store();
		for i in 0..5 {
			store
				.audit(AuditEvent::new(
					Actor::System,
					"query",
					"health.heart_rate",
					Outcome::Allowed {
						records: i,
						bytes: 0,
					},
				))
				.unwrap();
		}
		assert_eq!(store.verify_audit().unwrap(), Ok(5));
		assert_eq!(store.audit_tail(2).unwrap()[0].seq, 5);
		assert_eq!(store.audit_log(Timestamp::MIN, 100).unwrap().len(), 5);

		store
			.conn()
			.execute("DELETE FROM audit WHERE seq = 3", [])
			.unwrap();
		assert_eq!(store.verify_audit().unwrap(), Err(ChainBreak::Gap(4)));
	}
}
