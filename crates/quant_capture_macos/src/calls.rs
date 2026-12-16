//! Noticing calls from which apps are using the microphone.
//!
//! macOS says, for every process with audio open, whether it is recording
//! (input) or playing (output). A calling app that is recording is on a
//! call. Nothing here ever reads audio: the `rewind` buffer already holds
//! it, and the daemon keeps a call's stretch of it once the call ends.
//!
//! The tracker is plain data so it can be tested anywhere; the macOS poller
//! in `macos::calls` feeds it.

use jiff::SignedDuration;
use jiff::Timestamp;

use crate::config::CallsConfig;

/// A calling app Quant knows by name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KnownApp {
	/// Bundle id pattern or process name; a trailing `*` matches any suffix.
	pub(crate) pattern: &'static str,
	/// What to call it.
	pub(crate) name: &'static str,
	/// A browser, counted only when `browsers` is on.
	pub(crate) browser: bool,
}

const fn app(pattern: &'static str, name: &'static str) -> KnownApp {
	KnownApp {
		pattern,
		name,
		browser: false,
	}
}

const fn browser(pattern: &'static str, name: &'static str) -> KnownApp {
	KnownApp {
		pattern,
		name,
		browser: true,
	}
}

/// Apps and browsers whose microphone use counts as a call. `FaceTime`, and
/// phone calls relayed to the Mac, run their audio in `avconferenced`.
pub(crate) const KNOWN_APPS: &[KnownApp] = &[
	app("us.zoom.*", "Zoom"),
	app("com.apple.FaceTime", "FaceTime"),
	app("com.apple.avconferenced", "FaceTime"),
	app("avconferenced", "FaceTime"),
	app("com.microsoft.teams*", "Teams"),
	app("com.tinyspeck.slackmacgap*", "Slack"),
	app("com.hnc.Discord*", "Discord"),
	app("net.whatsapp.WhatsApp*", "WhatsApp"),
	app("desktop.WhatsApp*", "WhatsApp"),
	app("com.cisco.webex*", "Webex"),
	app("Cisco-Systems.Spark*", "Webex"),
	app("ru.keepcoder.Telegram*", "Telegram"),
	app("org.telegram.desktop*", "Telegram"),
	app("org.whispersystems.signal-desktop*", "Signal"),
	app("com.skype.skype*", "Skype"),
	app("com.google.meet*", "Google Meet"),
	app("com.ringcentral.*", "RingCentral"),
	app("com.goto.*", "GoTo Meeting"),
	app("com.logmein.GoToMeeting*", "GoTo Meeting"),
	app("com.bluejeans.*", "BlueJeans"),
	app("com.amazon.Amazon-Chime*", "Chime"),
	app("com.around.*", "Around"),
	// Linux: the sound server names a recording app by its process binary
	// and its own application name.
	app("zoom", "Zoom"),
	app("zoom.real", "Zoom"),
	app("ZOOM VoiceEngine", "Zoom"),
	app("teams-for-linux", "Teams"),
	app("teams", "Teams"),
	app("slack", "Slack"),
	app("discord*", "Discord"),
	app("signal-desktop*", "Signal"),
	app("telegram-desktop*", "Telegram"),
	app("skypeforlinux", "Skype"),
	app("whatsapp*", "WhatsApp"),
	app("webex*", "Webex"),
	// Windows: Settings names a desktop program by its file and a Store
	// app by its package family.
	app("zoom.exe", "Zoom"),
	app("ms-teams.exe", "Teams"),
	app("teams.exe", "Teams"),
	app("MSTeams_*", "Teams"),
	app("slack.exe", "Slack"),
	app("signal.exe", "Signal"),
	app("telegram.exe", "Telegram"),
	app("skype.exe", "Skype"),
	app("Microsoft.SkypeApp_*", "Skype"),
	app("5319275A.WhatsAppDesktop_*", "WhatsApp"),
	app("CiscoCollabHost.exe", "Webex"),
	app("atmgr.exe", "Webex"),
	app("ringcentral.exe", "RingCentral"),
	app("g2mcomm.exe", "GoTo Meeting"),
	browser("com.apple.Safari*", "Safari"),
	browser("com.apple.WebKit.GPU", "Safari"),
	browser("com.google.Chrome*", "Chrome"),
	browser("com.microsoft.edgemac*", "Edge"),
	browser("company.thebrowser.*", "Arc"),
	browser("org.mozilla.firefox*", "Firefox"),
	browser("com.brave.Browser*", "Brave"),
	browser("com.operasoftware.Opera*", "Opera"),
	browser("com.vivaldi.Vivaldi*", "Vivaldi"),
	browser("chrome", "Chrome"),
	browser("google-chrome*", "Chrome"),
	browser("Google Chrome", "Chrome"),
	browser("chromium*", "Chromium"),
	browser("firefox*", "Firefox"),
	browser("brave*", "Brave"),
	browser("msedge", "Edge"),
	browser("microsoft-edge*", "Edge"),
	browser("vivaldi*", "Vivaldi"),
	browser("opera*", "Opera"),
	browser("chrome.exe", "Chrome"),
	browser("msedge.exe", "Edge"),
	browser("TheBrowserCompany.Arc_*", "Arc"),
];

