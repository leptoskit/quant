//! What the Quant desktop window and its native service say to each other,
//! and in [`phone`] what the phone's screen and its service say.
//!
//! The window is a Wasm guest. It never talks to the daemon: it asks the
//! native service, which holds the signed client and the owner session, and
//! renders the [`Snapshot`] the service sends back. Everything here is plain
//! data, already worded and formatted for display, so the guest needs no
//! clock, time zone, or Quant crate.

#[cfg(feature = "phone")]
pub mod phone;

use serde::Deserialize;
use serde::Serialize;

/// The result of an action.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Notice {
	/// What happened.
	pub text: String,
	/// Whether it went wrong.
	pub error: bool,
}

#[cfg(feature = "desktop")]
pub use desktop::*;

#[cfg(feature = "desktop")]
mod desktop {
	use serde::Deserialize;
	use serde::Serialize;

	use super::Notice;

	/// The service's capability name.
	pub const SERVICE: &str = "quant-desktop";

	/// Wait for a snapshot newer than the version sent (a little-endian `u64`).
	/// Answers a JSON [`Snapshot`].
	pub const WATCH: u32 = 1;

	/// Run a JSON [`Command`]. Answers a JSON [`Reply`].
	pub const COMMAND: u32 = 2;

	/// The scopes the desktop app pairs with: saving the rolling audio buffer,
	/// listing saved moments, and playing them back.
	pub const DESKTOP_SCOPES: [&str; 3] = ["audio:write", "audio:read", "audio:raw"];

	/// Everything the window shows.
	#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
	pub struct Snapshot {
		/// Session-only desktop backup controls.
		#[serde(default)]
		pub drive: DriveView,
		/// Bumped whenever anything below changes.
		pub version: u64,
		/// The status line, as the tray shows it.
		pub headline: String,
		/// How this app stands with the daemon.
		pub link: Link,
		/// The daemon's version, once it answered.
		pub daemon: Option<String>,
		/// Whether the owner paused capture.
		pub paused: bool,
		/// Capture sources.
		pub sources: Vec<SourceRow>,
		/// Saved moments, newest first.
		pub moments: Vec<Moment>,
		/// The owner session, when unlocked.
		pub owner: Option<OwnerView>,
		/// Why the window asks for the passphrase, such as "Unlock to pause
		/// capture".
		pub unlock_reason: Option<String>,
		/// The result of the last action, such as "Saved the last 15 minutes".
		pub notice: Option<Notice>,
		/// Whether Quant opens at login, when the system can say.
		pub opens_at_login: Option<bool>,
		/// Touch ID on this Mac.
		pub touch_id: TouchId,
	}

	/// Touch ID on this Mac: a hardware key in the Secure Enclave that signs
	/// the unlock challenge after a fingerprint check.
	#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
	pub struct TouchId {
		/// This Mac's enrolled owner device id, when Touch ID is set up.
		pub device_id: Option<String>,
	}

