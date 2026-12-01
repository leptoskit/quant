//! Where a vault lives on this machine, and where its daemon listens.
//!
//! The daemon and every local client agree on these, so a client finds the
//! socket without opening the vault.

use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

/// Unix socket paths must fit in `sun_path` (104 bytes on macOS).
const MAX_SOCKET_PATH: usize = 100;

/// `$QUANT_HOME`, or the platform's per-user data directory.
pub fn default_vault_root() -> PathBuf {
	if let Some(home) = std::env::var_os("QUANT_HOME") {
		return PathBuf::from(home);
	}
	let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
	if cfg!(target_os = "macos") {
		home.join("Library/Application Support/Quant")
	} else if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
		PathBuf::from(data).join("quant")
	} else {
		home.join(".local/share/quant")
	}
}

/// The daemon's socket for the vault at `root`: `quant.sock` in the vault,
/// or, when that path is too long for a Unix socket, a file in a private
/// `/tmp/quant-<uid>` directory named after the vault path.
pub fn socket_path(root: &Path) -> PathBuf {
	let beside = root.join("quant.sock");
	if beside.as_os_str().len() < MAX_SOCKET_PATH {
		return beside;
	}
	let name = blake3::hash(root.as_os_str().as_encoded_bytes()).to_hex();
	short_socket_dir().join(format!("{}.sock", &name[..16]))
}

/// Make sure the directory of `root`'s socket exists and only this user can
/// use it. The daemon calls this before binding; clients call it before
/// connecting, so nobody else can stand up a fake daemon to collect the
/// owner's passphrase.
pub fn secure_socket_dir(root: &Path) -> std::io::Result<()> {
	let socket = socket_path(root);
	let dir = socket.parent().expect("sockets live in a directory");
	if dir == root {
		return Ok(());
	}
	prepare_short_socket_dir(dir)
}

/// Atomically replace `path` with `contents`, using owner-only permissions on
/// Unix.
///
/// The bytes go to an exclusively created temporary file in the destination
/// directory, which is then renamed over `path`. A reader sees either the old
/// file or the complete new one, concurrent writers each own a temporary
/// file, and the temporary file is removed when writing or renaming fails.
///
/// # Errors
/// Returns an I/O error if the temporary file cannot be created in the
/// destination directory, prepared, written, or renamed.
pub fn write_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
	private_temp(path, contents)?
		.persist(path)
		.map_err(|error| error.error)?;
	Ok(())
}

/// Atomically publish a new file with owner-only permissions on Unix.
/// Returns `AlreadyExists` if there is already an entry at `path`.
pub fn create_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
	private_temp(path, contents)?
		.persist_noclobber(path)
		.map_err(|error| error.error)?;
	Ok(())
}

fn private_temp(path: &Path, contents: &[u8]) -> std::io::Result<tempfile::NamedTempFile> {
	let parent = path
		.parent()
		.filter(|parent| !parent.as_os_str().is_empty())
		.unwrap_or(Path::new("."));
	let mut temp = tempfile::Builder::new()
		.prefix(".quant-")
		.suffix(".tmp")
		.tempfile_in(parent)?;

	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		// The tempfile starts at 0600 or stricter. Keep it usable under a
		// restrictive umask.
		temp.as_file()
			.set_permissions(std::fs::Permissions::from_mode(0o600))?;
	}

	temp.write_all(contents)?;
	Ok(temp)
}

#[cfg(unix)]
fn uid() -> u32 {
	#[allow(unsafe_code)]
	// SAFETY: getuid has no preconditions and cannot fail.
	unsafe {
		libc::getuid()
	}
}

#[cfg(not(unix))]
fn uid() -> u32 {
	0
}

fn short_socket_dir() -> PathBuf {
	PathBuf::from(format!("/tmp/quant-{}", uid()))
}

#[cfg(unix)]
fn prepare_short_socket_dir(dir: &Path) -> std::io::Result<()> {
	use std::os::unix::fs::DirBuilderExt;

	match std::fs::DirBuilder::new().mode(0o700).create(dir) {
		Ok(()) => {}
		Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
		Err(error) => return Err(error),
	}
	check_private_dir(dir)
}

