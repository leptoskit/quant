use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use quant_access::auth::ClientKey;
use quant_core::ClientId;
use quant_core::paths::create_private;
use quant_core::paths::write_private;
use serde::Deserialize;
use serde::Serialize;

/// A client's name, id, and signing key.
#[derive(Clone, Debug)]
pub struct Identity {
	/// A name the owner will recognise.
	pub name: String,
	/// Assigned when pairing.
	pub client: Option<ClientId>,
	key: Arc<ClientKey>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
	name: String,
	client: Option<ClientId>,
	/// Hex seed of the signing key.
	key: String,
}

impl Identity {
	/// A new identity with a fresh key.
	pub fn generate(name: impl Into<String>) -> Self {
		Self {
			name: name.into(),
			client: None,
			key: Arc::new(ClientKey::generate()),
		}
	}

	/// The signing key.
	pub fn key(&self) -> &ClientKey {
		&self.key
	}

	/// Where identities live: `$QUANT_CONFIG`, or the platform config dir.
	pub fn default_dir() -> PathBuf {
		if let Some(dir) = std::env::var_os("QUANT_CONFIG") {
			return PathBuf::from(dir);
		}
		let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
		if cfg!(target_os = "macos") {
			home.join("Library/Application Support/Quant/clients")
		} else if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
			PathBuf::from(config).join("quant")
		} else {
			home.join(".config/quant")
		}
	}

	/// The file for a named profile.
	pub fn path(dir: &Path, profile: &str) -> PathBuf {
		dir.join(format!("{profile}.identity.json"))
	}

	/// Load an identity.
	pub fn load(path: &Path) -> io::Result<Self> {
		let stored: Stored = serde_json::from_slice(&fs::read(path)?)?;
		let seed = hex_seed(&stored.key)
			.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "corrupt identity key"))?;
		Ok(Self {
			name: stored.name,
			client: stored.client,
			key: Arc::new(ClientKey::from_seed(&seed)),
		})
	}

	/// Load a profile or publish its unpaired identity before enrollment.
	/// Concurrent first opens all use the key published by the winner.
	pub fn load_or_create(path: &Path, name: impl FnOnce() -> String) -> io::Result<Self> {
		match Self::load(path) {
			Err(error) if error.kind() == io::ErrorKind::NotFound => {}
			result => return result,
		}

		let identity = Self::generate(name());
		match identity.create(path) {
			Ok(()) => Ok(identity),
			Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Self::load(path),
			Err(error) => Err(error),
		}
	}

	/// Save an identity with owner-only permissions on Unix. An existing
	/// identity must be readable and use the same signing key.
	pub fn save(&self, path: &Path) -> io::Result<()> {
		let stored = match Self::load(path) {
			Ok(stored) => stored,
			Err(error) if error.kind() == io::ErrorKind::NotFound => return self.create(path),
			Err(error) => return Err(error),
		};

		if stored.key().seed() != self.key().seed() {
			return Err(io::Error::new(
				io::ErrorKind::AlreadyExists,
				"the identity file has a different signing key",
			));
		}

		write_private(path, &self.encode()?)
	}

	fn create(&self, path: &Path) -> io::Result<()> {
		if let Some(parent) = path.parent() {
			fs::create_dir_all(parent)?;
		}

		create_private(path, &self.encode()?)
	}

	fn encode(&self) -> io::Result<Vec<u8>> {
		let stored = Stored {
			name: self.name.clone(),
			client: self.client,
			key: hex::encode(self.key.seed()),
		};
		Ok(serde_json::to_vec_pretty(&stored)?)
	}
}

fn hex_seed(hex: &str) -> Option<[u8; 32]> {
	if hex.len() != 64 {
		return None;
	}
	let mut seed = [0u8; 32];
	for (i, byte) in seed.iter_mut().enumerate() {
		*byte = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
	}
	Some(seed)
}

#[cfg(test)]
mod tests {
	use std::sync::Barrier;

	use super::*;

	#[test]
	fn a_saved_identity_is_private_and_reopens() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("nested/owner.identity.json");
		let mut identity = Identity::generate("synthetic owner");
		identity.client = Some(ClientId::new());
		identity.save(&path).unwrap();

		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mode = fs::metadata(&path).unwrap().permissions().mode();
			assert_eq!(mode & 0o777, 0o600);
		}

		let reopened = Identity::load(&path).unwrap();
		assert_eq!(reopened.name, identity.name);
		assert_eq!(reopened.client, identity.client);
		assert_eq!(reopened.key().seed(), identity.key().seed());
	}

	#[test]
	fn concurrent_first_opens_use_the_published_identity() {
		const OPENERS: usize = 8;

		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("nested/profile.identity.json");
		let start = Barrier::new(OPENERS);
		let identities = std::thread::scope(|scope| {
			let openers: Vec<_> = (0..OPENERS)
				.map(|index| {
					let (path, start) = (&path, &start);
					scope.spawn(move || {
						Identity::load_or_create(path, || {
							start.wait();
							format!("client {index}")
						})
						.unwrap()
					})
				})
				.collect();
			openers
				.into_iter()
				.map(|thread| thread.join().unwrap())
				.collect::<Vec<_>>()
		});

		let stored = Identity::load(&path).unwrap();
		for identity in identities {
			assert_eq!(identity.key().public(), stored.key().public());
			assert_eq!(identity.name, stored.name);
			assert_eq!(identity.client, None);
		}
		assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
	}

	#[test]
	fn legacy_identity_accepts_client_id_changes_but_keeps_its_key() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("profile.identity.json");
		let seed = [0xab; 32];
		let legacy = serde_json::json!({ "name": "legacy", "key": hex::encode_upper(seed) });
		fs::write(&path, legacy.to_string()).unwrap();
		let mut identity = Identity::load_or_create(&path, || panic!("existing identity")).unwrap();
		assert_eq!(identity.client, None);
		assert_eq!(identity.key().seed(), seed);

		for _ in 0..2 {
			identity.client = Some(ClientId::new());
			identity.save(&path).unwrap();
			let reopened = Identity::load(&path).unwrap();
			assert_eq!(reopened.client, identity.client);
			assert_eq!(reopened.key().seed(), seed);
		}

		let bytes = fs::read(&path).unwrap();
		let error = Identity::generate("replacement").save(&path).unwrap_err();
		assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
		assert_eq!(fs::read(&path).unwrap(), bytes);
	}

	#[cfg(unix)]
	#[test]
	fn a_dangling_symlink_blocks_creation() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("profile.identity.json");
		let target = Path::new("missing");
		std::os::unix::fs::symlink(target, &path).unwrap();

		assert!(Identity::load_or_create(&path, || "new".into()).is_err());
		assert_eq!(fs::read_link(&path).unwrap(), target);
		assert!(!dir.path().join(target).exists());
	}
}
