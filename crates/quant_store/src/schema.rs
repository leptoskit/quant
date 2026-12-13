use rusqlite::Connection;

use crate::Result;
use crate::StoreError;

/// Each entry moves the schema up one version. Never edit a shipped entry;
/// append a new one.
const MIGRATIONS: &[&str] = &[
	// 1: records, series, media, clients, grants, audit.
	"
	CREATE TABLE records (
		rowid INTEGER PRIMARY KEY,
		id BLOB NOT NULL UNIQUE,
		stream TEXT NOT NULL,
		family TEXT NOT NULL,
		device BLOB NOT NULL,
		start_us INTEGER NOT NULL,
		end_us INTEGER,
		observed_us INTEGER NOT NULL,
		text TEXT,
		data TEXT,
		media_hash TEXT,
		media_mime TEXT,
		media_size INTEGER
	) STRICT;
	CREATE INDEX records_by_stream ON records (stream, start_us);
	CREATE INDEX records_by_family ON records (family, start_us);
	CREATE INDEX records_by_time ON records (start_us);
	CREATE INDEX records_by_media ON records (media_hash) WHERE media_hash IS NOT NULL;

	CREATE VIRTUAL TABLE records_fts USING fts5 (
		text,
		content = 'records',
		content_rowid = 'rowid',
		tokenize = 'unicode61 remove_diacritics 2'
	);
	CREATE TRIGGER records_fts_insert AFTER INSERT ON records WHEN new.text IS NOT NULL BEGIN
		INSERT INTO records_fts (rowid, text) VALUES (new.rowid, new.text);
	END;
	CREATE TRIGGER records_fts_delete AFTER DELETE ON records WHEN old.text IS NOT NULL BEGIN
		INSERT INTO records_fts (records_fts, rowid, text) VALUES ('delete', old.rowid, old.text);
	END;
	CREATE TRIGGER records_fts_update AFTER UPDATE OF text ON records BEGIN
		INSERT INTO records_fts (records_fts, rowid, text)
			SELECT 'delete', old.rowid, old.text WHERE old.text IS NOT NULL;
		INSERT INTO records_fts (rowid, text)
			SELECT new.rowid, new.text WHERE new.text IS NOT NULL;
	END;

	CREATE TABLE series (
		rowid INTEGER PRIMARY KEY,
		hash BLOB NOT NULL UNIQUE,
		stream TEXT NOT NULL,
		family TEXT NOT NULL,
		device BLOB NOT NULL,
		start_us INTEGER NOT NULL,
		end_us INTEGER NOT NULL,
		rows INTEGER NOT NULL,
		channels TEXT NOT NULL,
		stats TEXT NOT NULL,
		body BLOB NOT NULL
	) STRICT;
	CREATE INDEX series_by_stream ON series (stream, start_us);
	CREATE INDEX series_by_family ON series (family, start_us);

	CREATE TABLE streams (
		id TEXT PRIMARY KEY,
		spec TEXT NOT NULL
	) STRICT;

	CREATE TABLE devices (
		id BLOB PRIMARY KEY,
		name TEXT NOT NULL,
		platform TEXT NOT NULL,
		first_seen_us INTEGER NOT NULL,
		last_seen_us INTEGER NOT NULL
	) STRICT;

	CREATE TABLE media (
		hash TEXT PRIMARY KEY,
		mime TEXT NOT NULL,
		size INTEGER NOT NULL,
		stored_us INTEGER NOT NULL,
		expires_us INTEGER
	) STRICT;
	CREATE INDEX media_by_expiry ON media (expires_us) WHERE expires_us IS NOT NULL;

	CREATE TABLE clients (
		id BLOB PRIMARY KEY,
		name TEXT NOT NULL,
		kind TEXT NOT NULL,
		public_key TEXT NOT NULL UNIQUE,
		status TEXT NOT NULL,
		requested TEXT NOT NULL,
		created_us INTEGER NOT NULL,
		last_seen_us INTEGER
	) STRICT;

	CREATE TABLE grants (
		id BLOB PRIMARY KEY,
		client BLOB NOT NULL REFERENCES clients (id),
		body TEXT NOT NULL,
		revoked INTEGER NOT NULL DEFAULT 0
	) STRICT;
	CREATE INDEX grants_by_client ON grants (client) WHERE revoked = 0;

	CREATE TABLE audit (
		seq INTEGER PRIMARY KEY,
		at_us INTEGER NOT NULL,
		actor TEXT NOT NULL,
		action TEXT NOT NULL,
		entry TEXT NOT NULL,
		hash TEXT NOT NULL
	) STRICT;
	CREATE INDEX audit_by_time ON audit (at_us);
	",
	// 2: small key/value state, such as how far derivation has got.
	"
	CREATE TABLE meta (
		key TEXT PRIMARY KEY,
		value TEXT NOT NULL
	) STRICT;
	",
	// 3: claims about the owner, their evidence, and full-text search over
	// their statements.
	"
	CREATE TABLE claims (
		rowid INTEGER PRIMARY KEY,
		id BLOB NOT NULL UNIQUE,
		subject TEXT NOT NULL,
		kind TEXT NOT NULL,
		statement TEXT NOT NULL,
		topic TEXT,
		authority TEXT NOT NULL,
		confidence REAL NOT NULL,
		classes TEXT NOT NULL,
		status TEXT NOT NULL,
		valid_from_us INTEGER,
		valid_to_us INTEGER,
		proposed_by BLOB,
		created_at_us INTEGER NOT NULL,
		updated_at_us INTEGER NOT NULL,
		superseded_by BLOB
	) STRICT;
	CREATE INDEX claims_by_status ON claims (status);
	CREATE INDEX claims_by_subject_topic ON claims (subject, topic) WHERE status = 'active';

	CREATE TABLE claim_evidence (
		claim INTEGER NOT NULL REFERENCES claims (rowid) ON DELETE CASCADE,
		record INTEGER NOT NULL REFERENCES records (rowid) ON DELETE CASCADE,
		PRIMARY KEY (claim, record)
	) STRICT, WITHOUT ROWID;

	CREATE VIRTUAL TABLE claims_fts USING fts5 (
		statement,
		content = 'claims',
		content_rowid = 'rowid',
		tokenize = 'unicode61 remove_diacritics 2'
	);
	CREATE TRIGGER claims_fts_insert AFTER INSERT ON claims WHEN new.statement IS NOT NULL BEGIN
		INSERT INTO claims_fts (rowid, statement) VALUES (new.rowid, new.statement);
	END;
	CREATE TRIGGER claims_fts_delete AFTER DELETE ON claims WHEN old.statement IS NOT NULL BEGIN
		INSERT INTO claims_fts (claims_fts, rowid, statement) VALUES ('delete', old.rowid, \
	 old.statement);
	END;
	CREATE TRIGGER claims_fts_update AFTER UPDATE OF statement ON claims BEGIN
		INSERT INTO claims_fts (claims_fts, rowid, statement)
			SELECT 'delete', old.rowid, old.statement WHERE old.statement IS NOT NULL;
		INSERT INTO claims_fts (rowid, statement)
			SELECT new.rowid, new.statement WHERE new.statement IS NOT NULL;
	END;
	",
	// 4: on-device learning: embedding vectors for records and claims, keyed
	// by the space they were embedded in. A space is a short hash of the
	// embedding model, its dimensions, and the chunking version, so changing
	// the model re-embeds instead of mixing vectors.
	"
	CREATE TABLE embeddings (
		record INTEGER NOT NULL REFERENCES records (rowid) ON DELETE CASCADE,
		space TEXT NOT NULL,
		vector BLOB NOT NULL,
		PRIMARY KEY (record, space)
	) STRICT, WITHOUT ROWID;
	CREATE INDEX embeddings_by_space ON embeddings (space, record);

	CREATE TABLE claim_embeddings (
		claim INTEGER NOT NULL REFERENCES claims (rowid) ON DELETE CASCADE,
		space TEXT NOT NULL,
		vector BLOB NOT NULL,
		PRIMARY KEY (claim, space)
	) STRICT, WITHOUT ROWID;
	CREATE INDEX claim_embeddings_by_space ON claim_embeddings (space, claim);
	",
	// 5: owner devices: hardware keys that open owner sessions after a
	// biometric check. Only the public halves are stored.
	"
	CREATE TABLE owner_devices (
		id BLOB PRIMARY KEY,
		label TEXT NOT NULL,
		public_key BLOB NOT NULL,
		policy TEXT NOT NULL,
		created_us INTEGER NOT NULL,
		last_used_us INTEGER,
		revoked_us INTEGER
	) STRICT;
	",
	// 6: pending phone audio. The record insert and enqueue share a transaction;
	// deleting a source also cancels its job, including during recognition.
	"
	CREATE TABLE transcriptions (
		record INTEGER PRIMARY KEY REFERENCES records (rowid) ON DELETE CASCADE,
		attempts INTEGER NOT NULL DEFAULT 0,
		next_us INTEGER NOT NULL DEFAULT 0,
		last_error TEXT
	) STRICT;
	CREATE INDEX transcriptions_by_retry ON transcriptions (next_us, record);
	CREATE TRIGGER ambient_audio_enqueue AFTER INSERT ON records
	WHEN new.stream = 'audio.ambient' AND new.media_hash IS NOT NULL BEGIN
		INSERT INTO transcriptions (record) VALUES (new.rowid);
	END;
	INSERT INTO transcriptions (record)
		SELECT rowid FROM records WHERE stream = 'audio.ambient' AND media_hash IS NOT NULL;
	",
	// 7: what an agent said it was when it paired, shown to the owner with
	// the pairing request.
	"
	ALTER TABLE clients ADD COLUMN agent TEXT;
	",
	// 8: the questions ledger. Each question an agent opened, the answer it
	// gave, the records it cited, and the totals served under it. Text is
	// stored as given and sanitised and redacted on the way out, like every
	// other served text.
	"
	CREATE TABLE questions (
		rowid INTEGER PRIMARY KEY,
		id BLOB NOT NULL UNIQUE,
		client BLOB NOT NULL REFERENCES clients (id),
		grant BLOB NOT NULL,
		asked_us INTEGER NOT NULL,
		question TEXT NOT NULL,
		purpose TEXT NOT NULL,
		model TEXT,
		status TEXT NOT NULL,
		answer TEXT,
		answered_us INTEGER,
		records INTEGER NOT NULL DEFAULT 0,
		bytes INTEGER NOT NULL DEFAULT 0
	) STRICT;
	CREATE INDEX questions_by_client ON questions (client, asked_us);
	CREATE INDEX questions_by_time ON questions (asked_us);

	CREATE TABLE question_citations (
		question INTEGER NOT NULL REFERENCES questions (rowid) ON DELETE CASCADE,
		record INTEGER NOT NULL REFERENCES records (rowid) ON DELETE CASCADE,
		PRIMARY KEY (question, record)
	) STRICT, WITHOUT ROWID;
	",
	// 9: companion messages. A separately approved companion device asks one
	// approved agent a question; the agent answers with citations. This is a
	// mailbox separate from the agent-opened questions ledger, so neither
	// list can expose the other. The dedupe key is unique per requester, so a
	// retry after a lost response returns the original message.
	"
	CREATE TABLE companion_messages (
		rowid INTEGER PRIMARY KEY,
		id BLOB NOT NULL UNIQUE,
		requester BLOB NOT NULL REFERENCES clients (id),
		recipient BLOB NOT NULL REFERENCES clients (id),
		grant BLOB NOT NULL,
		submitted_us INTEGER NOT NULL,
		question TEXT NOT NULL,
		purpose TEXT,
		dedupe TEXT NOT NULL,
		status TEXT NOT NULL,
		answer TEXT,
		answered_us INTEGER
	) STRICT;
	CREATE UNIQUE INDEX companion_messages_by_dedupe
		ON companion_messages (requester, dedupe);
	CREATE INDEX companion_messages_inbox
		ON companion_messages (recipient, status, submitted_us);
	CREATE INDEX companion_messages_sent
		ON companion_messages (requester, submitted_us);

	CREATE TABLE companion_citations (
		message INTEGER NOT NULL REFERENCES companion_messages (rowid) ON DELETE CASCADE,
		record INTEGER NOT NULL REFERENCES records (rowid) ON DELETE CASCADE,
		PRIMARY KEY (message, record)
	) STRICT, WITHOUT ROWID;
	",
	// 10: performance indexes for FK cascades, span overlaps, covering
	// overview scans, audit-by-question lookups, claims/questions filters, and
	// companion mailbox sweeps/rate-limits. Drop the narrower legacy
	// `(stream, start_us)` indexes subsumed by the covering versions so writes
	// do not encrypt duplicate B-tree pages.
	"
	CREATE INDEX IF NOT EXISTS claim_evidence_by_record ON claim_evidence (record);
	CREATE INDEX IF NOT EXISTS question_citations_by_record ON question_citations (record);
	CREATE INDEX IF NOT EXISTS companion_citations_by_record ON companion_citations (record);
	CREATE INDEX IF NOT EXISTS records_spans_by_end
		ON records (stream, end_us, start_us) WHERE end_us IS NOT NULL;
	CREATE INDEX IF NOT EXISTS records_by_stream_cov
		ON records (stream, start_us, end_us);
	DROP INDEX IF EXISTS records_by_stream;
	CREATE INDEX IF NOT EXISTS series_by_stream_cov
		ON series (stream, start_us, end_us, rows);
	DROP INDEX IF EXISTS series_by_stream;
	CREATE INDEX IF NOT EXISTS series_by_stream_end
		ON series (stream, end_us, start_us);
	CREATE INDEX IF NOT EXISTS records_by_media_start
		ON records (media_hash, start_us) WHERE media_hash IS NOT NULL;
	CREATE INDEX IF NOT EXISTS audit_by_question
		ON audit (json_extract(entry, '$.question'), seq)
		WHERE json_extract(entry, '$.question') IS NOT NULL;
	CREATE INDEX IF NOT EXISTS questions_open_by_time
		ON questions (asked_us) WHERE status = 'open';
	CREATE INDEX IF NOT EXISTS questions_by_grant
		ON questions (grant, asked_us);
	CREATE INDEX IF NOT EXISTS companion_messages_open
		ON companion_messages (submitted_us) WHERE status = 'open';
	CREATE INDEX IF NOT EXISTS companion_messages_by_grant
		ON companion_messages (grant, submitted_us);
	CREATE INDEX IF NOT EXISTS claims_by_proposer
		ON claims (proposed_by, created_at_us) WHERE proposed_by IS NOT NULL;
	CREATE INDEX IF NOT EXISTS claims_by_status_updated
		ON claims (status, updated_at_us DESC);
	",
	// 11: actor-filtered audit queries (`audit_log_for_actor`) filter by
	// `(actor, at_us)` and order by `seq`.
	"
	CREATE INDEX IF NOT EXISTS audit_by_actor_time
		ON audit (actor, at_us, seq);
	",
];

