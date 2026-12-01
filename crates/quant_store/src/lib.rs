//! The Quant vault on disk.
//!
//! A vault is a directory:
//!
//! ```text
//! vault.json   manifest: vault id and the passphrase-wrapped vault key
//! quant.db     SQLCipher database: records, series, grants, audit
//! media/       sealed screenshots and audio, named by content hash
//! ```
//!
//! [`Vault`] creates and opens that directory; [`Store`] is the open
//! database. The store applies no permissions of its own: the daemon checks a
//! grant before every call and passes only what the grant allows.

mod access;
mod ambient;
mod audit;
mod claims;
mod embeddings;
mod media;
mod messages;
mod owner_devices;
mod questions;
mod records;
mod schema;
mod series;
mod vault;

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::ops::Deref;
use std::path::Path;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::MutexGuard;

pub use access::*;
pub use claims::*;
pub use embeddings::*;
use jiff::Timestamp;
pub use media::*;
pub use messages::*;
pub use owner_devices::*;
use quant_access::Denied;
use quant_core::Family;
use quant_core::StreamId;
use quant_crypto::VaultKey;
pub use questions::*;
pub use records::*;
use rusqlite::Connection;
use rusqlite::OpenFlags;
pub use series::*;
pub use vault::*;

/// Errors from the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
	/// SQLite failed.
	#[error("database: {0}")]
	Sqlite(#[from] rusqlite::Error),
	/// The key did not open the database.
	#[error("the vault key does not open this database")]
	WrongKey,
	/// A file operation failed.
	#[error("io: {0}")]
	Io(#[from] std::io::Error),
	/// A stored value did not decode.
	#[error("corrupt value in {0}")]
	Corrupt(&'static str),
	/// Something that should exist does not.
	#[error("not found")]
	NotFound,
	/// A value was rejected.
	#[error("invalid: {0}")]
	Invalid(String),
	/// The vault was written by a newer build. Opening it here would read or
	/// write state this build does not understand.
	#[error(
		"vault schema version {found} is newer than version {supported} supported by this build; \
		 update Quant to open this vault, or restore the verified pre-upgrade backup"
	)]
	SchemaTooNew {
		/// The version in the database header.
		found: i64,
		/// The newest version this build applies.
		supported: usize,
	},
	/// The database header carries a schema version that cannot be valid, so
	/// the vault may be damaged. It is refused rather than replayed from zero.
	#[error(
		"vault schema version {found} is invalid; the vault header may be corrupt. Restore a \
		 verified backup"
	)]
	SchemaInvalid {
		/// The version in the database header.
		found: i64,
	},
	/// A grant refused the operation: revoked, expired, out of scope, or
	/// over its limit. The context decides how much of that to reveal.
	#[error(transparent)]
	Denied(#[from] Denied),
	/// Key handling failed.
	#[error(transparent)]
	Crypto(#[from] quant_crypto::CryptoError),
	/// JSON failed.
	#[error("json: {0}")]
	Json(#[from] serde_json::Error),
}

impl From<rusqlite::types::FromSqlError> for StoreError {
	fn from(err: rusqlite::types::FromSqlError) -> Self {
		Self::Sqlite(rusqlite::Error::FromSqlConversionFailure(
			0,
			rusqlite::types::Type::Null,
			Box::new(err),
		))
	}
}

/// A result from the store.
pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Number of read-only WAL `SQLCipher` connections pooled alongside the writer
/// for on-disk vaults so concurrent queries never block each other or writers.
const READ_POOL_SIZE: usize = 4;

const VAULT_DB_FLAGS: OpenFlags =
	OpenFlags::SQLITE_OPEN_READ_WRITE.union(OpenFlags::SQLITE_OPEN_NO_MUTEX);

/// ASCII range bounds `(lo, hi)` matching every child stream `<stream>.*`
/// using the `BINARY` B-tree index instead of an unindexed `LIKE`.
/// Since `'/' == '.' + 1` in ASCII, `col >= "<stream>." AND col < "<stream>/"`
/// is an exact match for `<stream>.*`.
pub(crate) fn stream_prefix_bounds(stream: &str) -> (String, String) {
	let mut lo = String::with_capacity(stream.len() + 1);
	lo.push_str(stream);
	lo.push('.');
	let mut hi = String::with_capacity(stream.len() + 1);
	hi.push_str(stream);
	hi.push('/');
	(lo, hi)
}

/// Which streams a query covers: the union of whole families and single
/// streams (with their children). Built by the daemon from what a grant
/// allows, so the store never returns a stream outside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selector {
	/// Every stream.
	pub all: bool,
	/// Whole families.
	pub families: Vec<Family>,
	/// Single streams and their children.
	pub streams: Vec<StreamId>,
}

impl Selector {
	/// Every stream.
	pub fn all() -> Self {
		Self {
			all: true,
			..Self::default()
		}
	}

	/// Exactly one stream (and its children).
	pub fn stream(stream: StreamId) -> Self {
		Self {
			streams: vec![stream],
			..Self::default()
		}
	}

	/// One whole family.
	pub fn family(family: Family) -> Self {
		Self {
			families: vec![family],
			..Self::default()
		}
	}

	/// Whether it selects nothing.
	pub fn is_empty(&self) -> bool {
		!self.all && self.families.is_empty() && self.streams.is_empty()
	}

	/// Whether `stream` is selected.
	pub fn selects(&self, stream: &StreamId) -> bool {
		self.all
			|| self.families.contains(&stream.family())
			|| self.streams.iter().any(|s| {
				stream.as_str() == s.as_str()
					|| stream
						.as_str()
						.strip_prefix(s.as_str())
						.is_some_and(|rest| rest.starts_with('.'))
			})
	}

	/// A compact canonical cache key for this selector.
	pub(crate) fn cache_key(&self) -> String {
		if self.all {
			return "*".to_owned();
		}
		let mut key = String::new();
		for f in &self.families {
			key.push_str(f.as_str());
			key.push(',');
		}
		key.push('|');
		for s in &self.streams {
			key.push_str(s.as_str());
			key.push(',');
		}
		key
	}

	/// A SQL condition over the `stream` and `family` columns (prefixed with
	/// `prefix`, such as `"r."`), pushing its parameters onto `params`.
	pub(crate) fn sql(&self, prefix: &str, params: &mut Vec<rusqlite::types::Value>) -> String {
		if self.all {
			return "1".into();
		}
		if self.is_empty() {
			return "0".into();
		}
		let mut clauses = Vec::new();
		if self.families.len() == 1 {
			params.push(self.families[0].as_str().to_owned().into());
			clauses.push(format!("{prefix}family = ?"));
		} else if self.families.len() > 1 {
			let placeholders = vec!["?"; self.families.len()].join(", ");
			for family in &self.families {
				params.push(family.as_str().to_owned().into());
			}
			clauses.push(format!("{prefix}family IN ({placeholders})"));
		}
		for stream in &self.streams {
			let (lo, hi) = stream_prefix_bounds(stream.as_str());
			params.push(stream.as_str().to_owned().into());
			params.push(lo.into());
			params.push(hi.into());
			clauses.push(format!(
				"({prefix}stream = ? OR ({prefix}stream >= ? AND {prefix}stream < ?))"
			));
		}
		format!("({})", clauses.join(" OR "))
	}
}

struct ReadPool {
	conns: Mutex<Vec<Connection>>,
	ready: Condvar,
}

impl ReadPool {
	fn open(path: &Path, key: &VaultKey, size: usize) -> Result<Self> {
		let pragma = key.sqlcipher_pragma();
		let mut conns = Vec::with_capacity(size);
		let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
		for _ in 0..size {
			let conn = Connection::open_with_flags(path, flags)?;
			conn.execute_batch(&format!(
				"PRAGMA key = \"{}\";
				 PRAGMA cipher_memory_security = OFF;
				 PRAGMA query_only = ON;
				 PRAGMA temp_store = MEMORY;
				 PRAGMA cache_size = -16000;
				 PRAGMA busy_timeout = 5000;",
				pragma.as_str()
			))?;
			conn.set_prepared_statement_cache_capacity(256);
			conns.push(conn);
		}
		Ok(Self {
			conns: Mutex::new(conns),
			ready: Condvar::new(),
		})
	}

	fn checkout(&self) -> Connection {
		let mut guard = self
			.conns
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		loop {
			if let Some(conn) = guard.pop() {
				return conn;
			}
			guard = self
				.ready
				.wait(guard)
				.unwrap_or_else(std::sync::PoisonError::into_inner);
		}
	}

	fn checkin(&self, conn: Connection) {
		let mut guard = self
			.conns
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		guard.push(conn);
		self.ready.notify_one();
	}
}

/// Borrowed SQLite connection from either the WAL read pool or the writer.
pub(crate) enum ConnGuard<'a> {
	Writer(MutexGuard<'a, Connection>),
	Reader {
		pool: &'a ReadPool,
		conn: Option<Connection>,
	},
}

impl Deref for ConnGuard<'_> {
	type Target = Connection;

	fn deref(&self) -> &Connection {
		match self {
			ConnGuard::Writer(guard) => guard,
			ConnGuard::Reader { conn, .. } => conn.as_ref().expect("reader connection present"),
		}
	}
}

