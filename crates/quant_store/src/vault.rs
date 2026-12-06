use std::fs;
use std::io::ErrorKind;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use jiff::SignedDuration;
use jiff::Timestamp;
use quant_core::DeviceId;
use quant_core::MediaRef;
use quant_core::paths::write_private;
use quant_crypto::KdfParams;
use quant_crypto::VaultKey;
use quant_crypto::WrappedKey;
use serde::Deserialize;
use serde::Serialize;

use crate::MediaStore;
use crate::Result;
use crate::Store;
use crate::StoreError;

/// The vault's manifest, `vault.json`. It holds nothing secret in the clear.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
	/// Manifest format.
	pub format: u32,
	/// The vault's id, which names its keychain entry.
	pub vault_id: String,
	/// When it was created.
	pub created_at: Timestamp,
	/// The vault key, sealed under the owner's passphrase.
	pub owner_key: WrappedKey,
	/// Fingerprint of the vault key, to check a keychain copy matches.
	pub key_fingerprint: String,
	/// The id of the device the vault lives on.
	pub device: DeviceId,
}

/// Where a vault's files live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultPaths {
	/// The vault directory.
	pub root: PathBuf,
}

impl VaultPaths {
	/// Paths under `root`.
	pub fn new(root: impl Into<PathBuf>) -> Self {
		Self { root: root.into() }
	}

	/// `$QUANT_HOME`, or the platform's per-user data directory.
	pub fn default_root() -> PathBuf {
		quant_core::paths::default_vault_root()
	}

	/// `vault.json`.
	pub fn manifest(&self) -> PathBuf {
		self.root.join("vault.json")
	}

	/// The database.
	pub fn db(&self) -> PathBuf {
		self.root.join("quant.db")
	}

	/// The media directory.
	pub fn media(&self) -> PathBuf {
		self.root.join("media")
	}

	/// The daemon's socket; see [`quant_core::paths::socket_path`].
	pub fn socket(&self) -> PathBuf {
		quant_core::paths::socket_path(&self.root)
	}

	/// Make sure the socket's directory exists and only this user can use it.
	/// The daemon calls this before binding; clients call it before
	/// connecting, so nobody else can stand up a fake daemon to collect the
	/// owner's passphrase.
	pub fn secure_socket_dir(&self) -> Result<()> {
		quant_core::paths::secure_socket_dir(&self.root).map_err(|error| {
			if error.kind() == std::io::ErrorKind::PermissionDenied {
				StoreError::Invalid(error.to_string())
			} else {
				StoreError::Io(error)
			}
		})
	}

	/// Whether a vault exists here.
	pub fn exists(&self) -> bool {
		self.manifest().exists()
	}
}

/// An open vault: its database, its media, and its key.
pub struct Vault {
	/// Where it lives.
	pub paths: VaultPaths,
	/// Its manifest.
	pub manifest: Manifest,
	/// The database.
	pub store: Store,
	/// Sealed media.
	pub media: MediaStore,
	key: VaultKey,
}

fn private_dir(path: &Path) -> Result<()> {
	fs::create_dir_all(path)?;
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
	}
	Ok(())
}

impl Vault {
	/// Create a vault under `passphrase` in a fresh directory or alongside
	/// existing client profiles and service logs.
	pub fn create(paths: VaultPaths, passphrase: &str, kdf: KdfParams) -> Result<Self> {
		check_new_vault_root(&paths.root)?;
		let key = VaultKey::generate();
		let manifest = Manifest {
			format: 1,
			vault_id: uuid::Uuid::now_v7().simple().to_string(),
			created_at: Timestamp::now(),
			owner_key: WrappedKey::wrap(&key, passphrase, kdf)?,
			key_fingerprint: key.fingerprint(),
			device: DeviceId::new(),
		};
		let contents = serde_json::to_vec_pretty(&manifest)?;
		private_dir(&paths.root)?;
		let store = Store::create_vault_db(&paths.db(), &key)?;
		private_dir(&paths.media())?;

		// Publish a complete manifest only after the database and media
		// directory are ready.
		let mut temp = tempfile::NamedTempFile::new_in(&paths.root)?;
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			temp.as_file()
				.set_permissions(fs::Permissions::from_mode(0o600))?;
		}
		temp.write_all(&contents)?;
		temp.persist_noclobber(paths.manifest())
			.map_err(|error| error.error)?;