/// A process with audio open, as the system reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioUser {
	/// Its process id.
	pub pid: i32,
	/// Its bundle id, when it has one.
	pub bundle_id: Option<String>,
	/// Its process name.
	pub name: Option<String>,
	/// Whether it is recording.
	pub input: bool,
}

/// A call, once it is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
	/// The app, such as "Zoom".
	pub app: String,
	/// Its bundle id, when it has one.
	pub bundle_id: Option<String>,
	/// Whether it was a browser tab.
	pub browser: bool,
	/// When the microphone was first seen in use.
	pub start: Timestamp,
	/// When it was last seen in use.
	pub end: Timestamp,
}

impl Call {
	/// How long it lasted.
	pub fn duration(&self) -> SignedDuration {
		self.end.duration_since(self.start)
	}
}

/// Matches processes against the configured apps.
#[derive(Clone, Debug)]
struct Matcher {
	patterns: Vec<String>,
	browsers: bool,
}

impl Matcher {
	fn new(config: &CallsConfig) -> Self {
		Self {
			patterns: config
				.apps
				.iter()
				.map(|pattern| pattern.trim().to_lowercase())
				.filter(|pattern| !pattern.is_empty() && pattern != "*")
				.collect(),
			browsers: config.browsers,
		}
	}

	/// The call a recording process stands for: its display name and
	/// whether it is a browser.
	fn call_app(&self, user: &AudioUser) -> Option<(String, bool)> {
		if !user.input {
			return None;
		}
		let ids: Vec<&str> = [user.bundle_id.as_deref(), user.name.as_deref()]
			.into_iter()
			.flatten()
			.collect();
		let known = KNOWN_APPS
			.iter()
			.find(|known| ids.iter().any(|id| matches(known.pattern, id)));
		if self.browsers
			&& let Some(known) = known.filter(|known| known.browser)
		{
			return Some((known.name.to_owned(), true));
		}
		let configured = self
			.patterns
			.iter()
			.any(|pattern| ids.iter().any(|id| matches(pattern, id)));
		if !configured {
			return None;
		}
		let name = known
			.filter(|known| !known.browser)
			.map(|known| known.name.to_owned())
			.or_else(|| user.name.clone())
			.or_else(|| {
				user.bundle_id
					.as_deref()
					.and_then(|id| id.rsplit('.').next())
					.map(str::to_owned)
			})
			.unwrap_or_else(|| "an app".to_owned());
		Some((name, false))
	}
}

/// Whether `id` matches `pattern`, ignoring case. A trailing `*` matches any
/// suffix.
fn matches(pattern: &str, id: &str) -> bool {
	let pattern = pattern.to_lowercase();
	let id = id.to_lowercase();
	match pattern.strip_suffix('*') {
		Some(prefix) => id.starts_with(prefix),
		None => id == pattern,
	}
}

#[derive(Clone, Debug)]
struct Open {
	app: String,
	bundle_id: Option<String>,
	browser: bool,
	start: Timestamp,
	last_seen: Timestamp,
}