impl Drop for ConnGuard<'_> {
	fn drop(&mut self) {
		if let ConnGuard::Reader { pool, conn } = self
			&& let Some(conn) = conn.take()
		{
			pool.checkin(conn);
		}
	}
}

/// An open vault database.
pub struct Store {
	conn: Mutex<Connection>,
	readers: Option<ReadPool>,
	pub(crate) audit_tip: Mutex<Option<(i64, String)>>,
	pub(crate) pending_floor: Mutex<HashMap<(String, String), i64>>,
	access_epoch: std::sync::atomic::AtomicU64,
}

#[derive(Clone, Copy)]
enum StoreMode<'a> {
	Disk(&'a Path),
	ExistingVault(&'a Path),
	Memory,
	Spool,
}

fn incomplete_vault_db(path: &Path) -> StoreError {
	StoreError::Invalid(format!(
		"vault database {} is missing, empty, or uninitialized. Restore a consistent vault backup",
		path.display()
	))
}

pub(crate) fn micros(t: Timestamp) -> i64 {
	t.as_microsecond()
}

pub(crate) fn from_micros(us: i64) -> Result<Timestamp> {
	Timestamp::from_microsecond(us).map_err(|_| StoreError::Corrupt("timestamp"))
}

impl Store {
	/// Open (or create) the database at `path` with the vault key.
	pub fn open(path: &Path, key: &VaultKey) -> Result<Self> {
		let conn = Connection::open(path)?;
		Self::init(conn, key, StoreMode::Disk(path))
	}

	pub(crate) fn create_vault_db(path: &Path, key: &VaultKey) -> Result<Self> {
		let mut options = fs::OpenOptions::new();
		options.write(true).create_new(true);
		#[cfg(unix)]
		{
			use std::os::unix::fs::OpenOptionsExt;
			options.mode(0o600);
		}

		// Reserving the database is the ownership boundary for competing
		// creates.
		drop(options.open(path)?);
		let conn = Connection::open_with_flags(path, VAULT_DB_FLAGS)?;
		Self::init(conn, key, StoreMode::Disk(path))
	}

	pub(crate) fn open_vault_db(path: &Path, key: &VaultKey) -> Result<Self> {
		let metadata = match fs::metadata(path) {
			Ok(metadata) => metadata,
			Err(error) if error.kind() == ErrorKind::NotFound => {
				return Err(incomplete_vault_db(path));
			}
			Err(error) => return Err(error.into()),
		};

		if !metadata.is_file() || metadata.len() == 0 {
			return Err(incomplete_vault_db(path));
		}

		let conn = Connection::open_with_flags(path, VAULT_DB_FLAGS)?;
		Self::init(conn, key, StoreMode::ExistingVault(path))
	}

	/// Open (or create) a lightweight device spool database at `path` with
	/// FTS triggers disabled and smaller page cache.
	pub fn open_spool(path: &Path, key: &VaultKey) -> Result<Self> {
		let conn = Connection::open(path)?;
		Self::init(conn, key, StoreMode::Spool)
	}

	/// An in-memory, still encrypted store, for tests.
	pub fn open_in_memory(key: &VaultKey) -> Result<Self> {
		Self::init(Connection::open_in_memory()?, key, StoreMode::Memory)
	}

	fn init(conn: Connection, key: &VaultKey, mode: StoreMode<'_>) -> Result<Self> {
		let spool = matches!(mode, StoreMode::Spool);
		conn.execute_batch(&format!(
			"PRAGMA key = \"{}\";
			 PRAGMA cipher_memory_security = OFF;",
			key.sqlcipher_pragma().as_str()
		))?;
		// A wrong key only shows when the first page is read.
		let schema_objects: i64 = conn
			.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
			.map_err(|_| StoreError::WrongKey)?;

		if let StoreMode::ExistingVault(path) = mode
			&& schema_objects == 0
		{
			return Err(incomplete_vault_db(path));
		}
		// Refuse a schema this build cannot open before the pragmas below or a
		// migration can alter the file. An older binary must never run against
		// newer state, and a damaged version must never replay from zero.
		schema::supported_version(&conn)?;
		if spool {
			conn.execute_batch(
				"PRAGMA journal_mode = WAL;
				 PRAGMA synchronous = NORMAL;
				 PRAGMA foreign_keys = ON;
				 PRAGMA secure_delete = OFF;
				 PRAGMA temp_store = MEMORY;
				 PRAGMA cache_size = -8000;
				 PRAGMA journal_size_limit = 16777216;
				 PRAGMA wal_autocheckpoint = 4000;
				 PRAGMA busy_timeout = 5000;",
			)?;
		} else {
			conn.execute_batch(
				"PRAGMA journal_mode = WAL;
				 PRAGMA synchronous = NORMAL;
				 PRAGMA foreign_keys = ON;
				 PRAGMA secure_delete = FAST;
				 PRAGMA temp_store = MEMORY;
				 PRAGMA cache_size = -64000;
				 PRAGMA journal_size_limit = 67108864;
				 PRAGMA wal_autocheckpoint = 4000;
				 PRAGMA busy_timeout = 5000;",
			)?;
		}
		schema::migrate(&conn)?;
		if spool {
			schema::drop_spool_fts_triggers(&conn)?;
		}
		let _ = conn.execute_batch("PRAGMA optimize=0x10002;");
		conn.set_prepared_statement_cache_capacity(256);
		let readers = match mode {
			StoreMode::Disk(path) | StoreMode::ExistingVault(path) => {
				Some(ReadPool::open(path, key, READ_POOL_SIZE)?)
			}
			StoreMode::Memory | StoreMode::Spool => None,
		};
		Ok(Self {
			conn: Mutex::new(conn),
			readers,
			audit_tip: Mutex::new(None),
			pending_floor: Mutex::new(HashMap::new()),
			access_epoch: std::sync::atomic::AtomicU64::new(0),
		})
	}

	/// Generation counter incremented on every client or grant mutation.
	pub fn access_epoch(&self) -> u64 {
		self.access_epoch.load(std::sync::atomic::Ordering::Acquire)
	}

	pub(crate) fn bump_access_epoch(&self) {
		self.access_epoch
			.fetch_add(1, std::sync::atomic::Ordering::Release);
	}

	pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
		self.conn
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner)
	}

	pub(crate) fn read_conn(&self) -> ConnGuard<'_> {
		if let Some(pool) = &self.readers {
			// When the writer is idle, reuse its hot 64 MB decrypted SQLCipher
			// page cache instead of re-decrypting pages in a cold reader pool.
			// When the writer is busy, spill immediately to the WAL read pool
			// so concurrent readers never stall behind writes.
			if let Ok(guard) = self.conn.try_lock() {
				return ConnGuard::Writer(guard);
			}
			ConnGuard::Reader {
				pool,
				conn: Some(pool.checkout()),
			}
		} else {
			ConnGuard::Writer(self.conn())
		}
	}

	/// Run SQLite's integrity check.
	pub fn integrity_check(&self) -> Result<bool> {
		let ok: String = self
			.read_conn()
			.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
		Ok(ok == "ok")
	}

	/// Reclaim space after large deletions.
	pub fn vacuum(&self) -> Result<()> {
		let conn = self.conn();
		conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;")?;
		Ok(())
	}
}