		Ok(Self::from_parts(paths, manifest, key, store))
	}

	/// Read a vault's manifest.
	pub fn read_manifest(paths: &VaultPaths) -> Result<Manifest> {
		let bytes = match fs::read(paths.manifest()) {
			Ok(bytes) => bytes,
			Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(StoreError::NotFound),
			Err(e) => return Err(e.into()),
		};
		Ok(serde_json::from_slice(&bytes)?)
	}

	/// Open a vault with its key.
	pub fn open(paths: VaultPaths, key: VaultKey) -> Result<Self> {
		let manifest = Self::read_manifest(&paths)?;
		if manifest.key_fingerprint != key.fingerprint() {
			return Err(StoreError::WrongKey);
		}
		Self::open_with(paths, manifest, key)
	}

	/// Open a vault with the owner's passphrase.
	pub fn unlock(paths: VaultPaths, passphrase: &str) -> Result<Self> {
		let manifest = Self::read_manifest(&paths)?;
		let key = manifest.owner_key.unwrap(passphrase)?;
		Self::open_with(paths, manifest, key)
	}

	fn open_with(paths: VaultPaths, manifest: Manifest, key: VaultKey) -> Result<Self> {
		let store = Store::open_vault_db(&paths.db(), &key)?;
		private_dir(&paths.media())?;
		Ok(Self::from_parts(paths, manifest, key, store))
	}

	fn from_parts(paths: VaultPaths, manifest: Manifest, key: VaultKey, store: Store) -> Self {
		let media = MediaStore::new(paths.media(), &key);
		Self {
			paths,
			manifest,
			store,
			media,
			key,
		}
	}

	/// The vault key, for saving to the keychain.
	pub fn key(&self) -> &VaultKey {
		&self.key
	}

	/// Whether `passphrase` is the owner's.
	pub fn check_passphrase(&self, passphrase: &str) -> bool {
		self.manifest
			.owner_key
			.unwrap(passphrase)
			.is_ok_and(|key| key == self.key)
	}

	/// Change the owner's passphrase. The vault key, and so the data, stay
	/// the same.
	pub fn change_passphrase(&mut self, old: &str, new: &str, kdf: KdfParams) -> Result<()> {
		if !self.check_passphrase(old) {
			return Err(quant_crypto::CryptoError::WrongPassphrase.into());
		}
		let mut manifest = self.manifest.clone();
		manifest.owner_key = WrappedKey::wrap(&self.key, new, kdf)?;
		write_private(
			&self.paths.manifest(),
			&serde_json::to_vec_pretty(&manifest)?,
		)?;
		self.manifest = manifest;
		Ok(())
	}

	/// Store media for a record, kept for `retention_hours` (forever when
	/// `None`).
	pub fn put_media(
		&self,
		bytes: &[u8],
		mime: &str,
		retention_hours: Option<u32>,
	) -> Result<MediaRef> {
		let media = self.media.put(bytes, mime)?;
		let expires = retention_hours
			.map(|hours| Timestamp::now() + SignedDuration::from_hours(i64::from(hours)));
		self.store.note_media(&media, expires)?;
		Ok(media)
	}

	/// Open stored media, if it is still held.
	pub fn get_media(&self, hash: &str) -> Result<Vec<u8>> {
		if !self.store.has_media(hash)? {
			return Err(StoreError::NotFound);
		}
		self.media.get(hash)
	}

	/// Delete media past its retention. Returns how many files went.
	pub fn sweep_media(&self, now: Timestamp) -> Result<usize> {
		let expired = self.store.expired_media(now)?;
		for hash in &expired {
			self.media.remove(hash)?;
		}
		self.store.forget_media_batch(&expired)?;
		Ok(expired.len())
	}
}

