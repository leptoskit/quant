//! Open the build from trusted directories and read the allowlist from verified
//! files.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use rustix::fs;
use rustix::fs::FileType;
use rustix::fs::Mode;
use rustix::fs::OFlags;
use rustix::fs::Stat;
use rustix::io::Errno;
use rustix::process::geteuid;

const READ: OFlags = OFlags::RDONLY.union(OFlags::CLOEXEC);
const OPEN: OFlags = READ.union(OFlags::NOFOLLOW);
const DIRECTORY: OFlags = OPEN.union(OFlags::DIRECTORY);

#[cfg(target_os = "linux")]
const SEARCH: OFlags = OFlags::PATH;
#[cfg(target_os = "macos")]
// Darwin's O_EXEC bit combined with O_DIRECTORY gives O_SEARCH.
const SEARCH: OFlags = OFlags::from_bits_retain(0x4000_0000);
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const SEARCH: OFlags = OFlags::RDONLY;
const DIRECTORY_LOOKUP: OFlags = SEARCH.union(OFlags::DIRECTORY).union(OFlags::CLOEXEC);

pub(super) struct Build {
	path: PathBuf,
	dir: OwnedFd,
}

struct Directory {
	fd: OwnedFd,
	shared: bool,
}

impl Build {
	/// Resolve the configured path starting at a checked system root. Only the
	/// configured path may traverse trusted symlinks, such as macOS's /var
	/// and /tmp.
	pub(super) fn open(path: &Path) -> io::Result<Self> {
		let mut pending = std::path::absolute(path)?;
		let mut components = pending.components();
		let mut resolved = PathBuf::from("/");
		let root = fs::open("/", DIRECTORY, Mode::empty()).context(&resolved)?;
		let mut dirs = vec![Directory::check(root, true).context(&resolved)?];
		let mut links = 0;

		while let Some(component) = components.next() {
			let name = match component {
				Component::RootDir => {
					resolved = PathBuf::from("/");
					dirs.truncate(1);
					continue;
				}
				Component::ParentDir => {
					if resolved.pop() {
						dirs.pop();
					}

					continue;
				}
				Component::Normal(name) => name,
				Component::CurDir => continue,
				Component::Prefix(_) => unreachable!("Unix paths have no prefixes"),
			};
			let parent = dirs.last().expect("the system root is always open");
			let entry = resolved.join(name);

			match fs::openat(&parent.fd, name, DIRECTORY, Mode::empty()) {
				Ok(fd) => {
					dirs.push(Directory::check(fd, true).context(&entry)?);
					resolved = entry;
				}
				Err(Errno::LOOP | Errno::NOTDIR) => {
					links += 1;
					if links > 40 {
						return Err(Errno::LOOP).context(&entry);
					}

					let target = parent.link_target(name).context(&entry)?;
					pending = target.join(components.as_path());
					components = pending.components();
				}
				Err(error) => return Err(error).context(&entry),
			}
		}

		let dir = dirs.pop().expect("the system root is always open");
		if dir.shared {
			return Err(writable()).context(&resolved);
		}

		Ok(Self {
			path: resolved,
			dir: dir.fd,
		})
	}

	/// Require separate directory trees before reading any allowlisted files.
	pub(super) fn require_disjoint_vault(&self, vault: &Path) -> io::Result<()> {
		// Follow the configured vault path with search access, as canonicalize
		// did.
		let vault_dir = fs::open(vault, DIRECTORY_LOOKUP, Mode::empty()).context(vault)?;
		let vault_stat = fs::fstat(&vault_dir).context(vault)?;
		let build_stat = fs::fstat(&self.dir).context(&self.path)?;

		if at_or_beneath(&self.dir, build_stat, &vault_stat).context(&self.path)?
			|| at_or_beneath(&vault_dir, vault_stat, &build_stat).context(vault)?
		{
			return Err(io::Error::new(
				io::ErrorKind::InvalidInput,
				"the product build and vault directories must be separate",
			));
		}

		Ok(())
	}

	/// Open each component of a fixed allowlist path relative to checked
	/// descriptors.
	pub(super) fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
		let mut opened = None;
		let mut resolved = self.path.clone();
		let mut names = path.components().peekable();

		while let Some(Component::Normal(name)) = names.next() {
			let parent = opened.as_ref().unwrap_or(&self.dir);
			resolved.push(name);

			if names.peek().is_none() {
				return read_file(parent, name).context(&resolved);
			}

			let fd = fs::openat(parent, name, DIRECTORY, Mode::empty()).context(&resolved)?;
			opened = Some(Directory::check(fd, false).context(&resolved)?.fd);
		}

		unreachable!("the asset allowlist contains only nonempty relative paths")
	}
}

