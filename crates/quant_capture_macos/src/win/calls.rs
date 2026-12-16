//! The `calls` source on Windows: a `comms.call` record for each call,
//! noticed from which apps are using the microphone.
//!
//! Windows keeps, per app, when it last started and stopped using the
//! microphone, for the privacy indicator and Settings, Privacy & security,
//! Microphone, under `CapabilityAccessManager\ConsentStore\microphone` in
//! the user's registry. An app that started and has not stopped holds the
//! microphone now. It reads only those times, never audio; the daemon keeps
//! the call's stretch of the rolling buffer once it ends.

use crate::calls::AudioUser;
use crate::config::CallsConfig;
use crate::threads::Context;

/// Where Windows records microphone use, under the current user.
const MICROPHONE: &str =
	r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

/// Desktop programs sit under this subkey, named by their path; Store apps
/// sit directly under the store, named by their package family.
const DESKTOP_APPS: &str = "NonPackaged";

/// Check for calls until stopped.
pub(crate) fn run(cx: &Context, config: &CallsConfig, gated: Option<&crate::RewindConfig>) {
	crate::call_capture::run(cx, config, gated, recording_apps);
}

/// The apps holding the microphone right now.
fn recording_apps() -> Result<Vec<AudioUser>, String> {
	let store = windows_registry::CURRENT_USER
		.open(MICROPHONE)
		.map_err(|error| {
			format!(
				"Windows keeps no record of microphone use here ({error}); turn on Settings, \
				 Privacy & security, Microphone, and \"Let desktop apps access your microphone\""
			)
		})?;
	let mut users = Vec::new();
	let names = store
		.keys()
		.map_err(|error| format!("could not read microphone use: {error}"))?;
	for name in names {
		if name.eq_ignore_ascii_case(DESKTOP_APPS) {
			let Ok(desktop) = store.open(&name) else {
				continue;
			};
			let Ok(programs) = desktop.keys() else {
				continue;
			};
			for program in programs {
				if desktop.open(&program).is_ok_and(|key| in_use(&key)) {
					users.extend(desktop_app(&program));
				}
			}
		} else if store.open(&name).is_ok_and(|key| in_use(&key)) {
			users.push(packaged_app(&name));
		}
	}
	Ok(users)
}

/// Whether the app behind `key` started using the microphone and has not
/// stopped: Windows clears the stop time while it is in use.
fn in_use(key: &windows_registry::Key) -> bool {
	let started = key.get_u64("LastUsedTimeStart").unwrap_or(0);
	let stopped = key.get_u64("LastUsedTimeStop").unwrap_or(u64::MAX);
	started != 0 && stopped == 0
}

/// A desktop program, from its key: the path with `#` for each `\`, such
/// as `C:#Program Files#Zoom#bin#Zoom.exe`. Quant itself is left out.
fn desktop_app(key_name: &str) -> Option<AudioUser> {
	let file = key_name.rsplit(['#', '\\']).next()?.to_owned();
	let stem = file
		.rsplit_once('.')
		.map_or(file.as_str(), |(stem, _)| stem)
		.to_owned();
	if stem.to_ascii_lowercase().starts_with("quant") {
		return None;
	}
	Some(AudioUser {
		pid: 0,
		bundle_id: Some(file),
		name: Some(stem),
		input: true,
	})
}

/// A Store app, from its package family name, such as
/// `MSTeams_8wekyb3d8bbwe`.
fn packaged_app(family: &str) -> AudioUser {
	let name = family
		.split_once('_')
		.map_or(family, |(name, _)| name)
		.to_owned();
	AudioUser {
		pid: 0,
		bundle_id: Some(family.to_owned()),
		name: Some(name),
		input: true,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_desktop_programs_after_their_file_and_skips_quant() {
		let zoom = desktop_app("C:#Program Files#Zoom#bin#Zoom.exe").unwrap();
		assert_eq!(zoom.bundle_id.as_deref(), Some("Zoom.exe"));
		assert_eq!(zoom.name.as_deref(), Some("Zoom"));
		assert!(desktop_app("C:#Users#me#.cargo#bin#quantd.exe").is_none());
		let teams = packaged_app("MSTeams_8wekyb3d8bbwe");
		assert_eq!(teams.name.as_deref(), Some("MSTeams"));
	}
}