#[cfg(test)]
pub(crate) mod test_support {
	use quant_crypto::VaultKey;

	use crate::Store;

	pub fn store() -> Store {
		Store::open_in_memory(&VaultKey::generate()).unwrap()
	}
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::path::Path;
	use std::path::PathBuf;

	use jiff::SignedDuration;
	use quant_core::DeviceId;
	use quant_core::Record;
	use quant_core::TimeRange;
	use quant_crypto::KdfParams;
	use rusqlite::params;

	use super::*;
	use crate::schema;

	const PASS: &str = "correct horse battery staple";

	fn frame(text: &str) -> Record {
		Record::new("screen.frame".parse().unwrap(), DeviceId::new())
			.starting(Timestamp::from_microsecond(1_234_567).unwrap())
			.with_text(text)
	}

	fn current_version() -> i64 {
		i64::try_from(schema::SCHEMA_VERSION).unwrap()
	}

	/// A cleanly closed, encrypted vault database holding one record.
	fn vault_with_a_record(path: &Path, key: &VaultKey) -> Record {
		let record = frame("a historic frame");
		let store = Store::open(path, key).unwrap();
		store.insert_records(std::slice::from_ref(&record)).unwrap();
		store
			.conn()
			.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
			.unwrap();
		drop(store);
		record
	}

