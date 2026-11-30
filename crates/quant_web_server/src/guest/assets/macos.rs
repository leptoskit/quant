//! Darwin ACL grants can authorize writes and deletion beyond the POSIX mode
//! bits.

use std::ffi::c_int;
use std::ffi::c_void;
use std::io;
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;
use std::ptr::NonNull;
use std::ptr::{self};

use rustix::io::Errno;

// From the macOS SDK's <sys/acl.h>. libc does not expose the Darwin ACL API.
const ACL_TYPE_EXTENDED: c_int = 0x100;
const ACL_EXTENDED_ALLOW: c_int = 1;
const ACL_EXTENDED_DENY: c_int = 2;
const ACL_FIRST_ENTRY: c_int = 0;
const ACL_NEXT_ENTRY: c_int = -1;

const READ_ONLY_PERMISSIONS: u64 = (1 << 1) // Read data or list a directory.
	| (1 << 3) // Execute or search a directory.
	| (1 << 7) // Read attributes.
	| (1 << 9) // Read extended attributes.
	| (1 << 11) // Read security attributes.
	| (1 << 20); // Synchronize.

#[allow(unsafe_code)]
unsafe extern "C" {
	fn acl_get_fd_np(fd: c_int, acl_type: c_int) -> *mut c_void;
	fn acl_get_entry(acl: *mut c_void, index: c_int, entry: *mut *mut c_void) -> c_int;
	fn acl_get_tag_type(entry: *mut c_void, tag: *mut c_int) -> c_int;
	fn acl_get_permset_mask_np(entry: *mut c_void, mask: *mut u64) -> c_int;
	fn acl_free(acl: *mut c_void) -> c_int;
}

struct Acl(NonNull<c_void>);

impl Drop for Acl {
	#[allow(unsafe_code)]
	fn drop(&mut self) {
		// SAFETY: this ACL came from acl_get_fd_np and is released once.
		unsafe { acl_free(self.0.as_ptr()) };
	}
}

/// Reject ACL grants that can change files or their directory entries.
#[allow(unsafe_code)]
pub(super) fn check_acl(fd: &OwnedFd) -> io::Result<()> {
	// SAFETY: fd remains open throughout the call.
	let Some(acl) = NonNull::new(unsafe { acl_get_fd_np(fd.as_raw_fd(), ACL_TYPE_EXTENDED) })
	else {
		let error = io::Error::last_os_error();
		// Darwin returns ENOENT for an absent ACL on an existing descriptor.
		return if error.raw_os_error() == Some(Errno::NOENT.raw_os_error()) {
			Ok(())
		} else {
			Err(error)
		};
	};

	let acl = Acl(acl);
	let mut index = ACL_FIRST_ENTRY;
	loop {
		let mut entry = ptr::null_mut();
		// SAFETY: acl is live and entry points to writable storage.
		if unsafe { acl_get_entry(acl.0.as_ptr(), index, &raw mut entry) } != 0 {
			let error = io::Error::last_os_error();
			// With a valid ACL and iteration index, EINVAL marks the end.
			return if error.raw_os_error() == Some(Errno::INVAL.raw_os_error()) {
				Ok(())
			} else {
				Err(error)
			};
		}

		let mut tag = 0;
		// SAFETY: entry belongs to the live ACL and tag points to writable
		// storage.
		if unsafe { acl_get_tag_type(entry, &raw mut tag) } != 0 {
			return Err(io::Error::last_os_error());
		}

		index = ACL_NEXT_ENTRY;
		if tag == ACL_EXTENDED_DENY {
			continue;
		}

		let mut permissions = 0;
		// SAFETY: entry belongs to the live ACL and permissions is writable
		// storage.
		if unsafe { acl_get_permset_mask_np(entry, &raw mut permissions) } != 0 {
			return Err(io::Error::last_os_error());
		}

		if tag != ACL_EXTENDED_ALLOW || permissions & !READ_ONLY_PERMISSIONS != 0 {
			return Err(io::Error::new(
				io::ErrorKind::PermissionDenied,
				"macOS ACL grants must not allow changes to product assets or their paths",
			));
		}
	}
}