	/// How this app stands with the daemon.
	#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum Link {
		/// Not asked yet.
		#[default]
		Starting,
		/// The daemon did not answer.
		Unreachable {
			/// Why.
			reason: String,
		},
		/// Paired, waiting for the owner.
		Pending {
			/// The pairing code the owner approves.
			code: String,
		},
		/// The owner refused or revoked this app.
		Revoked,
		/// Approved.
		Ready,
	}

	/// One capture source.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct SourceRow {
		/// Source name, such as `screen`.
		pub name: String,
		/// Whether it is running.
		pub running: bool,
		/// What it is doing or why it stopped.
		pub detail: Option<String>,
		/// The System Settings pane that would let it run.
		pub settings: Option<Settings>,
	}

	/// A privacy pane in System Settings.
	#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum Settings {
		/// Privacy & Security → Screen Recording.
		ScreenRecording,
		/// Privacy & Security → Microphone.
		Microphone,
	}

	impl Settings {
		/// The URL that opens the pane.
		pub fn url(self) -> &'static str {
			match self {
				Self::ScreenRecording => {
					"x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
				}
				Self::Microphone => {
					"x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
				}
			}
		}

		/// The permission's name.
		pub fn name(self) -> &'static str {
			match self {
				Self::ScreenRecording => "Screen Recording",
				Self::Microphone => "Microphone",
			}
		}
	}

	/// A saved moment: a clip kept from the rolling audio buffer.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct Moment {
		/// The clip's record id.
		pub id: String,
		/// Its title.
		pub title: String,
		/// When it starts, such as "Today 14:03".
		pub when: String,
		/// How long it is, such as "15 min".
		pub duration: String,
		/// The start of its transcript.
		pub snippet: Option<String>,
		/// Whether its audio can be played.
		pub playable: bool,
	}

	/// What an unlocked owner session shows.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct OwnerView {
		/// When the session lapses, such as "15:42".
		pub until: String,
		/// Clients waiting for approval.
		pub pending: Vec<PendingClient>,
		/// Live grants.
		pub grants: Vec<GrantRow>,
		/// The newest audit entries, newest first.
		pub audit: Vec<AuditRow>,
		/// Whether the audit log's hash chain verifies.
		pub chain_ok: Option<bool>,
		/// Enrolled owner devices (this Mac's Touch ID, phones, …).
		pub devices: Vec<OwnerDeviceRow>,
		/// Whether the session was opened with the passphrase, so it may enrol
		/// a new device.
		pub passphrase_session: bool,
		/// The newest questions agents asked, newest first.
		#[serde(default)]
		pub questions: Vec<QuestionRow>,
	}

	/// One question in the ledger: what an agent asked, why, and what it
	/// answered.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct QuestionRow {
		/// The question's id, such as `ques_…`.
		pub id: String,
		/// Who asked: the client's name and, for an agent, what it said it is.
		pub asker: String,
		/// When, such as "Today 14:03".
		pub asked: String,
		/// The question.
		pub question: String,
		/// The purpose the agent gave.
		pub purpose: String,
		/// The model that ran it, when it said.
		pub model: Option<String>,
		/// "open", "answered", or "abandoned".
		pub status: String,
		/// The answer, once given.
		pub answer: Option<String>,
		/// Records the answer cites.
		pub citations: usize,
		/// What was served under it, such as "12 records · 3.1 KB".
		pub served: String,
	}

	/// An enrolled owner device: a hardware key that unlocks owner sessions
	/// after a biometric check.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct OwnerDeviceRow {
		/// Its id.
		pub id: String,
		/// Its label, such as "`MacBook` Touch ID".
		pub label: String,
		/// A short hash of its public key, to tell devices apart at a glance.
		pub fingerprint: String,
		/// When it last opened a session, such as "Today 14:03".
		pub last_used: Option<String>,
	}

	/// A client waiting for the owner.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct PendingClient {
		/// Its client id.
		pub id: String,
		/// Its name.
		pub name: String,
		/// What sort: agent, device, cli, app.
		pub kind: String,
		/// What it said it was, when an agent pairs: product, vendor, model,
		/// version, host, such as "Claude Code (Anthropic) claude-opus-5-5 on
		/// mini".
		pub agent: Option<String>,
		/// Its pairing code.
		pub code: String,
		/// The scopes it asked for.
		pub requested: Vec<String>,
		/// When it asked, such as "Today 14:03".
		pub asked: String,
	}

	/// A live grant.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct GrantRow {
		/// The grant id.
		pub id: String,
		/// Its label.
		pub label: String,
		/// Its scopes.
		pub scopes: Vec<String>,
		/// How far back it sees, such as "30 days".
		pub lookback: String,
		/// When it expires, if it does.
		pub expires: Option<String>,
		/// What the agent holding it said it was, when an agent.
		pub agent: Option<String>,
	}

	/// One audit entry.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct AuditRow {
		/// Position in the chain.
		pub seq: u64,
		/// When, such as "14:03:12".
		pub at: String,
		/// Who: "owner", a grant label, "system".
		pub actor: String,
		/// What, such as `query` or `grant.create`.
		pub action: String,
		/// On what, such as a stream id.
		pub target: String,
		/// "allowed", "denied: out of scope", "failed".
		pub outcome: String,
		/// Why the caller said it asked, when it said.
		#[serde(default)]
		pub purpose: Option<String>,
	}

	/// Last confirmed state of one selected original.
	#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum BackupStatus {
		/// Reconcile on next check or retry this clip.
		Pending,
		/// Recorded verification, without a fresh inspection.
		Verified,
		/// The latest explicit check matched the original.
		Confirmed,
		/// The latest check could not confirm the copy.
		Unconfirmed,
		/// Drive acknowledged moving this copy to trash.
		Trashed,
	}

	/// Only display data crosses the bridge. Credentials stay native.
	#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct DriveView {
		/// A Google account is connected for this unlock.
		pub connected: bool,
		/// Authorization or a transfer is running.
		pub busy: bool,
		/// Use 30 days instead of the default 180.
		pub short: bool,
		/// Progress or a safe diagnostic.
		pub message: String,
		/// Clip ids and verification state.
		pub clips: std::collections::BTreeMap<String, BackupStatus>,
	}

	/// Explicit actions on saved originals.
	#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
	#[serde(tag = "action", rename_all = "snake_case")]
	pub enum DriveAction {
		/// Authorize and check retention, without selecting anything.
		Connect,
		/// Cancel and discard the session.
		Disconnect,
		/// Change the period for all verified backups.
		Retention {
			/// Use 30 days instead of 180.
			short: bool,
		},
		/// Check expired copies now.
		Check,
		/// Inspect one tracked backup without reading or sending audio.
		Recheck {
			/// Id from the current Clips list.
			id: String,
		},
		/// Copy this one saved clip.
		Backup {
			/// Id from the current Clips list.
			id: String,
		},
	}

	/// Something the window asks the service to do.
	#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum Command {
		/// Manage backups during an owner session.
		Drive(DriveAction),
		/// Open an owner session. The service keeps only the session token, in
		/// memory, and never stores the passphrase.
		Unlock {
			/// The vault passphrase.
			passphrase: String,
		},
		/// End the owner session.
		Lock,
		/// Pause capture, for some minutes or until resumed.
		Pause {
			/// Minutes, or `None` for until resumed.
			minutes: Option<u32>,
		},
		/// Resume capture.
		Resume,
		/// Keep the last minutes of the rolling audio buffer.
		Save {
			/// How many minutes.
			minutes: u32,
		},
		/// Approve a pending client.
		Approve {
			/// Its client id.
			client: String,
			/// The scopes granted.
			scopes: Vec<String>,
			/// How far back it may see, in hours; `None` for no limit.
			lookback_hours: Option<u32>,
			/// Sensitivity classes withheld from this grant (e.g. `health`,
			/// `location`, `others`).
			#[serde(default, skip_serializing_if = "Vec::is_empty")]
			deny_classes: Vec<String>,
		},
		/// Refuse a pending client.
		Deny {
			/// Its client id.
			client: String,
		},
		/// Revoke a grant.
		Revoke {
			/// The grant id.
			grant: String,
		},
		/// Play a saved moment.
		Play {
			/// Its record id.
			id: String,
		},
		/// Rename a saved moment.
		Rename {
			/// Its record id.
			id: String,
			/// The new title.
			title: String,
		},
		/// Open a System Settings privacy pane.
		OpenSettings {
			/// Which.
			pane: Settings,
		},
		/// Open Quant at login, or stop.
		OpenAtLogin {
			/// Whether to.
			enabled: bool,
		},
		/// Fetch a challenge for this Mac's Touch ID key to sign. Answers a
		/// [`Reply`] whose data carries the challenge and the message.
		TouchIdChallenge,
		/// Open an owner session with an enrolled device's signature.
		UnlockWithDevice {
			/// The enrolled device id.
			device: String,
			/// The challenge the signature answers, base64, as the daemon gave
			/// it.
			challenge: String,
			/// The ECDSA P-256/SHA-256 signature over the unlock message, DER.
			signature: Vec<u8>,
		},
		/// Enrol this Mac's Touch ID key as an owner device. The key is created
		/// in the Secure Enclave and signed through the biometric
		/// prompt; only its public half leaves the machine.
		EnrolTouchId {
			/// Its P-256 public key: an uncompressed SEC1 point (65 bytes).
			public_key: Vec<u8>,
		},
		/// Turn off Touch ID on this Mac: revoke the device on the daemon and
		/// forget it here.
		TouchIdOff,
		/// Revoke an enrolled owner device.
		RevokeDevice {
			/// Its id.
			device: String,
		},
		/// Make the `quant://link` a phone uses to pair, and the QR code the
		/// window draws for it. Answers a [`Reply`] whose data is a
		/// [`PhoneLink`].
		PhoneLink,
		/// Look through what was captured. Answers a [`Reply`] whose data is a
		/// [`HistoryView`]. Needs an owner session: the history is unredacted.
		History(HistoryQuery),
		/// Recent calls for the unlocked owner.
		Calls,
		/// Read the full transcript and observed context of one call.
		CallNotes {
			/// The comms.call record id.
			id: String,
		},
		/// Permanently delete captured items. Forgetting speech or a call also
		/// deletes the Rewind audio under it.
		Forget {
			/// Record ids, from [`HistoryRow::ids`].
			ids: Vec<String>,
		},
		/// Permanently delete everything captured in a stretch of time, on
		/// every device, including spans that only overlap it.
		ForgetSpan(Span),
		/// What this Mac captures. Answers a [`Reply`] whose data is a
		/// [`CaptureSettings`]. Needs an owner session.
		CaptureSettings,
		/// Change what this Mac captures. Answers the new [`CaptureSettings`].
		ChangeCapture(CaptureChange),
	}

	/// What this Mac captures, as the Capture tab shows it.
	#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[allow(
		clippy::struct_excessive_bools,
		reason = "each flag is one switch in the Capture tab"
	)]
	pub struct CaptureSettings {
		/// The Rewind buffer: the last hours of audio, kept to save after the
		/// fact.
		pub rewind: bool,
		/// Open Rewind inputs only during detected calls.
		#[serde(default)]
		pub calls_only: bool,
		/// How many hours it keeps.
		pub rewind_hours: u32,
		/// Whether it hears the microphone.
		pub rewind_mic: bool,
		/// Whether it hears what the Mac plays.
		pub rewind_system: bool,
		/// The listener: speech transcribed as it happens.
		pub listener: bool,
		/// Noticing calls.
		pub calls: bool,
		/// Keeping each call's audio and transcript.
		pub keep_calls: bool,
		/// Counting a browser on the microphone as a call.
		pub call_browsers: bool,
		/// Screenshots.
		pub screen: bool,
		/// Seconds between screenshots.
		pub screen_every_secs: u64,
		/// When screenshots are taken, or `None` for any time.
		pub screen_hours: Option<ScreenHours>,
		/// Private browsing windows are never captured.
		pub skip_private: bool,
		/// Apps never captured.
		pub excluded: Vec<AppChoice>,
		/// Apps used lately that are still captured, to exclude with one tap.
		pub recent: Vec<AppChoice>,
	}

	/// Hours screenshots are taken, in local time.
	#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct ScreenHours {
		/// The first hour, 0 to 23.
		pub from: u8,
		/// The hour they stop, 1 to 24.
		pub to: u8,
		/// Monday to Friday only.
		pub weekdays: bool,
	}

	impl Default for ScreenHours {
		fn default() -> Self {
			Self {
				from: 9,
				to: 18,
				weekdays: true,
			}
		}
	}

	/// An app, as the exclusion list shows it.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct AppChoice {
		/// What the settings store: a bundle id, or a pattern ending in `*`.
		pub id: String,
		/// What to call it, such as "1Password".
		pub name: String,
	}

	/// One change to what this Mac captures.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum CaptureChange {
		/// Turn the Rewind buffer on or off.
		Rewind {
			/// On.
			on: bool,
		},
		/// Restrict Rewind to detected calls.
		CallsOnly {
			/// On.
			on: bool,
		},
		/// Let the Rewind buffer hear the microphone.
		RewindMic {
			/// On.
			on: bool,
		},
		/// Let the Rewind buffer hear what the Mac plays.
		RewindSystem {
			/// On.
			on: bool,
		},
		/// Transcribe speech as it happens.
		Listener {
			/// On.
			on: bool,
		},
		/// Notice calls.
		Calls {
			/// On.
			on: bool,
		},
		/// Keep each call's audio and transcript.
		KeepCalls {
			/// On.
			on: bool,
		},
		/// Count calls in a browser.
		CallBrowsers {
			/// On.
			on: bool,
		},
		/// Take screenshots.
		Screen {
			/// On.
			on: bool,
		},
		/// How often to take screenshots.
		ScreenEvery {
			/// Seconds between them.
			secs: u64,
		},
		/// When to take screenshots; `None` is any time.
		ScreenHours {
			/// The hours.
			hours: Option<ScreenHours>,
		},
		/// Never capture private browsing windows.
		SkipPrivate {
			/// On.
			on: bool,
		},
		/// Never capture an app.
		Exclude {
			/// Its bundle id or pattern.
			app: String,
		},
		/// Capture an app again.
		Include {
			/// Its bundle id or pattern, as listed.
			app: String,
		},
	}

	/// What the history shows.
	#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct HistoryQuery {
		/// Days back from today: 0 is today, 1 yesterday.
		pub day: u32,
		/// One hour of that day, in local time, or the whole day.
		pub hour: Option<u8>,
		/// Which kinds.
		pub filter: HistoryFilter,
		/// Words to find in transcripts, screen text and notes.
		pub search: String,
	}

	/// A stretch of time to delete.
	#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum Span {
		/// The last minutes, up to now.
		Recent {
			/// How many.
			minutes: u32,
		},
		/// One local hour of a day, or the whole day.
		Day {
			/// Days back from today.
			day: u32,
			/// The hour, or the whole day.
			hour: Option<u8>,
		},
	}

	/// Kinds of captured item, for the history's filter.
	#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum HistoryFilter {
		/// Everything.
		#[default]
		All,
		/// What was said: speech, calls and saved moments.
		Audio,
		/// Calls.
		Calls,
		/// Screenshots and their text.
		Screens,
		/// Which apps were in front.
		Apps,
		/// Places the phone has been.
		Places,
		/// Body and device readings, notes, and anything else.
		Other,
	}

	impl HistoryFilter {
		/// Every filter, in display order.
		pub const ALL: [HistoryFilter; 7] = [
			HistoryFilter::All,
			HistoryFilter::Audio,
			HistoryFilter::Calls,
			HistoryFilter::Screens,
			HistoryFilter::Apps,
			HistoryFilter::Places,
			HistoryFilter::Other,
		];

		/// Its label.
		pub fn label(self) -> &'static str {
			match self {
				HistoryFilter::All => "Everything",
				HistoryFilter::Audio => "Heard",
				HistoryFilter::Calls => "Calls",
				HistoryFilter::Screens => "Screens",
				HistoryFilter::Apps => "Apps",
				HistoryFilter::Places => "Places",
				HistoryFilter::Other => "Other",
			}
		}

		/// The streams and families it asks the daemon for; empty is
		/// everything.
		pub fn streams(self) -> &'static [&'static str] {
			match self {
				HistoryFilter::All => &[],
				HistoryFilter::Audio => {
					&[
						"audio.transcript",
						"audio.ambient",
						"audio.clip",
						"comms.call",
					]
				}
				HistoryFilter::Calls => &["comms.call", "audio.clip"],
				HistoryFilter::Screens => &["screen"],
				HistoryFilter::Apps => &["apps"],
				HistoryFilter::Places => &["location"],
				HistoryFilter::Other => {
					&[
						"health",
						"motion",
						"device",
						"memory",
						"sensor",
						"comms.notification",
					]
				}
			}
		}
	}

	/// What one history row is.
	#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum HistoryKind {
		/// Speech the listener heard, with its transcript.
		Speech,
		/// A call, recorded or only detected.
		Call,
		/// A saved moment from the Rewind buffer.
		Moment,
		/// Screenshots and the text on them.
		Screen,
		/// An app in front.
		App,
		/// Where the phone was.
		Place,
		/// A note or a derived summary.
		Note,
		/// A body, device or sensor reading.
		Reading,
	}

	/// One row of the history: a captured item, or a run of similar ones
	/// (consecutive screenshots of one app) folded together.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct HistoryRow {
		/// The record ids it stands for; deleting the row deletes all of them.
		pub ids: Vec<String>,
		/// What it is.
		pub kind: HistoryKind,
		/// Such as "Speech", "Call on Zoom", "Safari · 12 screenshots".
		pub title: String,
		/// Such as "14:32" or "14:02 – 14:20".
		pub time: String,
		/// Such as "3 min", when it spans time.
		pub duration: Option<String>,
		/// The transcript, screen text, or place, cut short.
		pub text: Option<String>,
		/// The device, when it was not this Mac: "Phone".
		pub source: Option<String>,
		/// The local hour it started in, for grouping.
		pub hour: u8,
		/// A saved clip to play with [`Command::Play`]: a call's kept audio or
		/// a saved moment.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		pub play: Option<String>,
		/// A short note on the row, such as "Recorded" or "Not recorded".
		#[serde(default, skip_serializing_if = "Option::is_none")]
		pub badge: Option<String>,
	}

	/// The history the window shows: one day or hour, newest first.
	#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct HistoryView {
		/// What was asked.
		pub query: HistoryQuery,
		/// Such as "Today", "Yesterday", "Monday 30 November".
		pub day_label: String,
		/// The rows, newest first.
		pub rows: Vec<HistoryRow>,
		/// Items captured in each local hour of the day (24 entries, fewer on a
		/// day that is still going), for the density strip.
		pub hours: Vec<u32>,
		/// Whether more matched than are shown.
		pub truncated: bool,
		/// Everything in the range on every stream, including the Rewind buffer
		/// and input counts, as deleting the span would remove it: "1,204
		/// items".
		pub total: u64,
	}

	/// Owner-only source material for the notes page.
	#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct CallNotes {
		/// App or meeting provider identified from the window title.
		pub provider: String,
		/// Local date, time and duration.
		pub when: String,
		/// Clip id, when playable.
		pub play: Option<String>,
		/// Full text without the clip title.
		pub transcript: String,
		/// Reason the transcript is missing.
		pub status: Option<String>,
		/// Observed UI labels with elapsed times.
		pub cues: Vec<(String, String)>,
	}

	/// Extra data a [`Command`]'s [`Reply`] can carry.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	#[serde(rename_all = "snake_case")]
	pub enum ReplyData {
		/// A Touch ID unlock challenge: the bytes the window's key signs, and
		/// the challenge to send back with the signature.
		TouchIdChallenge {
			/// The daemon's challenge, base64, to send back unchanged.
			challenge: String,
			/// `quant_api::owner_unlock_message(vault id, challenge)`: the
			/// exact bytes to sign.
			message: Vec<u8>,
		},
		/// The pairing link a phone needs, and the QR code the window draws for
		/// it without asking any other service.
		PhoneLink(PhoneLink),
		/// The history asked for.
		History(HistoryView),
		/// Recent calls.
		Calls(Vec<HistoryRow>),
		/// One call, read on demand.
		CallNotes(CallNotes),
		/// What this Mac captures.
		Capture(CaptureSettings),
	}

	/// A pairing link for a phone, and the QR code the window draws for it.
	///
	/// The link is built with the same `quant_relay::link::Link` writer that
	/// `quant link` uses: `quant://link?addr=…&fp=…&vault=…`, with relay
	/// parameters when the daemon has a relay. The QR code is carried as SVG
	/// path data over a square module view box so the window draws it
	/// locally in two vector paths without touching the network.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct PhoneLink {
		/// The exact `quant://link?…` URL.
		pub link: String,
		/// The QR code, when the link fits one.
		pub qr: Option<PhoneQr>,
	}

	/// A QR code as SVG path data over a square module view box that already
	/// includes the four-module quiet zone.
	#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
	pub struct PhoneQr {
		/// Total width and height in modules, including the quiet zone.
		pub side: u16,
		/// SVG path data (`d`) covering every dark module inside `0..side`.
		pub path: String,
	}

	/// The answer to a [`Command`]. Details arrive in the next [`Snapshot`].
	#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
	pub struct Reply {
		/// Whether it worked.
		pub ok: bool,
		/// What went wrong.
		pub error: Option<String>,
		/// Extra data for commands that answer more than success.
		pub data: Option<ReplyData>,
	}

	/// How far back an approved client may see.
	pub const LOOKBACKS: [(&str, Option<u32>); 4] = [
		("1 day", Some(24)),
		("1 week", Some(24 * 7)),
		("30 days", Some(24 * 30)),
		("No limit", None),
	];

	/// The lookback offered first: the narrowest one.
	pub const DEFAULT_LOOKBACK: usize = 0;

	/// Sensitivity classes the owner can withhold when approving an agent.
	pub const SENSITIVE_CLASSES: [(&str, &str); 3] = [
		("health", "Withhold health & biometrics"),
		("location", "Withhold location"),
		("others", "Withhold audio & notifications"),
	];

	/// Which of a pending client's requested scopes the owner ticked.
	#[derive(Clone, Debug, PartialEq, Eq, Hash)]
	pub struct ScopeChoice {
		choices: Vec<(String, bool)>,
	}

	impl ScopeChoice {
		/// Every requested scope, ticked. Duplicates and blanks are dropped.
		pub fn new(requested: &[String]) -> Self {
			let mut choices: Vec<(String, bool)> = Vec::new();
			for scope in requested {
				let scope = scope.trim();
				if !scope.is_empty() && !choices.iter().any(|(s, _)| s == scope) {
					choices.push((scope.to_owned(), true));
				}
			}
			Self { choices }
		}

		/// Tick or untick a scope. Scopes it was not asked for are ignored: the
		/// window never widens a request.
		pub fn set(&mut self, scope: &str, granted: bool) {
			if let Some(choice) = self.choices.iter_mut().find(|(s, _)| s == scope) {
				choice.1 = granted;
			}
		}

		/// The scopes and whether each is ticked, in the order asked.
		pub fn choices(&self) -> &[(String, bool)] {
			&self.choices
		}

		/// The ticked scopes, or `None` when nothing is ticked and approving
		/// would grant nothing.
		pub fn granted(&self) -> Option<Vec<String>> {
			let granted: Vec<String> = self
				.choices
				.iter()
				.filter(|(_, granted)| *granted)
				.map(|(scope, _)| scope.clone())
				.collect();
			(!granted.is_empty()).then_some(granted)
		}
	}

	/// The [`Command::Approve`] for a pending client, with the ticked scopes,
	/// the lookback at `lookback` in [`LOOKBACKS`], and any withheld
	/// sensitivity classes.
	pub fn approve_with_denied(
		client: &PendingClient,
		choice: &ScopeChoice,
		lookback: usize,
		deny_classes: &[String],
	) -> Option<Command> {
		let (_, hours) = LOOKBACKS.get(lookback)?;
		Some(Command::Approve {
			client: client.id.clone(),
			scopes: choice.granted()?,
			lookback_hours: *hours,
			deny_classes: deny_classes.to_vec(),
		})
	}
}

