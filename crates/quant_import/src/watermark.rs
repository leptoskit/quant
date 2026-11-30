//! Per-source checkpoints beside the client's other state.

use std::io::Write as _;
use std::path::Path;

use quant_access::auth::ClientKey;
use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::ImportError;

#[derive(Serialize, Deserialize)]
pub(crate) struct Versioned<T> {
	pub(crate) v2: T,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Checkpoint<T, L> {
	Current(Versioned<T>),
	Legacy(L),
}

impl<T: DeserializeOwned, L: DeserializeOwned> Checkpoint<T, L> {
	/// A missing checkpoint starts a fresh import. A damaged one must not
	/// silently reset the cursor or expose legacy capture data in an error.
	pub(crate) fn load(file: &Path) -> Result<Option<Self>, ImportError> {
		match std::fs::read(file) {
			Ok(bytes) => {
				serde_json::from_slice(&bytes).map(Some).map_err(|_| {
					ImportError::Other("the import checkpoint is invalid or unsupported".into())
				})
			}
			Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
			Err(error) => Err(error.into()),
		}
	}

	/// Consume a checkpoint, translating the read-only legacy format if needed.
	pub(crate) fn migrate(self, legacy: impl FnOnce(L) -> T) -> T {
		match self {
			Self::Current(versioned) => versioned.v2,
			Self::Legacy(old) => legacy(old),
		}
	}
}

/// Replace the checkpoint with a private file created in the same directory.
pub(crate) fn save(file: &Path, state: &impl Serialize) -> Result<(), ImportError> {
	let parent = file
		.parent()
		.expect("checkpoints live in an import directory");
	std::fs::create_dir_all(parent)?;
	let mut temp = tempfile::NamedTempFile::new_in(parent)?;
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt as _;
		// Keep owner access under a restrictive umask.
		temp.as_file()
			.set_permissions(std::fs::Permissions::from_mode(0o600))?;
	}
	temp.write_all(&serde_json::to_vec_pretty(&Versioned { v2: state })?)?;
	temp.as_file().sync_all()?;

	// An interrupted pre-v2 writer may have left plaintext in this old
	// staging name. Unlink it without ever opening it or following symlinks.
	match std::fs::remove_file(file.with_extension("tmp")) {
		Ok(()) => {}
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
		Err(error) => return Err(error.into()),
	}
	temp.persist(file).map_err(|error| error.error)?;
	Ok(())
}

/// A source-specific key for equality checks on low-entropy private values.
/// A copy of a checkpoint alone cannot be used to guess those values.
pub(crate) struct CheckpointKey([u8; 32]);

impl CheckpointKey {
	pub(crate) fn new(identity: &ClientKey, file: &Path) -> Self {
		let mut seed = identity.seed();
		let mut derive = blake3::Hasher::new_derive_key("Quant importer checkpoint v2");
		derive.update(&seed);
		seed.fill(0);
		derive.update(
			file.file_name()
				.expect("checkpoint name")
				.as_encoded_bytes(),
		);
		Self(*derive.finalize().as_bytes())
	}

	pub(crate) fn tag(&self, fields: &[&str]) -> blake3::Hash {
		let mut hash = blake3::Hasher::new_keyed(&self.0);

		for field in fields {
			hash.update(&(field.len() as u64).to_le_bytes());
			hash.update(field.as_bytes());
		}

		hash.finalize()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tags_are_scoped_to_the_source_and_identity() {
		let identity = ClientKey::from_seed(&[42; 32]);
		let other_identity = ClientKey::from_seed(&[24; 32]);
		let source = Path::new("source.json");
		let fields = ["bucket", "synthetic-host"];
		let key = CheckpointKey::new(&identity, source);
		let tag = key.tag(&fields);

		assert_eq!(tag, CheckpointKey::new(&identity, source).tag(&fields));
		assert_ne!(
			tag,
			CheckpointKey::new(&other_identity, source).tag(&fields)
		);
		assert_ne!(
			tag,
			CheckpointKey::new(&identity, Path::new("other.json")).tag(&fields)
		);
		assert_ne!(tag, blake3::hash(b"synthetic-host"));
	}

	#[test]
	fn missing_and_invalid_checkpoints_are_distinct() {
		type State = Checkpoint<String, String>;

		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("checkpoint.json");

		assert!(State::load(&file).unwrap().is_none());
		std::fs::write(&file, b"synthetic-private-invalid-checkpoint").unwrap();
		let Err(error) = State::load(&file) else {
			panic!("accepted invalid checkpoint");
		};
		assert_eq!(
			error.to_string(),
			"the import checkpoint is invalid or unsupported"
		);
	}

	#[cfg(unix)]
	#[test]
	fn staging_file_is_private_before_serialization() {
		use std::os::unix::fs::PermissionsExt as _;

		struct InspectStaging<'a>(&'a Path);

		impl Serialize for InspectStaging<'_> {
			fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
				let mut entries = std::fs::read_dir(self.0.parent().unwrap()).unwrap();
				let stage = entries.next().unwrap().unwrap();
				let metadata = stage.metadata().unwrap();

				assert!(entries.next().is_none());
				assert_ne!(stage.path(), self.0.with_extension("tmp"));
				assert_eq!(metadata.len(), 0);
				assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
				serializer.serialize_str("new")
			}
		}

		let dir = tempfile::tempdir().unwrap();
		// This fixture represents an existing, accessible import directory.
		std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
		let file = dir.path().join("checkpoint.json");
		save(&file, &InspectStaging(&file)).unwrap();
		assert!(Checkpoint::<String, String>::load(&file).unwrap().is_some());
	}

	#[cfg(unix)]
	#[test]
	fn replacement_is_private_and_legacy_temp_symlinks_are_never_followed() {
		use std::os::unix::fs::PermissionsExt as _;
		use std::os::unix::fs::symlink;

		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("checkpoint.json");
		let target = dir.path().join("unrelated");
		std::fs::write(&target, b"untouched").unwrap();
		symlink(&target, file.with_extension("tmp")).unwrap();
		std::fs::write(&file, b"old").unwrap();
		std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();

		save(&file, &"new").unwrap();

		assert_eq!(std::fs::read(&target).unwrap(), b"untouched");
		assert!(!file.with_extension("tmp").exists());
		assert_eq!(
			std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
			0o600
		);
		assert_eq!(
			Checkpoint::<String, String>::load(&file)
				.unwrap()
				.unwrap()
				.migrate(|old| old),
			"new"
		);
	}

	#[test]
	fn failed_replacement_leaves_the_checkpoint_alone() {
		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("checkpoint.json");
		std::fs::write(&file, b"old").unwrap();
		std::fs::create_dir(file.with_extension("tmp")).unwrap();

		assert!(save(&file, &"new").is_err());
		assert_eq!(std::fs::read(&file).unwrap(), b"old");
		assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
	}
}
