use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use quant_access::auth::ClientKey;
use quant_core::ClientId;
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
	pub fn load(path: &Path) -> std::io::Result<Self> {
		let stored: Stored = serde_json::from_slice(&fs::read(path)?)?;
		let seed =
			hex_seed(&stored.key).ok_or_else(|| std::io::Error::other("corrupt identity key"))?;
		Ok(Self {
			name: stored.name,
			client: stored.client,
			key: Arc::new(ClientKey::from_seed(&seed)),
		})
	}

	/// Save an identity with owner-only permissions on Unix.
	pub fn save(&self, path: &Path) -> std::io::Result<()> {
		if let Some(parent) = path.parent() {
			fs::create_dir_all(parent)?;
		}

		let stored = Stored {
			name: self.name.clone(),
			client: self.client,
			key: hex::encode(self.key.seed()),
		};
		write_private(path, &serde_json::to_vec_pretty(&stored)?)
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
}