impl Open {
	fn close(self) -> Call {
		Call {
			app: self.app,
			bundle_id: self.bundle_id,
			browser: self.browser,
			start: self.start,
			end: self.last_seen,
		}
	}
}

/// Follows calls from one poll to the next.
#[derive(Clone, Debug)]
pub struct CallTracker {
	matcher: Matcher,
	open: Option<Open>,
	detected: bool,
	end_after: SignedDuration,
	min: SignedDuration,
}

impl CallTracker {
	/// A tracker for these settings.
	pub fn new(config: &CallsConfig) -> Self {
		Self {
			matcher: Matcher::new(config),
			open: None,
			detected: false,
			end_after: SignedDuration::from_secs(i64::from(config.end_after_secs.max(1))),
			min: SignedDuration::from_secs(i64::from(config.min_secs)),
		}
	}

	/// The app of the call in progress.
	pub fn current(&self) -> Option<(&str, Timestamp)> {
		self.open
			.as_ref()
			.map(|open| (open.app.as_str(), open.start))
	}

	/// A call can stay open across a brief gap, but its audio must stop
	/// on the first poll without a matching app.
	#[cfg(capture)]
	pub(crate) fn detected(&self) -> bool {
		self.detected
	}

	/// Take one look at the processes using audio. Returns a call that has
	/// just ended and lasted long enough to count.
	pub fn observe(&mut self, users: &[AudioUser], now: Timestamp) -> Option<Call> {
		let found: Vec<(String, bool, Option<String>)> = users
			.iter()
			.filter_map(|user| {
				self.matcher
					.call_app(user)
					.map(|(app, browser)| (app, browser, user.bundle_id.clone()))
			})
			.collect();
		self.detected = !found.is_empty();
		let mut ended = None;
		if let Some(open) = &mut self.open {
			let stale = now.duration_since(open.last_seen) > self.end_after;
			let still = found.iter().any(|(app, ..)| *app == open.app);
			if still && !stale {
				open.last_seen = now;
				return None;
			}
			// Over: the app let go of the microphone for long enough, another
			// app took over, or the Mac slept through the end.
			if stale || !found.is_empty() {
				ended = self.open.take().map(Open::close);
			}
		}
		if self.open.is_none()
			&& let Some((app, browser, bundle_id)) = pick(found)
		{
			self.open = Some(Open {
				app,
				bundle_id,
				browser,
				start: now,
				last_seen: now,
			});
		}
		ended.filter(|call| call.duration() >= self.min)
	}

	/// End the call in progress, if any, as of its last sighting. Called
	/// when capture stops.
	pub fn close(&mut self) -> Option<Call> {
		self.detected = false;
		self.open
			.take()
			.map(Open::close)
			.filter(|call| call.duration() >= self.min)
	}
}