#[cfg(all(test, feature = "desktop"))]
mod tests {
	use super::*;

	fn pending(requested: &[&str]) -> PendingClient {
		PendingClient {
			id: "c1".into(),
			name: "Claude Code".into(),
			kind: "agent".into(),
			agent: Some("Claude Code (Anthropic) claude-opus-5-5 on mini".into()),
			code: "K7QD-M2XA".into(),
			requested: requested.iter().map(|s| (*s).to_owned()).collect(),
			asked: "Today 14:03".into(),
		}
	}

	#[test]
	fn every_requested_scope_starts_ticked_once() {
		let client = pending(&["health:summary", " apps:summary ", "health:summary", ""]);
		let choice = ScopeChoice::new(&client.requested);
		assert_eq!(
			choice.granted().unwrap(),
			vec!["health:summary".to_owned(), "apps:summary".to_owned()]
		);
	}

	#[test]
	fn unticking_narrows_and_unknown_scopes_never_widen() {
		let client = pending(&["health:summary", "screen:read"]);
		let mut choice = ScopeChoice::new(&client.requested);
		choice.set("screen:read", false);
		choice.set("audio:raw", true);
		assert_eq!(choice.granted().unwrap(), vec!["health:summary".to_owned()]);
		assert_eq!(
			approve_with_denied(&client, &choice, 2, &[]),
			Some(Command::Approve {
				client: "c1".into(),
				scopes: vec!["health:summary".into()],
				lookback_hours: Some(720),
				deny_classes: Vec::new(),
			})
		);
		assert_eq!(
			approve_with_denied(&client, &choice, 2, &["health".into()]),
			Some(Command::Approve {
				client: "c1".into(),
				scopes: vec!["health:summary".into()],
				lookback_hours: Some(720),
				deny_classes: vec!["health".into()],
			})
		);
	}