	fn user_version(path: &Path, key: &VaultKey) -> i64 {
		let conn = Connection::open(path).unwrap();
		conn.execute_batch(&format!(
			"PRAGMA key = \"{}\";",
			key.sqlcipher_pragma().as_str()
		))
		.unwrap();
		conn.query_row("PRAGMA user_version", [], |row| row.get(0))
			.unwrap()
	}

	/// Rewrite `user_version` with the owner key, standing in for the header a
	/// newer or damaged build would leave behind.
	fn set_user_version(path: &Path, key: &VaultKey, version: i64) {
		let conn = Connection::open(path).unwrap();
		conn.execute_batch(&format!(
			"PRAGMA key = \"{}\";
			 PRAGMA user_version = {version};",
			key.sqlcipher_pragma().as_str()
		))
		.unwrap();
	}

	fn copy_tree(from: &Path, to: &Path) {
		fs::create_dir_all(to).unwrap();
		for entry in fs::read_dir(from).unwrap() {
			let entry = entry.unwrap();
			let target = to.join(entry.file_name());
			if entry.file_type().unwrap().is_dir() {
				copy_tree(&entry.path(), &target);
			} else {
				fs::copy(entry.path(), &target).unwrap();
			}
		}
	}

	#[test]
	fn selector_matches_families_and_stream_prefixes() {
		let selector = Selector {
			all: false,
			families: vec![Family::Health],
			streams: vec!["sensor.vest".parse().unwrap()],
		};
		for yes in ["health.heart_rate", "sensor.vest", "sensor.vest.ecg"] {
			assert!(selector.selects(&yes.parse().unwrap()), "{yes}");
		}
		for no in ["sensor.vestibular", "screen.frame"] {
			assert!(!selector.selects(&no.parse().unwrap()), "{no}");
		}
		assert!(Selector::default().is_empty());
	}