/// Walk the opened directory's ancestry by identity, including the directory
/// itself. Case-equivalent names may resolve to the same inode.
fn at_or_beneath(dir: &OwnedFd, mut stat: Stat, ancestor: &Stat) -> io::Result<bool> {
	let mut current = None;

	loop {
		if same_directory(&stat, ancestor) {
			return Ok(true);
		}

		let parent = fs::openat(
			current.as_ref().unwrap_or(dir),
			"..",
			DIRECTORY_LOOKUP,
			Mode::empty(),
		)?;
		let parent_stat = fs::fstat(&parent)?;

		if same_directory(&stat, &parent_stat) {
			return Ok(false);
		}

		current = Some(parent);
		stat = parent_stat;
	}
}

/// Compare directory identities within and across filesystems.
fn same_directory(left: &Stat, right: &Stat) -> bool {
	left.st_dev == right.st_dev && left.st_ino == right.st_ino
}

impl Directory {
	/// Only third-party writes in a root-owned sticky ancestor are safe. The
	/// sticky bit protects the next entry once its owner has also passed
	/// the trust check.
	fn check(fd: OwnedFd, allow_shared_ancestor: bool) -> io::Result<Self> {
		let stat = fs::fstat(&fd)?;
		let mode = Mode::from_raw_mode(stat.st_mode);
		let shared = mode.intersects(Mode::WGRP | Mode::WOTH);

		check_owner(&stat)?;
		if shared && !(allow_shared_ancestor && stat.st_uid == 0 && mode.contains(Mode::SVTX)) {
			return Err(writable());
		}

		#[cfg(target_os = "macos")]
		check_acl(&fd)?;
		Ok(Self { fd, shared })
	}

	/// A link is read by name only within a checked, non-shared parent. On
	/// macOS its own ACL must also be checked because DELETE can authorize
	/// removal.
	fn link_target(&self, name: &OsStr) -> io::Result<PathBuf> {
		if self.shared {
			return Err(io::Error::new(
				io::ErrorKind::PermissionDenied,
				"cannot follow a symbolic link in a shared directory",
			));
		}

		#[cfg(target_os = "macos")]
		let stat = {
			// O_SYMLINK opens the link itself. Adding O_NOFOLLOW would reject
			// it.
			let link = fs::openat(
				&self.fd,
				name,
				READ | OFlags::SYMLINK | OFlags::NONBLOCK | OFlags::NOCTTY,
				Mode::empty(),
			)?;
			check_acl(&link)?;
			fs::fstat(&link)?
		};
		#[cfg(not(target_os = "macos"))]
		let stat = fs::statat(&self.fd, name, fs::AtFlags::SYMLINK_NOFOLLOW)?;

		if FileType::from_raw_mode(stat.st_mode) != FileType::Symlink {
			return Err(io::Error::new(
				io::ErrorKind::NotADirectory,
				"expected a product build directory",
			));
		}

		check_owner(&stat)?;
		let target = fs::readlinkat(&self.fd, name, Vec::new())?;
		Ok(PathBuf::from(OsStr::from_bytes(target.to_bytes())))
	}
}

/// Read exactly the inode that passed the type, owner and permissions checks.
fn read_file(dir: &OwnedFd, name: &OsStr) -> io::Result<Vec<u8>> {
	// A special file must fail validation without blocking the gateway.
	let fd = fs::openat(
		dir,
		name,
		OPEN | OFlags::NONBLOCK | OFlags::NOCTTY,
		Mode::empty(),
	)
	.map_err(|error| {
		if error == Errno::LOOP {
			return io::Error::new(
				io::ErrorKind::InvalidInput,
				"symbolic links cannot be served as product assets",
			);
		}

		error.into()
	})?;
	let stat = fs::fstat(&fd)?;

	if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile || stat.st_nlink != 1 {
		return Err(io::Error::new(
			io::ErrorKind::InvalidInput,
			"product assets must be regular files without hard links",
		));
	}

	check_owner(&stat)?;
	if Mode::from_raw_mode(stat.st_mode).intersects(Mode::WGRP | Mode::WOTH) {
		return Err(writable());
	}

	#[cfg(target_os = "macos")]
	check_acl(&fd)?;
	let mut body = Vec::new();
	File::from(fd).read_to_end(&mut body)?;
	Ok(body)
}

fn check_owner(stat: &Stat) -> io::Result<()> {
	if stat.st_uid != 0 && stat.st_uid != geteuid().as_raw() {
		return Err(io::Error::new(
			io::ErrorKind::PermissionDenied,
			"product assets and their paths must be owned by the gateway user or root",
		));
	}

	Ok(())
}

fn writable() -> io::Error {
	io::Error::new(
		io::ErrorKind::PermissionDenied,
		"product assets and their directories must not be group- or world-writable",
	)
}

/// Add the exact file or directory to startup errors while keeping the error
/// kind.
trait PathContext<T> {
	fn context(self, path: &Path) -> io::Result<T>;
}

impl<T, E: Into<io::Error>> PathContext<T> for Result<T, E> {
	fn context(self, path: &Path) -> io::Result<T> {
		self.map_err(|error| {
			let error = error.into();
			io::Error::new(error.kind(), format!("{}: {error}", path.display()))
		})
	}
}

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
use macos::check_acl;

#[cfg(test)]
mod tests;
