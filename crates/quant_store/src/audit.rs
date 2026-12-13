use jiff::Timestamp;
use quant_access::audit::Actor;
use quant_access::audit::AuditEntry;
use quant_access::audit::AuditEvent;
use quant_access::audit::ChainBreak;
use quant_access::audit::ChainVerifier;
use quant_access::audit::GENESIS;
use rusqlite::OptionalExtension;
use rusqlite::Transaction;
use rusqlite::TransactionBehavior;
use rusqlite::params;

use crate::Result;
use crate::Store;
use crate::from_micros;
use crate::micros;

/// Append while holding SQLite's write lock across the tip read and insert.
pub(crate) fn append_audit(tx: &Transaction<'_>, event: AuditEvent) -> Result<AuditEntry> {
	let tip: Option<(i64, String)> = tx
		.prepare_cached("SELECT seq, hash FROM audit ORDER BY seq DESC LIMIT 1")?
		.query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
		.optional()?;
	let (seq, prev) = tip
		.as_ref()
		.map_or((1, GENESIS), |(seq, hash)| (seq + 1, hash.as_str()));
	let entry = event.seal(u64::try_from(seq).unwrap_or(1), Timestamp::now(), prev);
	let actor_json = serde_json::to_string(&entry.actor)?;
	let entry_json = serde_json::to_string(&entry)?;
	let mut insert = tx.prepare_cached(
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

	Ok(entry)
}

impl Store {
	/// Append an event to the audit chain.
	pub fn audit(&self, event: AuditEvent) -> Result<AuditEntry> {
		let mut conn = self.conn();
		let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
		let entry = append_audit(&tx, event)?;
		tx.commit()?;

		Ok(entry)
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
		let mut out = Vec::with_capacity(limit.min(256));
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
		let mut out = Vec::with_capacity(limit.min(256));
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
		let mut out = Vec::with_capacity(limit.min(256));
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
	use std::sync::Barrier;
	use std::thread;

	use quant_access::Scopes;
	use quant_access::audit::Actor;
	use quant_access::audit::Outcome;
	use quant_access::auth::ClientKey;
	use quant_crypto::VaultKey;

	use super::*;
	use crate::ClientKind;
	use crate::test_support::store;

	#[test]
	fn ordinary_writes_continue_the_chain_after_pairing_on_another_handle() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("quant.db");
		let key = VaultKey::generate();
		let first = Store::open(&path, &key).unwrap();
		let before = first
			.audit(AuditEvent::new(
				Actor::System,
				"test.before",
				"",
				Outcome::Failed,
			))
			.unwrap();
		let second = Store::open(&path, &key).unwrap();
		let public_key = ClientKey::generate().public();
		let client = second
			.request_pairing(
				"Test device",
				ClientKind::Device,
				public_key,
				&Scopes::default(),
				None,
			)
			.unwrap();
		let after = first
			.audit(AuditEvent::new(
				Actor::System,
				"test.after",
				"",
				Outcome::Failed,
			))
			.unwrap();
		drop(first);
		drop(second);

		let reopened = Store::open(&path, &key).unwrap();
		assert_eq!(reopened.verify_audit().unwrap(), Ok(3));
		let entries = reopened.audit_log(Timestamp::MIN, 3).unwrap();
		assert_eq!(entries[0], before);
		assert_eq!(entries[1].action, "pair.request");
		assert_eq!(entries[1].target, client.id.to_string());
		assert_eq!(entries[2], after);
		assert_eq!(reopened.client_by_key(&public_key).unwrap(), Some(client));
	}

	#[test]
	fn concurrent_ordinary_writers_append_to_the_same_chain() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("quant.db");
		let key = VaultKey::generate();
		let first = Store::open(&path, &key).unwrap();
		let second = Store::open(&path, &key).unwrap();
		let event = || AuditEvent::new(Actor::System, "test", "", Outcome::Failed);
		first.audit(event()).unwrap();
		second.audit(event()).unwrap();

		let start = Barrier::new(2);
		thread::scope(|scope| {
			for writer in [&first, &second] {
				let start = &start;
				scope.spawn(move || {
					start.wait();
					writer.audit(event()).unwrap();
				});
			}
		});
		drop(first);
		drop(second);

		let reopened = Store::open(&path, &key).unwrap();
		assert_eq!(reopened.verify_audit().unwrap(), Ok(4));
	}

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
