//! Short-lived recording status for the Wear OS host's system surfaces.

use std::io;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use jiff::SignedDuration;
use jiff::Timestamp;
use quant_model::phone::Link;
use quant_model::phone::Snapshot;
use quant_model::phone::Storage;

const FILE_NAME: &str = "quant-watch-status-v1";
const REFRESH_INTERVAL: SignedDuration = SignedDuration::from_mins(1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
	Recording,
	Paused,
}

impl Status {
	fn from_snapshot(snapshot: &Snapshot) -> Option<Self> {
		if snapshot.link != Link::Ready || snapshot.storage != Storage::Open {
			return None;
		}

		Some(if snapshot.collecting {
			Self::Recording
		} else {
			Self::Paused
		})
	}

	fn wire(self) -> &'static str {
		match self {
			Self::Recording => "recording",
			Self::Paused => "paused",
		}
	}
}

pub(crate) struct Publisher {
	cache: PathBuf,
	last: Option<(Option<Status>, Timestamp)>,
}

impl Publisher {
	pub(crate) fn new(cache: &Path) -> Self {
		Self {
			cache: cache.to_path_buf(),
			last: None,
		}
	}

	pub(crate) fn publish(&mut self, snapshot: &Snapshot, now: Timestamp) {
		let status = Status::from_snapshot(snapshot);

		if let Some((previous, at)) = self.last
			&& status == previous
			&& (status.is_none() || (at <= now && now.duration_since(at) < REFRESH_INTERVAL))
		{
			return;
		}

		// The cache may be evicted or unwritable. This surface expires on its
		// own, and the next worker publication can retry a failed update.
		if self.write(status, now).is_ok() {
			self.last = Some((status, now));
		}
	}

	fn write(&self, status: Option<Status>, now: Timestamp) -> io::Result<()> {
		let file = self.cache.join(FILE_NAME);
		let Some(status) = status else {
			return match std::fs::remove_file(file) {
				Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
				result => result,
			};
		};
		let mut temp = tempfile::NamedTempFile::new_in(&self.cache)?;
		write!(temp, "{} {}", status.wire(), now.as_millisecond())?;
		temp.persist(file)?;
		Ok(())
	}
}