/// The newest schema this build understands: every migration below, applied
/// in order. A vault at a higher version was written by a newer build and must
/// not be opened by this one.
pub(crate) const SCHEMA_VERSION: usize = MIGRATIONS.len();

pub(crate) fn migrate(conn: &Connection) -> Result<()> {
	let version = supported_version(conn)?;
	apply(conn, version, SCHEMA_VERSION)
}

/// Read the vault's schema version, refusing one this build cannot open.
///
/// Call this before any pragma, migration or row write so a vault from a newer
/// build is left exactly as it was. A negative `user_version` is not a blank
/// vault: it means the header is damaged, and treating it as zero would replay
/// migration 1 over live tables.
pub(crate) fn supported_version(conn: &Connection) -> Result<usize> {
	let found: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
	if found < 0 {
		return Err(StoreError::SchemaInvalid { found });
	}
	match usize::try_from(found) {
		Ok(version) if version <= SCHEMA_VERSION => Ok(version),
		_ => {
			Err(StoreError::SchemaTooNew {
				found,
				supported: SCHEMA_VERSION,
			})
		}
	}
}

/// Apply migrations `from..to`, each in its own transaction so a failure
/// leaves a consistent vault at the last version that committed.
fn apply(conn: &Connection, from: usize, to: usize) -> Result<()> {
	for (index, migration) in MIGRATIONS
		.iter()
		.enumerate()
		.skip(from)
		.take(to.saturating_sub(from))
	{
		let tx = conn.unchecked_transaction()?;
		tx.execute_batch(migration)?;
		tx.execute_batch(&format!("PRAGMA user_version = {}", index + 1))?;
		tx.commit()?;
	}
	Ok(())
}