/// A calling app wins over a browser, which may only be dictation.
fn pick(mut found: Vec<(String, bool, Option<String>)>) -> Option<(String, bool, Option<String>)> {
	found.sort_by_key(|(_, browser, _)| *browser);
	found.into_iter().next()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn at(seconds: i64) -> Timestamp {
		Timestamp::UNIX_EPOCH
			+ SignedDuration::from_hours(500_000)
			+ SignedDuration::from_secs(seconds)
	}

	fn user(bundle_id: &str, input: bool) -> AudioUser {
		AudioUser {
			pid: 100,
			bundle_id: Some(bundle_id.to_owned()),
			name: None,
			input,
		}
	}

	fn run(tracker: &mut CallTracker, polls: &[(i64, Vec<AudioUser>)]) -> Vec<Call> {
		polls
			.iter()
			.filter_map(|(second, users)| tracker.observe(users, at(*second)))
			.collect()
	}

	#[test]
	#[cfg(capture)]
	fn calls_only_stops_on_the_first_gap_even_while_the_call_is_open() {
		let mut tracker = CallTracker::new(&CallsConfig::default());
		tracker.observe(&[user("us.zoom.xos", true)], at(0));
		assert!(tracker.detected());
		tracker.observe(&[], at(2));
		assert!(!tracker.detected());
		assert!(tracker.current().is_some());
		tracker.observe(&[user("us.zoom.xos", true)], at(4));
		assert!(tracker.detected());
	}

	#[test]
	fn a_zoom_meeting_is_one_call_from_first_to_last_sighting() {
		let mut tracker = CallTracker::new(&CallsConfig::default());
		let mut polls: Vec<(i64, Vec<AudioUser>)> = (0..=30)
			.map(|step| (step * 2, vec![user("us.zoom.xos", true)]))
			.collect();
		// A short dropout (muting, a device switch) does not end it.
		polls[10].1.clear();
		polls.push((70, Vec::new()));
		polls.push((72, Vec::new()));
		let calls = run(&mut tracker, &polls);
		assert_eq!(calls.len(), 1);
		assert_eq!(calls[0].app, "Zoom");
		assert_eq!(calls[0].bundle_id.as_deref(), Some("us.zoom.xos"));
		assert!(!calls[0].browser);
		assert_eq!((calls[0].start, calls[0].end), (at(0), at(60)));
		assert!(tracker.current().is_none());
	}

	#[test]
	fn playing_audio_or_a_short_voice_note_is_not_a_call() {
		let mut tracker = CallTracker::new(&CallsConfig::default());
		let calls = run(
			&mut tracker,
			&[
				(0, vec![user("us.zoom.xos", false)]),
				(2, vec![user("net.whatsapp.WhatsApp", true)]),
				(10, vec![user("net.whatsapp.WhatsApp", true)]),
				(30, Vec::new()),
				(32, vec![user("com.apple.Music", true)]),
			],
		);
		assert!(calls.is_empty(), "{calls:?}");
	}

	#[test]
	fn browsers_count_only_when_asked_and_lose_to_calling_apps() {
		let mut config = CallsConfig::default();
		let chrome = user("com.google.Chrome.helper", true);
		let mut tracker = CallTracker::new(&config);
		tracker.observe(std::slice::from_ref(&chrome), at(0));
		assert_eq!(tracker.current().map(|(app, _)| app), Some("Chrome"));
		let mut polls: Vec<(i64, Vec<AudioUser>)> = (1..=15)
			.map(|step| (step * 2, vec![chrome.clone()]))
			.collect();
		polls.push((50, Vec::new()));
		let calls = run(&mut tracker, &polls);
		assert!(
			calls
				.first()
				.is_some_and(|call| call.browser && call.app == "Chrome")
		);

		let mut tracker = CallTracker::new(&config);
		tracker.observe(&[chrome.clone(), user("com.microsoft.teams2", true)], at(0));
		assert_eq!(tracker.current().map(|(app, _)| app), Some("Teams"));

		config.browsers = false;
		let mut tracker = CallTracker::new(&config);
		tracker.observe(&[chrome], at(0));
		assert!(tracker.current().is_none());
	}

	#[test]
	fn facetime_audio_runs_in_a_daemon_found_by_process_name() {
		let mut tracker = CallTracker::new(&CallsConfig::default());
		let daemon = AudioUser {
			pid: 7,
			bundle_id: None,
			name: Some("avconferenced".to_owned()),
			input: true,
		};
		tracker.observe(&[daemon], at(0));
		assert_eq!(tracker.current().map(|(app, _)| app), Some("FaceTime"));
	}

	#[test]
	fn configured_apps_are_named_after_their_process() {
		let config = CallsConfig {
			apps: vec!["com.example.Huddle*".to_owned()],
			..CallsConfig::default()
		};
		let mut tracker = CallTracker::new(&config);
		let huddle = AudioUser {
			pid: 9,
			bundle_id: Some("com.example.huddle.helper".to_owned()),
			name: Some("Huddle Helper".to_owned()),
			input: true,
		};
		tracker.observe(&[huddle], at(0));
		assert_eq!(tracker.current().map(|(app, _)| app), Some("Huddle Helper"));
		// Zoom is no longer in the list.
		let mut tracker = CallTracker::new(&config);
		tracker.observe(&[user("us.zoom.xos", true)], at(0));
		assert!(tracker.current().is_none());
	}

	#[test]
	fn switching_apps_or_sleeping_ends_the_call() {
		let mut tracker = CallTracker::new(&CallsConfig::default());
		let polls: Vec<(i64, Vec<AudioUser>)> = (0..=15)
			.map(|step| (step * 2, vec![user("us.zoom.xos", true)]))
			.chain([(32, vec![user("com.apple.FaceTime", true)])])
			.collect();
		let calls = run(&mut tracker, &polls);
		assert_eq!(calls.len(), 1);
		assert_eq!((calls[0].app.as_str(), calls[0].end), ("Zoom", at(30)));
		assert_eq!(tracker.current().map(|(app, _)| app), Some("FaceTime"));

		// The Mac slept mid-call: the call ends at the last sighting.
		let mut tracker = CallTracker::new(&CallsConfig::default());
		let mut polls: Vec<(i64, Vec<AudioUser>)> = (0..=15)
			.map(|step| (step * 2, vec![user("us.zoom.xos", true)]))
			.collect();
		polls.push((4000, vec![user("us.zoom.xos", true)]));
		let calls = run(&mut tracker, &polls);
		assert_eq!(calls.len(), 1);
		assert_eq!(calls[0].end, at(30));
		assert_eq!(tracker.current().map(|(_, start)| start), Some(at(4000)));
	}

	#[test]
	fn closing_flushes_the_call_in_progress() {
		let mut tracker = CallTracker::new(&CallsConfig::default());
		for step in 0..=15 {
			tracker.observe(&[user("us.zoom.xos", true)], at(step * 2));
		}
		let call = tracker.close().unwrap();
		assert_eq!((call.start, call.end), (at(0), at(30)));
		assert!(tracker.close().is_none());
	}

	#[test]
	fn linux_calling_apps_and_browsers_are_known_by_process() {
		let mut tracker = CallTracker::new(&CallsConfig::default());
		let zoom = AudioUser {
			pid: 7,
			bundle_id: Some("zoom".to_owned()),
			name: Some("ZOOM VoiceEngine".to_owned()),
			input: true,
		};
		let meet = AudioUser {
			pid: 8,
			bundle_id: Some("chrome".to_owned()),
			name: Some("Google Chrome".to_owned()),
			input: true,
		};
		let polls: Vec<(i64, Vec<AudioUser>)> = (0..=15)
			.map(|step| (step * 2, vec![meet.clone(), zoom.clone()]))
			.chain([(60, Vec::new())])
			.collect();
		let calls = run(&mut tracker, &polls);
		assert_eq!(calls.len(), 1);
		assert_eq!(calls[0].app, "Zoom");
		let polls: Vec<(i64, Vec<AudioUser>)> = (40..=60)
			.map(|step| (step * 2, vec![meet.clone()]))
			.chain([(200, Vec::new())])
			.collect();
		let calls = run(&mut tracker, &polls);
		assert_eq!(calls.len(), 1);
		assert_eq!((calls[0].app.as_str(), calls[0].browser), ("Chrome", true));
	}

	#[test]
	fn windows_calling_apps_and_browsers_are_known_by_program() {
		let config = CallsConfig::default();
		let mut tracker = CallTracker::new(&config);
		let windows_app = |file: &str, stem: &str| {
			AudioUser {
				pid: 0,
				bundle_id: Some(file.to_owned()),
				name: Some(stem.to_owned()),
				input: true,
			}
		};
		for (file, stem, app) in [
			("Zoom.exe", "Zoom", "Zoom"),
			("ms-teams.exe", "ms-teams", "Teams"),
			("MSTeams_8wekyb3d8bbwe", "MSTeams", "Teams"),
			("Discord.exe", "Discord", "Discord"),
			("msedge.exe", "msedge", "Edge"),
		] {
			let started = tracker.observe(&[windows_app(file, stem)], at(0));
			assert!(started.is_none());
			assert_eq!(tracker.current().map(|(name, _)| name), Some(app), "{file}");
			tracker.close();
		}
	}

	#[test]
	fn defaults_list_calling_apps_but_not_browsers() {
		let apps = crate::config::default_call_apps();
		assert!(apps.iter().any(|app| app == "com.apple.FaceTime"));
		assert!(!apps.iter().any(|app| app.starts_with("com.google.Chrome")));
	}
}
