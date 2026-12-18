//! The Mac install offer: source instructions today, and the signed Apple
//! silicon archive only once it is actually published.

use crate::components::REPOSITORY;

/// Whether the signed, notarized Apple silicon archive is published.
///
/// Keep this `false` until the whelmo Mac app is Developer ID signed,
/// notarized, stapled and accepted by Gatekeeper, and `Quant-macos-arm64.zip`
/// is uploaded to the latest GitHub release. The download URL is stable, so
/// turning this on early would put a dead link on the page.
pub const MACOS_RELEASE_AVAILABLE: bool = false;

/// The macOS source install guide.
pub const SOURCE_GUIDE: &str = "https://github.com/leptoskit/whelmo/blob/main/docs/start-here.md";

/// The stable direct URL of the signed, notarized Apple silicon archive.
pub const MACOS_DOWNLOAD: &str =
	"https://github.com/leptoskit/whelmo/releases/latest/download/Quant-macos-arm64.zip";

/// A link in the install copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallLink {
	/// The visible link text.
	pub label: &'static str,
	/// The accessible name when it adds detail the visible text leaves out.
	pub accessibility_label: &'static str,
	/// The destination URL.
	pub href: &'static str,
}

/// The install actions and copy for one release state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallCopy {
	/// The primary action in the hero and the start section.
	pub primary: InstallLink,
	/// The action beside it in the start section.
	pub secondary: InstallLink,
	/// One honest line about where whelmo stands.
	pub status: &'static str,
}

const FROM_SOURCE: InstallLink = InstallLink {
	label: "Install from source",
	accessibility_label: "Install whelmo from source on Mac",
	href: SOURCE_GUIDE,
};

const READ_SOURCE: InstallLink = InstallLink {
	label: "Read the source",
	accessibility_label: "Read the whelmo source",
	href: REPOSITORY,
};

const DOWNLOAD: InstallLink = InstallLink {
	label: "Download for Mac",
	accessibility_label: "Download whelmo for Apple silicon Mac",
	href: MACOS_DOWNLOAD,
};

/// What installing the service does, said before anyone runs it.
///
/// `quant service install` writes a `RunAtLoad` launch agent and bootstraps
/// it immediately (`crates/quant_cli/src/service.rs`). The daemon starts
/// capture unless given `--no-capture`, and the `CaptureConfig` defaults
/// enable Rewind (24h, microphone and system audio) and call recording
/// (`crates/quant_capture_macos/src/config.rs`). The source guide has the
/// full list and how to try it without recording.
pub const CAPTURE_WARNING: &str =
	"Installing the service starts recording immediately, including microphone and call audio.";

const SOURCE_COPY: InstallCopy = InstallCopy {
	primary: FROM_SOURCE,
	secondary: READ_SOURCE,
	status: "Early days: a Mac, from source. No signed download yet; phone apps aren't released.",
};

const DOWNLOAD_COPY: InstallCopy = InstallCopy {
	primary: DOWNLOAD,
	secondary: FROM_SOURCE,
	status: "Early days. A signed download for Apple silicon Macs. Phone apps aren't released.",
};

/// The install copy for the selected release state.
#[must_use]
pub const fn install_copy(release_available: bool) -> &'static InstallCopy {
	if release_available {
		&DOWNLOAD_COPY
	} else {
		&SOURCE_COPY
	}
}