/// Apply migrations up to `version` on a bare connection. Tests use this to
/// build a historic vault and prove that opening it upgrades rather than
/// replays.
#[cfg(test)]
pub(crate) fn apply_through(conn: &Connection, version: usize) -> Result<()> {
	assert!(version <= SCHEMA_VERSION, "no migration {version}");
	apply(conn, 0, version)
}

/// Remove FTS5 maintenance triggers on transient phone/device spool stores
/// that never run full-text queries.
pub(crate) fn drop_spool_fts_triggers(conn: &Connection) -> Result<()> {
	conn.execute_batch(
		"DROP TRIGGER IF EXISTS records_fts_insert;
		 DROP TRIGGER IF EXISTS records_fts_delete;
		 DROP TRIGGER IF EXISTS records_fts_update;",
	)?;
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	fn version(conn: &Connection) -> i64 {
		conn.query_row("PRAGMA user_version", [], |row| row.get(0))
			.unwrap()
	}

	#[test]
	fn migrations_are_idempotent() {
		let conn = Connection::open_in_memory().unwrap();
		migrate(&conn).unwrap();
		migrate(&conn).unwrap();
		assert_eq!(usize::try_from(version(&conn)).unwrap(), MIGRATIONS.len());
	}

	#[test]
	fn each_supported_version_upgrades_the_rest_of_the_way() {
		for start in 0..=SCHEMA_VERSION {
			let conn = Connection::open_in_memory().unwrap();
			apply_through(&conn, start).unwrap();
			assert_eq!(supported_version(&conn).unwrap(), start);
			migrate(&conn).unwrap();
			assert_eq!(version(&conn), i64::try_from(SCHEMA_VERSION).unwrap());
		}
	}

	#[test]
	fn refuses_a_schema_from_a_newer_build() {
		let conn = Connection::open_in_memory().unwrap();
		apply_through(&conn, SCHEMA_VERSION).unwrap();
		conn.execute_batch("PRAGMA user_version = 999;").unwrap();
		assert!(matches!(
			supported_version(&conn),
			Err(StoreError::SchemaTooNew {
				found: 999,
				supported: SCHEMA_VERSION
			})
		));
		assert!(migrate(&conn).is_err());
		assert_eq!(version(&conn), 999);
	}

	#[test]
	fn refuses_a_negative_schema_instead_of_replaying_from_zero() {
		let conn = Connection::open_in_memory().unwrap();
		apply_through(&conn, 1).unwrap();
		conn.execute_batch("PRAGMA user_version = -3;").unwrap();
		assert!(matches!(
			supported_version(&conn),
			Err(StoreError::SchemaInvalid { found: -3 })
		));
		assert!(migrate(&conn).is_err());
		assert_eq!(version(&conn), -3);
	}
}