	#[test]
	fn standalone_stores_and_spools_still_initialize_missing_or_empty_databases() {
		type OpenStore = fn(&Path, &VaultKey) -> Result<Store>;
		let stores: [(&str, OpenStore); 2] = [("store", Store::open), ("spool", Store::open_spool)];
		let dir = tempfile::tempdir().unwrap();
		let key = VaultKey::generate();
		for (name, open) in stores {
			let missing = dir.path().join(format!("{name}-missing.db"));
			let empty = dir.path().join(format!("{name}-empty.db"));
			fs::write(&empty, []).unwrap();
			for path in [missing, empty] {
				let store = open(&path, &key).unwrap();
				store.set_meta("test", name).unwrap();
				drop(store);
				let store = open(&path, &key).unwrap();
				assert_eq!(store.meta("test").unwrap().as_deref(), Some(name));
			}
		}
	}

	#[test]
	fn a_database_cannot_be_opened_with_another_key() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("quant.db");
		let key = VaultKey::generate();
		drop(Store::open(&path, &key).unwrap());
		assert!(matches!(
			Store::open(&path, &VaultKey::generate()),
			Err(StoreError::WrongKey)
		));
		assert!(Store::open(&path, &key).unwrap().integrity_check().unwrap());
	}

	#[test]
	fn the_database_file_is_not_plaintext_sqlite() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("quant.db");
		let store = Store::open(&path, &VaultKey::generate()).unwrap();
		store
			.conn()
			.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
			.unwrap();
		drop(store);
		let bytes = std::fs::read(&path).unwrap();
		assert!(!bytes.starts_with(b"SQLite format 3"));
	}

	#[test]
	fn a_historic_vault_upgrades_and_keeps_its_records() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("quant.db");
		let key = VaultKey::generate();
		let record = frame("a bridge over quiet water");

		// A real first-version vault captured rows with exactly these columns,
		// before later migrations added tables and indexes.
		{
			let conn = Connection::open(&path).unwrap();
			conn.execute_batch(&format!(
				"PRAGMA key = \"{}\";",
				key.sqlcipher_pragma().as_str()
			))
			.unwrap();
			schema::apply_through(&conn, 1).unwrap();
			conn.execute(
				"INSERT INTO records (id, stream, family, device, start_us, observed_us, text)
				 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)",
				params![
					record.id.0.as_bytes().as_slice(),
					record.stream.as_str(),
					record.stream.family().as_str(),
					record.device.0.as_bytes().as_slice(),
					micros(record.start),
					record.text.as_deref(),
				],
			)
			.unwrap();
		}

		let store = Store::open(&path, &key).unwrap();
		assert_eq!(user_version(&path, &key), current_version());
		assert_eq!(store.record(record.id).unwrap(), Some(record.clone()));
		let range =
			TimeRange::new(record.start, record.start + SignedDuration::from_hours(1)).unwrap();
		let hits = store
			.search(&RecordQuery::new(Selector::all(), range).search("bridge"))
			.unwrap();
		assert_eq!(hits.len(), 1);
		assert_eq!(hits[0].record.id, record.id);
		assert!(store.integrity_check().unwrap());
	}

	#[test]
	fn reopening_a_current_vault_changes_nothing() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("quant.db");
		let key = VaultKey::generate();
		let record = vault_with_a_record(&path, &key);
		assert_eq!(user_version(&path, &key), current_version());

		let store = Store::open(&path, &key).unwrap();
		assert_eq!(user_version(&path, &key), current_version());
		assert_eq!(store.record(record.id).unwrap(), Some(record.clone()));
		assert!(store.integrity_check().unwrap());
	}

	#[test]
	fn unsupported_schema_versions_are_refused_before_any_write() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("quant.db");
		let key = VaultKey::generate();
		let record = vault_with_a_record(&path, &key);

		for version in [-1, current_version() + 1] {
			set_user_version(&path, &key, version);
			let before = fs::read(&path).unwrap();
			let Err(error) = Store::open(&path, &key) else {
				panic!("schema version {version} must be refused");
			};
			let message = error.to_string();
			if version < 0 {
				assert!(matches!(&error, StoreError::SchemaInvalid { found } if *found == version));
				assert!(message.contains("backup"), "{message}");
			} else {
				assert!(matches!(
					&error,
					StoreError::SchemaTooNew { found, supported }
						if *found == version && *supported == schema::SCHEMA_VERSION
				));
				assert!(message.contains("update Quant"), "{message}");
			}
			assert_eq!(
				fs::read(&path).unwrap(),
				before,
				"refusing schema version {version} wrote to the vault"
			);
			assert!(!PathBuf::from(format!("{}-wal", path.display())).exists());
			assert!(!PathBuf::from(format!("{}-shm", path.display())).exists());
		}

		// The refused opens left the data intact for the right binary.
		set_user_version(&path, &key, current_version());
		let store = Store::open(&path, &key).unwrap();
		assert_eq!(store.record(record.id).unwrap(), Some(record));
		assert!(store.integrity_check().unwrap());
	}

	#[test]
	fn a_copied_vault_restores_with_its_records_and_media() {
		let dir = tempfile::tempdir().unwrap();
		let source = VaultPaths::new(dir.path().join("vault"));
		let record = frame("backed up");
		let media_hash = {
			let vault = Vault::create(source.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
			vault
				.store
				.insert_records(std::slice::from_ref(&record))
				.unwrap();
			let media = vault.put_media(b"sealed audio", "audio/wav", None).unwrap();
			vault
				.store
				.conn()
				.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
				.unwrap();
			media.hash
		};

		let restored = VaultPaths::new(dir.path().join("restored"));
		copy_tree(&source.root, &restored.root);

		let vault = Vault::unlock(restored, PASS).unwrap();
		assert_eq!(vault.store.record(record.id).unwrap(), Some(record));
		assert_eq!(vault.get_media(&media_hash).unwrap(), b"sealed audio");
		assert!(vault.store.integrity_check().unwrap());
	}

	#[test]
	fn a_newer_vault_is_refused_untouched() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path().join("vault"));
		let record = frame("still here");
		let key = {
			let vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
			vault
				.store
				.insert_records(std::slice::from_ref(&record))
				.unwrap();
			vault
				.store
				.conn()
				.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
				.unwrap();
			vault.key().clone()
		};
		set_user_version(&paths.db(), &key, current_version() + 1);

		let manifest = fs::read(paths.manifest()).unwrap();
		let db = fs::read(paths.db()).unwrap();
		let Err(error) = Vault::unlock(paths.clone(), PASS) else {
			panic!("a vault from a newer build must not open");
		};
		assert!(
			matches!(&error, StoreError::SchemaTooNew { found, .. } if *found == current_version() + 1)
		);
		assert_eq!(fs::read(paths.manifest()).unwrap(), manifest);
		assert_eq!(fs::read(paths.db()).unwrap(), db);
		assert!(!fs::read_dir(&paths.root).unwrap().any(|entry| {
			let name = entry.unwrap().file_name();
			let name = name.to_string_lossy();
			name.ends_with("-wal") || name.ends_with("-shm")
		}));

		set_user_version(&paths.db(), &key, current_version());
		let vault = Vault::unlock(paths, PASS).unwrap();
		assert_eq!(vault.store.record(record.id).unwrap(), Some(record));
	}

	#[test]
	fn spool_databases_still_open_and_reopen() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("spool.db");
		let key = VaultKey::generate();
		let record = frame("queued");
		{
			let store = Store::open_spool(&path, &key).unwrap();
			store.insert_records(std::slice::from_ref(&record)).unwrap();
			let triggers: i64 = store
				.conn()
				.query_row(
					"SELECT count(*) FROM sqlite_master
					 WHERE type = 'trigger' AND name LIKE 'records_fts%'",
					[],
					|row| row.get(0),
				)
				.unwrap();
			assert_eq!(triggers, 0);
			assert_eq!(store.backlog_counts().unwrap(), (1, 0));
		}

		let store = Store::open_spool(&path, &key).unwrap();
		assert_eq!(store.oldest_records(10).unwrap().len(), 1);
		assert_eq!(user_version(&path, &key), current_version());
	}
}