/// Require an existing directory owned by this user with no group or other
/// permissions. Reject a symlink as the final path component.
#[cfg(unix)]
pub fn check_private_dir(dir: &Path) -> std::io::Result<()> {
	use std::os::unix::fs::MetadataExt;
	use std::os::unix::fs::PermissionsExt;

	let dir = dir.components().as_path();
	let meta = std::fs::symlink_metadata(dir)?;
	if !meta.is_dir() || meta.uid() != uid() || meta.permissions().mode() & 0o077 != 0 {
		return Err(std::io::Error::new(
			std::io::ErrorKind::PermissionDenied,
			format!(
				"{} must be a directory owned by you with no group or other permissions",
				dir.display()
			),
		));
	}
	Ok(())
}

#[cfg(not(unix))]
fn prepare_short_socket_dir(dir: &Path) -> std::io::Result<()> {
	std::fs::create_dir_all(dir)
}

#[cfg(test)]
mod tests {
	use std::sync::Barrier;

	use super::*;

	#[test]
	fn short_roots_keep_the_socket_beside_the_vault() {
		let root = Path::new("/Users/me/Library/Application Support/Quant");
		assert_eq!(socket_path(root), root.join("quant.sock"));
		secure_socket_dir(root).unwrap();
	}

	#[test]
	fn long_roots_move_the_socket_to_a_private_directory() {
		let root = PathBuf::from("/").join("deep".repeat(30));
		let socket = socket_path(&root);
		assert!(socket.starts_with(short_socket_dir()));
		assert_eq!(socket, socket_path(&root));
		assert!(socket.as_os_str().len() < MAX_SOCKET_PATH);
	}

	#[test]
	fn private_writes_are_owner_only_and_replace_whole_files() {
		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("identity.json");
		write_private(&file, b"{\"key\":\"first\"}").unwrap();
		assert_eq!(std::fs::read(&file).unwrap(), b"{\"key\":\"first\"}");
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mode = std::fs::metadata(&file).unwrap().permissions().mode();
			assert_eq!(mode & 0o777, 0o600);
			std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
		}

		write_private(&file, b"{\"key\":\"second\"}").unwrap();
		assert_eq!(std::fs::read(&file).unwrap(), b"{\"key\":\"second\"}");
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mode = std::fs::metadata(&file).unwrap().permissions().mode();
			assert_eq!(mode & 0o777, 0o600);
		}
		assert_eq!(names(dir.path()), ["identity.json"]);
	}

	#[test]
	fn a_failed_replacement_cleans_up_its_temporary_file() {
		let dir = tempfile::tempdir().unwrap();
		let target = dir.path().join("target");
		std::fs::create_dir(&target).unwrap();

		assert!(write_private(&target, b"secret").is_err());
		assert_eq!(names(dir.path()), ["target"]);
	}

	#[test]
	fn replacements_are_complete_for_concurrent_readers() {
		const SIZE: usize = 16 * 1024;

		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("state.json");
		write_private(&file, &vec![b'0'; SIZE]).unwrap();

		let start = Barrier::new(5);
		std::thread::scope(|scope| {
			scope.spawn(|| {
				start.wait();
				for _ in 0..100 {
					let bytes = std::fs::read(&file).unwrap();
					assert_eq!(bytes.len(), SIZE);
					assert!((b'0'..=b'4').contains(&bytes[0]));
					assert!(bytes.iter().all(|byte| *byte == bytes[0]));
				}
			});

			for fill in b'1'..=b'4' {
				let (file, start) = (&file, &start);
				scope.spawn(move || {
					let contents = vec![fill; SIZE];
					start.wait();
					for _ in 0..25 {
						write_private(file, &contents).unwrap();
					}
				});
			}
		});

		assert_eq!(names(dir.path()), ["state.json"]);
	}

	fn names(dir: &Path) -> Vec<String> {
		let mut names: Vec<_> = std::fs::read_dir(dir)
			.unwrap()
			.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
			.collect();
		names.sort();
		names
	}
}
