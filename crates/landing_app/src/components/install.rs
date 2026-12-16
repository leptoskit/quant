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
	/// The primary action in the hero and closing sections.
	pub primary: InstallLink,
	/// The closing action beside the primary one.
	pub secondary: InstallLink,
	/// The note under the hero actions.
	pub hero_note: &'static str,
	/// The closing lede.
	pub lede: &'static str,
	/// The heading over the closing steps.
	pub steps_title: &'static str,
	/// The capture warning shown before the service install step.
	pub service_warning: &'static str,
	/// Build and vault setup steps, shown before [`Self::service_warning`].
	pub setup_steps: [&'static str; 2],
	/// Optional no-capture and service install steps, shown after the warning.
	pub start_steps: [&'static str; 2],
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

// `quant service install` writes a RunAtLoad LaunchAgent and bootstraps it
// immediately (crates/quant_cli/src/service.rs). The daemon starts capture
// unless given `--no-capture`, and CaptureConfig defaults enable Rewind (24h,
// microphone and system audio), calls, screenshots, apps and input counts
// (crates/quant_capture_macos/src/config.rs).
const SERVICE_WARNING: &str = "Before quant service install: it starts the daemon and capture \
                               immediately and at every login. Defaults include Rewind's 24-hour \
                               microphone and system-audio buffer, call recording, screenshots, \
                               app tracking and input counts.";

const SOURCE_COPY: InstallCopy = InstallCopy {
	primary: FROM_SOURCE,
	secondary: READ_SOURCE,
	hero_note: "Open source, free, and honestly early. Install from source on your Mac; there is \
	            no signed download yet.",
	lede: "whelmo installs from source on your Mac today. There is no signed download yet. The \
	       command-line executable keeps its original name, quant, so existing scripts still work.",
	steps_title: "Build it, then open your vault",
	service_warning: SERVICE_WARNING,
	setup_steps: [
		"1. In a checkout, run cargo install --path crates/quant_cli (Rust and Xcode first).",
		"2. Run quant init and choose a passphrase; the key also goes in your keychain.",
	],
	start_steps: [
		"3. To try it without recording, run quant daemon --no-capture in the foreground.",
		"4. When ready, run quant service install. Pause or resume with quant capture pause and \
		 quant capture resume.",
	],
};

const DOWNLOAD_COPY: InstallCopy = InstallCopy {
	primary: DOWNLOAD,
	secondary: FROM_SOURCE,
	hero_note: "Open source, free, and honestly early. Download for Apple silicon Macs, or \
	            install from source.",
	lede: "Download whelmo for Apple silicon Macs (M-series). The archive is signed and \
	       notarized; for an Intel Mac or to build it yourself, use the source guide.",
	steps_title: "Install the app, then open your vault",
	service_warning: SERVICE_WARNING,
	setup_steps: [
		"1. Download Quant-macos-arm64.zip, unzip it, and move Quant.app to /Applications.",
		"2. Run /Applications/Quant.app/Contents/MacOS/quant init and choose a passphrase; the \
		 key also goes in your keychain.",
	],
	start_steps: [
		"3. To try it without recording, run /Applications/Quant.app/Contents/MacOS/quant daemon \
		 --no-capture in the foreground.",
		"4. When ready, run /Applications/Quant.app/Contents/MacOS/quant service install. Pause \
		 or resume with quant capture pause and quant capture resume.",
	],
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