	#[test]
	fn nothing_ticked_approves_nothing() {
		let client = pending(&["health:summary"]);
		let mut choice = ScopeChoice::new(&client.requested);
		choice.set("health:summary", false);
		assert_eq!(choice.granted(), None);
		assert_eq!(
			approve_with_denied(&client, &choice, DEFAULT_LOOKBACK, &[]),
			None
		);
		assert_eq!(
			approve_with_denied(&pending(&[]), &ScopeChoice::new(&[]), 0, &[]),
			None
		);
	}

	#[test]
	fn the_last_lookback_has_no_limit() {
		let client = pending(&["health:summary"]);
		let choice = ScopeChoice::new(&client.requested);
		let Some(Command::Approve { lookback_hours, .. }) =
			approve_with_denied(&client, &choice, LOOKBACKS.len() - 1, &[])
		else {
			panic!("approves");
		};
		assert_eq!(lookback_hours, None);
		assert_eq!(
			approve_with_denied(&client, &choice, LOOKBACKS.len(), &[]),
			None
		);
	}

	#[test]
	fn commands_round_trip_as_json() {
		let command = Command::Pause { minutes: Some(30) };
		let json = serde_json::to_string(&command).unwrap();
		assert_eq!(json, r#"{"pause":{"minutes":30}}"#);
		assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), command);
	}

	#[test]
	fn settings_open_the_right_privacy_panes() {
		assert!(
			Settings::ScreenRecording
				.url()
				.ends_with("?Privacy_ScreenCapture")
		);
		assert!(Settings::Microphone.url().ends_with("?Privacy_Microphone"));
	}

	#[test]
	fn reply_data_round_trips_as_json() {
		let data = ReplyData::TouchIdChallenge {
			challenge: "Q0hBTExFTkdF".into(),
			message: vec![1, 2, 3],
		};
		let json = serde_json::to_string(&data).unwrap();
		assert_eq!(
			json,
			r#"{"touch_id_challenge":{"challenge":"Q0hBTExFTkdF","message":[1,2,3]}}"#
		);
		assert_eq!(serde_json::from_str::<ReplyData>(&json).unwrap(), data);
	}

	#[test]
	fn a_phone_link_carries_its_qr_path() {
		let data = ReplyData::PhoneLink(PhoneLink {
			link: "quant://link?addr=192.168.1.4:7717&fp=ab&vault=v1".into(),
			qr: Some(PhoneQr {
				side: 29,
				path: "M4 4h1v1h-1Z".into(),
			}),
		});
		let json = serde_json::to_string(&data).unwrap();
		assert_eq!(
			json,
			r#"{"phone_link":{"link":"quant://link?addr=192.168.1.4:7717&fp=ab&vault=v1","qr":{"side":29,"path":"M4 4h1v1h-1Z"}}}"#
		);
		assert_eq!(serde_json::from_str::<ReplyData>(&json).unwrap(), data);
		assert_eq!(
			Command::PhoneLink,
			serde_json::from_str(r#""phone_link""#).unwrap()
		);
	}
}