/// Client profiles and service logs may predate the first local vault.
fn check_new_vault_root(root: &Path) -> Result<()> {
	let entries = match fs::read_dir(root) {
		Ok(entries) => entries,
		Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
		Err(error) => return Err(error.into()),
	};
	for entry in entries {
		let entry = entry?;
		if !(matches!(entry.file_name().to_str(), Some("clients" | "logs"))
			&& entry.file_type()?.is_dir())
		{
			return Err(StoreError::Invalid(format!(
				"vault directory {} already contains files. Choose an empty directory for a new \
				 vault",
				root.display()
			)));
		}
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use std::sync::Barrier;
	use std::thread;

	use super::*;

	const PASS: &str = "correct horse battery staple";

	#[test]
	fn creates_unlocks_and_reopens() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path().join("vault"));
		let vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mode = fs::metadata(paths.manifest()).unwrap().permissions().mode();
			assert_eq!(mode & 0o777, 0o600);
		}
		let key = vault.key().clone();
		assert!(vault.check_passphrase(PASS));
		assert!(!vault.check_passphrase("not the passphrase"));
		drop(vault);

		assert!(Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).is_err());
		assert!(Vault::unlock(paths.clone(), "not the passphrase").is_err());
		assert!(Vault::unlock(paths.clone(), PASS).is_ok());
		assert!(matches!(
			Vault::open(paths.clone(), VaultKey::generate()),
			Err(StoreError::WrongKey)
		));
		assert!(Vault::open(paths, key).is_ok());

		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mode = fs::metadata(dir.path().join("vault"))
				.unwrap()
				.permissions()
				.mode();
			assert_eq!(mode & 0o777, 0o700);
		}
	}

	#[test]
	fn incomplete_restore_fails_without_writes_and_recovers_with_the_original_database() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path().join("vault"));
		let vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
		vault.store.set_meta("test", "original data").unwrap();
		let media = vault.put_media(b"sample", "text/plain", None).unwrap();
		let key = vault.key().clone();
		drop(vault);
		let backup = VaultPaths::new(dir.path().join("backup"));
		fs::rename(&paths.root, &backup.root).unwrap();
		fs::create_dir(&paths.root).unwrap();
		let manifest = fs::read(backup.manifest()).unwrap();
		fs::write(paths.manifest(), &manifest).unwrap();

		for replacement in [None, Some(Vec::new())] {
			if let Some(bytes) = &replacement {
				fs::write(paths.db(), bytes).unwrap();
			}

			for result in [
				Vault::open(paths.clone(), key.clone()),
				Vault::unlock(paths.clone(), PASS),
			] {
				assert!(
					matches!(result, Err(StoreError::Invalid(message)) if message.contains("backup"))
				);
			}

			assert_eq!(fs::read(paths.db()).ok(), replacement);
			assert_eq!(fs::read(paths.manifest()).unwrap(), manifest);
			assert_eq!(
				fs::read_dir(&paths.root).unwrap().count(),
				1 + usize::from(replacement.is_some())
			);
		}

		let restored = VaultPaths::new(dir.path().join("restored"));
		fs::rename(backup.root, &restored.root).unwrap();
		let vault = Vault::unlock(restored, PASS).unwrap();
		assert_eq!(
			vault.store.meta("test").unwrap().as_deref(),
			Some("original data")
		);
		assert_eq!(vault.get_media(&media.hash).unwrap(), b"sample");
	}

	#[test]
	fn reopening_rejects_an_encrypted_database_without_a_schema() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path());
		let vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
		let key = vault.key().clone();
		drop(vault);
		fs::remove_file(paths.db()).unwrap();
		let conn = rusqlite::Connection::open(paths.db()).unwrap();
		conn.execute_batch(&format!(
			"PRAGMA key = \"{}\"; PRAGMA user_version = 1;",
			key.sqlcipher_pragma().as_str()
		))
		.unwrap();
		drop(conn);

		let bytes = fs::read(paths.db()).unwrap();
		assert!(!bytes.is_empty());
		assert!(matches!(
			Vault::open(paths.clone(), key),
			Err(StoreError::Invalid(_))
		));
		assert_eq!(fs::read(paths.db()).unwrap(), bytes);
	}

	#[test]
	fn create_refuses_an_existing_database_without_a_manifest() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path());
		let key = VaultKey::generate();
		let store = Store::open(&paths.db(), &key).unwrap();
		store.set_meta("test", "existing data").unwrap();
		drop(store);
		let bytes = fs::read(paths.db()).unwrap();

		assert!(Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).is_err());
		assert!(!paths.manifest().exists());
		assert!(!paths.media().exists());
		assert_eq!(fs::read(paths.db()).unwrap(), bytes);
		let store = Store::open(&paths.db(), &key).unwrap();
		assert_eq!(
			store.meta("test").unwrap().as_deref(),
			Some("existing data")
		);
	}

	#[test]
	fn create_preserves_client_profiles_and_service_logs() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path());
		let identity = paths.root.join("clients/remote.identity.json");
		let log = paths.root.join("logs/daemon.log");
		fs::create_dir(paths.root.join("clients")).unwrap();
		fs::create_dir(paths.root.join("logs")).unwrap();
		fs::write(&identity, b"existing client profile").unwrap();
		fs::write(&log, b"existing service log").unwrap();

		drop(Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap());
		Vault::unlock(paths, PASS).unwrap();
		assert_eq!(fs::read(identity).unwrap(), b"existing client profile");
		assert_eq!(fs::read(log).unwrap(), b"existing service log");
	}

	#[test]
	fn create_refuses_an_orphaned_database_sidecar() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path());
		let wal = paths.root.join("quant.db-wal");
		fs::write(&wal, b"partial restore").unwrap();

		assert!(Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).is_err());
		assert!(!paths.manifest().exists());
		assert!(!paths.db().exists());
		assert_eq!(fs::read(wal).unwrap(), b"partial restore");
	}

	#[test]
	fn competing_creates_leave_one_owner_in_new_and_existing_empty_directories() {
		const OTHER_PASS: &str = "a competing owner passphrase";
		let dir = tempfile::tempdir().unwrap();

		for name in ["new", "empty"] {
			let paths = VaultPaths::new(dir.path().join(name));
			if name == "empty" {
				fs::create_dir(&paths.root).unwrap();
			}
			let start = Barrier::new(2);
			let create = |passphrase| {
				start.wait();
				Vault::create(paths.clone(), passphrase, KdfParams::INSECURE_FAST)
			};
			let (first, second) = thread::scope(|scope| {
				let first = scope.spawn(|| create(PASS));
				let second = scope.spawn(|| create(OTHER_PASS));
				(first.join().unwrap(), second.join().unwrap())
			});
			let (vault, winner, loser) = match (first, second) {
				(Ok(vault), Err(_)) => (vault, PASS, OTHER_PASS),
				(Err(_), Ok(vault)) => (vault, OTHER_PASS, PASS),
				_ => panic!("expected exactly one owner for the {name} directory"),
			};
			let id = vault.manifest.vault_id.clone();
			vault.store.set_meta("test", winner).unwrap();
			drop(vault);

			assert!(Vault::unlock(paths.clone(), loser).is_err());
			let reopened = Vault::unlock(paths, winner).unwrap();
			assert_eq!(reopened.manifest.vault_id, id);
			assert_eq!(
				reopened.store.meta("test").unwrap().as_deref(),
				Some(winner)
			);
		}
	}

	#[cfg(unix)]
	#[test]
	fn long_vault_paths_get_a_short_private_socket() {
		let short = VaultPaths::new("/v");
		assert_eq!(short.socket(), PathBuf::from("/v/quant.sock"));
		let long = VaultPaths::new(format!("/{}", "deep/".repeat(30)));
		let socket = long.socket();
		assert_eq!(socket, quant_core::paths::socket_path(&long.root));
		let dir = socket.parent().unwrap();
		assert_ne!(dir, long.root);
		long.secure_socket_dir().unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mode = fs::metadata(dir).unwrap().permissions().mode();
			assert_eq!(mode & 0o777, 0o700);
		}
	}

	#[test]
	fn changing_the_passphrase_keeps_the_data() {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path());
		let mut vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
		let media = vault.put_media(b"clip", "audio/wav", None).unwrap();
		vault
			.change_passphrase(PASS, "a brand new passphrase", KdfParams::INSECURE_FAST)
			.unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mode = fs::metadata(paths.manifest()).unwrap().permissions().mode();
			assert_eq!(mode & 0o777, 0o600);
		}
		drop(vault);
		assert!(Vault::unlock(paths.clone(), PASS).is_err());
		let vault = Vault::unlock(paths, "a brand new passphrase").unwrap();
		assert_eq!(vault.get_media(&media.hash).unwrap(), b"clip");
	}

	#[test]
	fn sweeps_expired_media() {
		let dir = tempfile::tempdir().unwrap();
		let vault =
			Vault::create(VaultPaths::new(dir.path()), PASS, KdfParams::INSECURE_FAST).unwrap();
		let short = vault.put_media(b"audio", "audio/wav", Some(1)).unwrap();
		let kept = vault.put_media(b"note", "text/plain", None).unwrap();
		let later = Timestamp::now() + SignedDuration::from_hours(2);
		assert_eq!(vault.sweep_media(later).unwrap(), 1);
		assert!(matches!(
			vault.get_media(&short.hash),
			Err(StoreError::NotFound)
		));
		assert_eq!(vault.get_media(&kept.hash).unwrap(), b"note");
	}
}
