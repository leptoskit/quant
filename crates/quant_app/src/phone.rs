//! The phone's screen.
//!
//! A phone has one job: record where it is, which apps were in front and how
//! its battery is doing, and deliver that to the owner's vault. The screen
//! pairs the phone, asks for what the system makes the owner grant in
//! person, and shows what is waiting. Everything else lives in the app's
//! native service (`quant_phone`) and in the plugins the collector drives.
//!
//! As on the desktop, each card is a region keyed on the part of the state
//! it shows, so a new snapshot rebuilds only what changed and the pairing
//! link being typed keeps its text.

#[cfg(companion_ui)]
pub mod ask;
pub mod bridge;
#[cfg(all(target_arch = "wasm32", feature = "phone"))]
pub mod collect;
#[cfg(companion_ui)]
pub mod companion;
#[cfg(companion_ui)]
pub mod sample;
#[cfg(companion_ui)]
pub mod splash;
#[cfg(companion_ui)]
pub mod vault;

use std::sync::Arc;
#[cfg(companion_ui)]
use std::sync::OnceLock;

#[cfg(companion_ui)]
use leptoskit::native::animation::Presence;
#[cfg(companion_ui)]
use leptoskit::native::animation::Spring;
#[cfg(companion_ui)]
use leptoskit::native::reactive::For;
#[cfg(companion_ui)]
use leptoskit::native::reactive::Show;
#[cfg(companion_ui)]
use leptoskit::prelude::ActivityIndicator;
#[cfg(companion_ui)]
use leptoskit::prelude::Button;
#[cfg(companion_ui)]
use leptoskit::prelude::Element;
#[cfg(companion_ui)]
use leptoskit::prelude::Get;
#[cfg(companion_ui)]
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::RwSignal;
#[cfg(companion_ui)]
use leptoskit::prelude::ScrollView;
use leptoskit::prelude::Set;
#[cfg(companion_ui)]
use leptoskit::prelude::Switch;
#[cfg(companion_ui)]
use leptoskit::prelude::Text;
#[cfg(companion_ui)]
use leptoskit::prelude::TextInput;
#[cfg(companion_ui)]
use leptoskit::prelude::Update;
#[cfg(companion_ui)]
use leptoskit::prelude::View;
#[cfg(companion_ui)]
use leptoskit::prelude::With;
use leptoskit::prelude::WithUntracked;
#[cfg(companion_ui)]
use leptoskit::prelude::component;
use quant_model::phone::Command;
#[cfg(companion_ui)]
use quant_model::phone::CompanionAgentsReply;
#[cfg(companion_ui)]
use quant_model::phone::CompanionCapability;
#[cfg(companion_ui)]
use quant_model::phone::CompanionMessageReply;
#[cfg(companion_ui)]
use quant_model::phone::CompanionMessagesReply;
#[cfg(companion_ui)]
use quant_model::phone::Link;
use quant_model::phone::Snapshot;
#[cfg(companion_ui)]
use quant_model::phone::Source;
#[cfg(companion_ui)]
use quant_model::phone::SourceRow;
#[cfg(companion_ui)]
use quant_model::phone::StatsAccess;
#[cfg(companion_ui)]
use quant_model::phone::StatsDetail;
#[cfg(companion_ui)]
use quant_model::phone::StatsReply;
#[cfg(companion_ui)]
use quant_model::phone::StatsWindow;
#[cfg(companion_ui)]
use quant_model::phone::Storage;
#[cfg(companion_ui)]
use quant_model::phone::StreamDetailReply;

#[cfg(companion_ui)]
use crate::theme;
#[cfg(companion_ui)]
use crate::theme::Icon;

/// Where one thing the owner has to allow stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Grant {
	/// Not asked the system yet.
	#[default]
	Unknown,
	/// The owner has not allowed it.
	Needed,
	/// Allowed.
	Granted,
	/// This phone has nothing to allow here.
	Unavailable,
}

/// Progress of one bounded companion read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LoadState {
	/// Nothing has been requested, or a reset cleared the result.
	#[default]
	Idle,
	/// The first read is in flight.
	Loading,
	/// A read has completed and no refresh is in flight.
	Loaded,
	/// A read has completed and a refresh is in flight.
	Refreshing,
}

#[cfg(companion_ui)]
impl LoadState {
	/// Whether a read is in flight.
	pub(crate) fn loading(self) -> bool {
		matches!(self, Self::Loading | Self::Refreshing)
	}

	/// Whether a read has completed at least once.
	pub(crate) fn loaded(self) -> bool {
		matches!(self, Self::Loaded | Self::Refreshing)
	}

	/// Mark a read as started, keeping an earlier result visible while it
	/// refreshes.
	pub(crate) fn begin(&mut self) {
		*self = if self.loaded() {
			Self::Refreshing
		} else {
			Self::Loading
		};
	}

	/// Mark a read as finished; `succeeded` says whether its result is usable.
	pub(crate) fn finish(&mut self, succeeded: bool) {
		*self = if succeeded || self.loaded() {
			Self::Loaded
		} else {
			Self::Idle
		};
	}

	/// Mark a read as finished without a usable result, keeping an earlier one.
	pub(crate) fn cancel(&mut self) {
		*self = if self.loaded() {
			Self::Loaded
		} else {
			Self::Idle
		};
	}

	/// Record a successful result without disturbing a read already in flight.
	pub(crate) fn mark_loaded(&mut self) {
		*self = if self.loading() {
			Self::Refreshing
		} else {
			Self::Loaded
		};
	}
}

/// A `quant://link` the operating system delivered, held for the owner to
/// review.
///
/// Receiving one changes nothing: it is shown with a Connect action, and only
/// that action sends [`Command::Pair`]. The link itself stays out of the
/// screen's text; the card names the vault it would reach. The service checks
/// the fingerprint and address again when it connects, so this parse only
/// decides what is worth showing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Invite {
	link: String,
	place: String,
	relay: bool,
}

impl Invite {
	/// The longest inbound link accepted from a platform entry point.
	pub const MAX_BYTES: usize = 4096;

	/// Read the address a pairing link names, without exposing the whole URL.
	///
	/// Only a `quant://link?…` with a full SHA-256 fingerprint is accepted.
	/// A direct address wins when a link carries both a direct address and a
	/// relay, because the phone tries that first.
	pub fn parse(text: &str) -> Option<Self> {
		let text = text.trim();

		if text.is_empty() || text.len() > Self::MAX_BYTES || text.chars().any(char::is_control) {
			return None;
		}

		let query = text.strip_prefix("quant://link")?.strip_prefix('?')?;
		let mut addr = None;
		let mut fingerprint = None;
		let mut relay = None;
		let mut rid = None;

		for pair in query.split('&').filter(|pair| !pair.is_empty()) {
			let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
			let value = percent_decode(value);

			match name {
				"addr" => addr = Some(value),
				"fp" => fingerprint = Some(value),
				"relay" => relay = Some(value),
				"rid" => rid = Some(value),
				_ => {}
			}
		}

		let fingerprint = fingerprint?.replace(':', "");
		if fingerprint.len() != 64 || !fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit()) {
			return None;
		}

		let addr = addr.filter(|value| display_host(value).is_some());
		let relay = if rid.as_deref().is_some_and(valid_rid) {
			relay.and_then(|value| relay_authority(&value))
		} else {
			None
		};

		let (place, relay) = match (addr, relay) {
			(Some(addr), _) => (addr, false),
			(None, Some(relay)) => (relay, true),
			(None, None) => return None,
		};

		Some(Self {
			link: text.to_owned(),
			place,
			relay,
		})
	}

	/// The exact link a [`Command::Pair`] should receive.
	pub fn link(&self) -> &str {
		&self.link
	}

	/// The address or relay the card names.
	pub fn place(&self) -> &str {
		&self.place
	}

	/// Whether [`Invite::place`] is a relay rather than a direct address.
	pub fn through_relay(&self) -> bool {
		self.relay
	}
}

/// A display-safe `host:port`, kept ASCII so the card cannot be spoofed with
/// control or bidirectional text.
fn display_host(value: &str) -> Option<&str> {
	let value = display_authority(value)?;
	value.contains(':').then_some(value)
}

/// A display-safe host or `host:port`.
fn display_authority(value: &str) -> Option<&str> {
	let value = value.trim();
	if value.is_empty()
		|| !value.is_ascii()
		|| value.len() > 255
		|| value.chars().any(|c| c.is_whitespace() || c.is_control())
	{
		return None;
	}
	Some(value)
}

/// The authority of a `wss://` or `https://` relay URL.
fn relay_authority(value: &str) -> Option<String> {
	let value = value.trim();
	let (scheme, rest) = value.split_once("://")?;
	if !matches!(scheme, "wss" | "https") {
		return None;
	}
	let authority = rest.split('/').next()?;
	let authority = display_authority(authority)?;
	Some(authority.to_owned())
}

/// The rendezvous ids the relay issues: 26 lowercase base32 characters.
fn valid_rid(value: &str) -> bool {
	value.len() == 26
		&& value
			.bytes()
			.all(|byte| matches!(byte, b'a'..=b'z' | b'2'..=b'7'))
}

/// Decode the few escapes `quant link` uses, passing bad escapes through.
fn percent_decode(text: &str) -> String {
	let bytes = text.as_bytes();
	let mut out = Vec::with_capacity(bytes.len());
	let mut index = 0;

	while index < bytes.len() {
		if bytes[index] == b'%' && index + 2 < bytes.len() {
			let high = (bytes[index + 1] as char).to_digit(16);
			let low = (bytes[index + 2] as char).to_digit(16);
			if let (Some(high), Some(low)) = (high, low) {
				out.push(u8::try_from(high * 16 + low).expect("two hex digits are a byte"));
				index += 3;
				continue;
			}
		}
		out.push(bytes[index]);
		index += 1;
	}

	String::from_utf8_lossy(&out).into_owned()
}

/// What the system makes the owner allow in person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
	/// Location while the app is in use. Background collection cannot start
	/// without it.
	Location,
	/// Location all the time.
	Always,
	/// The notification Android shows while the app works in the background.
	/// The iPhone app has none.
	Notifications,
	/// Usage Access, which Android grants only on its own settings screen.
	Usage,
	/// An exemption from battery optimisation, which only Android has.
	Battery,
	/// Health store (`HealthKit`, Health Connect, `HarmonyOS` Health).
	Health,
	/// Direct on-watch body sensors (heart rate, `SpO2`, temperature, steps).
	Wearable,
	/// Bluetooth scanning for chest straps, rings, and BLE sensors.
	Bluetooth,
}

impl Step {
	/// Every step, in the order the screen lists them.
	pub const ALL: [Step; 8] = [
		Step::Location,
		Step::Always,
		Step::Notifications,
		Step::Usage,
		Step::Battery,
		Step::Health,
		Step::Wearable,
		Step::Bluetooth,
	];
}

#[cfg(companion_ui)]
impl Step {
	fn title(self) -> &'static str {
		match self {
			Step::Location => "Location",
			Step::Always => "Location all the time",
			Step::Notifications => "Notification",
			Step::Usage => "App usage",
			Step::Battery => "Battery",
			Step::Health => "Health store",
			Step::Wearable => "Watch sensors",
			Step::Bluetooth => "Bluetooth sensors",
		}
	}

	fn why(self) -> &'static str {
		match self {
			Step::Location => {
				"Records where this phone goes. Nothing is collected in the background until you \
				 allow it."
			}
			Step::Always if cfg!(feature = "ios") => {
				"Keeps location coming while whelmo is in the background. Choose “Change to Always \
				 Allow”. If iOS doesn't ask, set Location to Always in whelmo's settings, then tap \
				 this again."
			}
			Step::Always => {
				"Keeps location coming when whelmo is restarted in the background. Choose “Allow \
				 all the time”."
			}
			Step::Notifications => {
				"The system shows a notification for as long as whelmo collects in the background."
			}
			Step::Usage => {
				"Records which apps were in front. The system grants this on its own screen: find \
				 whelmo there and switch it on."
			}
			Step::Battery => "Stops the system pausing whelmo to save battery.",
			Step::Health => {
				"Reads heart rate, HRV, SpO2, sleep, workouts, steps, and wrist temperature from \
				 HealthKit or Health Connect into your vault."
			}
			Step::Wearable => {
				"Reads direct wrist biometrics (heart rate, HRV, SpO2, skin temperature, steps, \
				 and wear state) on your watch."
			}
			Step::Bluetooth => {
				"Connects to Bluetooth chest straps, smart rings, oximeters, and fitness sensors."
			}
		}
	}

	fn ask(self) -> &'static str {
		match self {
			Step::Location => "Allow location",
			Step::Always => "Allow all the time",
			Step::Notifications => "Allow notifications",
			Step::Usage => "Open Usage Access",
			Step::Battery => "Keep whelmo running",
			Step::Health => "Allow health data",
			Step::Wearable => "Allow watch sensors",
			Step::Bluetooth => "Allow Bluetooth",
		}
	}

	fn id(self) -> &'static str {
		match self {
			Step::Location => "location",
			Step::Always => "always",
			Step::Notifications => "notifications",
			Step::Usage => "usage",
			Step::Battery => "battery",
			Step::Health => "health",
			Step::Wearable => "wearable",
			Step::Bluetooth => "bluetooth",
		}
	}

	/// The line icon that names this step in its row.
	fn icon(self) -> Icon {
		match self {
			Step::Location | Step::Always => Icon::Pin,
			Step::Notifications => Icon::Bell,
			Step::Usage => Icon::Apps,
			Step::Battery => Icon::Battery,
			Step::Health => Icon::Heart,
			Step::Wearable => Icon::Watch,
			Step::Bluetooth => Icon::Bluetooth,
		}
	}
}

/// Where every [`Step`] stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Permissions {
	/// Location while in use.
	pub location: Grant,
	/// Location all the time.
	pub always: Grant,
	/// The background notification.
	pub notifications: Grant,
	/// Usage Access.
	pub usage: Grant,
	/// The battery optimisation exemption.
	pub battery: Grant,
	/// Health store access.
	pub health: Grant,
	/// Direct watch body sensors.
	pub wearable: Grant,
	/// Bluetooth scanning/subscriptions.
	pub bluetooth: Grant,
}

impl Permissions {
	/// Where `step` stands.
	pub fn get(&self, step: Step) -> Grant {
		match step {
			Step::Location => self.location,
			Step::Always => self.always,
			Step::Notifications => self.notifications,
			Step::Usage => self.usage,
			Step::Battery => self.battery,
			Step::Health => self.health,
			Step::Wearable => self.wearable,
			Step::Bluetooth => self.bluetooth,
		}
	}

	/// Record where `step` stands.
	pub fn set(&mut self, step: Step, grant: Grant) {
		match step {
			Step::Location => self.location = grant,
			Step::Always => self.always = grant,
			Step::Notifications => self.notifications = grant,
			Step::Usage => self.usage = grant,
			Step::Battery => self.battery = grant,
			Step::Health => self.health = grant,
			Step::Wearable => self.wearable = grant,
			Step::Bluetooth => self.bluetooth = grant,
		}
	}
}

/// The three top-level segments of the paired phone companion.
#[cfg(companion_ui)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Segment {
	/// Collection status, permissions, delivery, wearables, and sources.
	#[default]
	Phone,
	/// Opt-in bounded Vault stats catalog and per-stream detail.
	Vault,
	/// Opt-in targeted Ask inbox for approved agents.
	Ask,
}

#[cfg(companion_ui)]
impl Segment {
	/// Every segment in navigation order.
	pub const ALL: [Segment; 3] = [Segment::Phone, Segment::Vault, Segment::Ask];

	fn label(self) -> &'static str {
		match self {
			Segment::Phone => "Phone",
			Segment::Vault => "Vault",
			Segment::Ask => "Ask",
		}
	}

	fn id(self) -> &'static str {
		match self {
			Segment::Phone => "phone",
			Segment::Vault => "vault",
			Segment::Ask => "ask",
		}
	}
}

/// Something the owner asked for on the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
	/// Work for the native service.
	Command(Command),
	/// Ask the system for one permission.
	Allow(Step),
	/// Give up on storage that can't be opened and start an empty one.
	ResetStorage,
	/// Push this phone's saved vault pairing link to a paired watch over
	/// `watch-sync`.
	PushPairLinkToWatch,
	/// Scan for nearby BLE GATT heart-rate, pulse-oximeter, thermometer, and
	/// fitness sensors and subscribe automatically.
	ScanBleSensors,
	/// Start or stop a continuous live wrist-sensor / workout session on a
	/// watch target.
	ToggleLiveWorkout,
	/// Fetch one bounded page of the Vault stream catalog.
	#[cfg(companion_ui)]
	LoadVaultCatalog {
		/// Window to summarise.
		window: StatsWindow,
		/// Starting catalog offset.
		offset: usize,
		/// Whether to append to existing pages rather than replace.
		append: bool,
		/// Request sequence number used to discard stale replies.
		request_id: u64,
	},
	/// Fetch on-demand detail for one Vault stream.
	#[cfg(companion_ui)]
	LoadStreamDetail {
		/// Stream id.
		stream: String,
		/// Window to read.
		window: StatsWindow,
		/// Starting channel offset for numeric streams.
		channel_offset: usize,
		/// Starting duration-group offset for event streams.
		group_offset: usize,
		/// Whether to append returned channels to existing ones.
		append_channels: bool,
		/// Whether to append returned groups to existing ones.
		append_groups: bool,
		/// Request sequence number used to discard stale replies.
		request_id: u64,
	},
	/// Fetch approved agents from the companion directory.
	#[cfg(companion_ui)]
	LoadAskAgents {
		/// Request sequence number used to discard stale replies.
		request_id: u64,
	},
	/// Fetch this phone's own companion messages and actual replies.
	#[cfg(companion_ui)]
	LoadAskMessages {
		/// Maximum messages to fetch.
		limit: usize,
		/// Request sequence number used to discard stale replies.
		request_id: u64,
	},
	/// Submit a question to an approved agent with a stable idempotency key.
	#[cfg(companion_ui)]
	SendAskMessage {
		/// Recipient agent id.
		to: String,
		/// Question text.
		question: String,
		/// Idempotency key retained across unresolved retries.
		dedupe: String,
		/// Request sequence number used to discard stale replies.
		request_id: u64,
	},
	/// Refresh one companion message and any actual reply.
	#[cfg(companion_ui)]
	CheckAskMessage {
		/// Message id.
		id: String,
		/// Request sequence number used to discard stale replies.
		request_id: u64,
	},
}

/// Carries out an [`Action`].
pub type Act = Arc<dyn Fn(Action) + std::marker::Send + Sync>;

/// The screen's state.
#[derive(Clone)]
pub struct State {
	/// The service's latest snapshot.
	pub snapshot: RwSignal<Snapshot>,
	/// Where each permission stands.
	pub permissions: RwSignal<Permissions>,
	/// The pairing link being typed or pasted.
	pub link: RwSignal<String>,
	/// A link the operating system delivered, waiting for review.
	pub invite: RwSignal<Option<Invite>>,
	/// Why the last action failed.
	pub problem: RwSignal<Option<String>>,
	/// What stops the collector on this phone, when something does.
	pub collector: RwSignal<Option<String>>,
	/// Whether a high-frequency live workout sensor session is active on a
	/// watch.
	pub live_workout: RwSignal<bool>,
	/// Whether the launch animation still covers the screen.
	pub splash: RwSignal<bool>,
	/// Whether the owner has left the welcome screen to pair this phone.
	pub pairing: RwSignal<bool>,
	/// Which of the three companion segments is active.
	#[cfg(companion_ui)]
	pub segment: RwSignal<Segment>,
	/// In-memory Vault stats session state (cleared on vault/access change).
	#[cfg(companion_ui)]
	pub vault_ui: RwSignal<vault::VaultUiState>,
	/// In-memory Ask session state (cleared on vault/access change).
	#[cfg(companion_ui)]
	pub ask_ui: RwSignal<ask::AskUiState>,
	/// Selected Vault stats toggle when requesting or updating companion
	/// access.
	#[cfg(companion_ui)]
	pub cap_stats: RwSignal<bool>,
	/// Selected Ask toggle when requesting or updating companion access.
	#[cfg(companion_ui)]
	pub cap_ask: RwSignal<bool>,
	/// Whether the inline companion access card is open while Ready.
	#[cfg(companion_ui)]
	pub manage_access: RwSignal<bool>,
	#[cfg(companion_ui)]
	last_vault_gen: RwSignal<u64>,
	#[cfg(companion_ui)]
	last_vault: RwSignal<Option<String>>,
	#[cfg(companion_ui)]
	last_stats_access: RwSignal<StatsAccess>,
	#[cfg(companion_ui)]
	last_ask_access: RwSignal<StatsAccess>,
	/// Whether this `State` instance is an isolated, read-only Sample vault
	/// session rather than the real phone's state.
	#[cfg(companion_ui)]
	sample_only: bool,
	/// Whether the isolated Sample vault is currently open from Welcome.
	#[cfg(companion_ui)]
	sample_open: RwSignal<bool>,
	/// Lazily created, isolated `State` for Sample vault, kept completely
	/// separate from the real phone's snapshot, permissions, pairing state,
	/// companion state, and action handler.
	#[cfg(companion_ui)]
	sample_session: Arc<OnceLock<State>>,
	act: Act,
}

impl State {
	/// State that carries out actions through `act`.
	pub fn new(act: Act) -> Self {
		#[cfg(companion_ui)]
		{
			Self::build(RwSignal::new(vault::VaultUiState::default()), false, act)
		}
		#[cfg(not(companion_ui))]
		{
			Self {
				snapshot: RwSignal::new(Snapshot::default()),
				permissions: RwSignal::new(Permissions::default()),
				link: RwSignal::new(String::new()),
				invite: RwSignal::new(None),
				problem: RwSignal::new(None),
				collector: RwSignal::new(None),
				live_workout: RwSignal::new(false),
				splash: RwSignal::new(false),
				pairing: RwSignal::new(false),
				act,
			}
		}
	}

	pub(crate) fn act(&self, action: Action) {
		#[cfg(companion_ui)]
		if self.sample_only {
			if !sample::allows(&action) {
				return;
			}
		} else if self.in_sample_vault() {
			return;
		}
		if self.problem.with_untracked(Option::is_some) {
			self.problem.set(None);
		}
		(self.act)(action);
	}

	pub(crate) fn send(&self, command: Command) {
		self.act(Action::Command(command));
	}

	/// Apply a fresh service [`Snapshot`], skipping notifications when
	/// nothing changed.
	#[cfg(not(companion_ui))]
	pub fn apply_snapshot(&self, snapshot: Snapshot) {
		crate::slot::set_if_changed(self.snapshot, snapshot);
	}

	/// Apply a fresh service [`Snapshot`], clearing in-memory Vault and Ask
	/// session data whenever the vault identity or companion access changes.
	#[cfg(companion_ui)]
	pub fn apply_snapshot(&self, snapshot: Snapshot) {
		if self.sample_only {
			return;
		}
		if !matches!(snapshot.link, Link::Unpaired) {
			self.exit_sample_vault();
		}
		let prev_gen = self.last_vault_gen.get_untracked();
		let vault_eq = self
			.last_vault
			.with_untracked(|prev| *prev == snapshot.vault);
		let vault_was_some = self.last_vault.with_untracked(Option::is_some);
		let stats_eq = self
			.last_stats_access
			.with_untracked(|prev| *prev == snapshot.stats.access);
		let prev_stats_ready = self
			.last_stats_access
			.with_untracked(|prev| *prev == StatsAccess::Ready);
		let ask_eq = self
			.last_ask_access
			.with_untracked(|prev| *prev == snapshot.ask.access);
		let prev_ask_ready = self
			.last_ask_access
			.with_untracked(|prev| *prev == StatsAccess::Ready);

		let vault_changed = (prev_gen != 0 && snapshot.vault_generation != prev_gen)
			|| (vault_was_some && !vault_eq)
			|| matches!(snapshot.link, Link::Unpaired);

		if vault_changed {
			if self
				.vault_ui
				.with_untracked(vault::VaultUiState::has_session_state)
			{
				self.vault_ui.update(vault::VaultUiState::clear_session);
			}
			if self
				.ask_ui
				.with_untracked(ask::AskUiState::has_session_state)
			{
				self.ask_ui.update(ask::AskUiState::clear_all);
			}
			if self.manage_access.get_untracked() {
				self.manage_access.set(false);
			}
			if matches!(snapshot.link, Link::Unpaired)
				&& self.segment.get_untracked() != Segment::Phone
			{
				self.segment.set(Segment::Phone);
			}
		} else {
			if snapshot.stats.access != StatsAccess::Ready
				&& self
					.vault_ui
					.with_untracked(vault::VaultUiState::has_session_state)
			{
				self.vault_ui.update(vault::VaultUiState::clear_session);
			}
			match snapshot.ask.access {
				StatsAccess::Ready => {}
				StatsAccess::Unreachable { .. } => {
					if self.ask_ui.with_untracked(ask::AskUiState::has_inflight) {
						self.ask_ui.update(ask::AskUiState::clear_transient_offline);
					}
				}
				_ => {
					if self
						.ask_ui
						.with_untracked(ask::AskUiState::has_session_state)
					{
						self.ask_ui.update(ask::AskUiState::clear_all);
					}
				}
			}
		}

		let stats_became_ready = !prev_stats_ready && snapshot.stats.access == StatsAccess::Ready;
		let ask_became_ready = !prev_ask_ready && snapshot.ask.access == StatsAccess::Ready;

		if snapshot.vault_generation != prev_gen {
			self.last_vault_gen.set(snapshot.vault_generation);
		}
		if !vault_eq {
			self.last_vault.set(snapshot.vault.clone());
		}
		if !stats_eq {
			self.last_stats_access.set(snapshot.stats.access.clone());
		}
		if !ask_eq {
			self.last_ask_access.set(snapshot.ask.access.clone());
		}
		if self.snapshot.with_untracked(|cur| *cur != snapshot) {
			self.snapshot.set(snapshot);
		}

		let segment = self.segment.get_untracked();
		if stats_became_ready && segment == Segment::Vault {
			self.reload_vault();
		}
		if ask_became_ready && segment == Segment::Ask {
			self.reload_ask();
		}
	}
}

#[cfg(companion_ui)]
impl State {
	fn build(vault_ui: RwSignal<vault::VaultUiState>, sample_only: bool, act: Act) -> Self {
		Self {
			snapshot: RwSignal::new(Snapshot::default()),
			permissions: RwSignal::new(Permissions::default()),
			link: RwSignal::new(String::new()),
			invite: RwSignal::new(None),
			problem: RwSignal::new(None),
			collector: RwSignal::new(None),
			live_workout: RwSignal::new(false),
			splash: RwSignal::new(false),
			pairing: RwSignal::new(false),
			segment: RwSignal::new(Segment::Phone),
			vault_ui,
			ask_ui: RwSignal::new(ask::AskUiState {
				message_limit: 50,
				..ask::AskUiState::default()
			}),
			cap_stats: RwSignal::new(true),
			cap_ask: RwSignal::new(false),
			manage_access: RwSignal::new(false),
			last_vault_gen: RwSignal::new(0),
			last_vault: RwSignal::new(None),
			last_stats_access: RwSignal::new(StatsAccess::NotRequested),
			last_ask_access: RwSignal::new(StatsAccess::NotRequested),
			sample_only,
			sample_open: RwSignal::new(false),
			sample_session: Arc::new(OnceLock::new()),
			act,
		}
	}

	/// Build an isolated, read-only Sample vault [`State`] backed by
	/// `vault_ui` and a pure in-memory action handler `act`.
	pub(crate) fn new_sample(vault_ui: RwSignal<vault::VaultUiState>, act: Act) -> Self {
		Self::build(vault_ui, true, act)
	}

	/// Whether this [`State`] is an isolated, read-only Sample vault session.
	pub fn is_sample(&self) -> bool {
		self.sample_only
	}

	/// Whether the isolated Sample vault is currently open over an unpaired
	/// phone.
	pub fn in_sample_vault(&self) -> bool {
		!self.sample_only
			&& self.sample_open.get_untracked()
			&& !self.pairing.get_untracked()
			&& self
				.snapshot
				.with_untracked(|s| matches!(s.link, Link::Unpaired))
	}

	/// Enter the isolated, read-only Sample vault from an unpaired phone.
	///
	/// Returns `false` without changing anything if this phone is already
	/// paired, currently in the pairing flow, or already a sample session.
	pub fn enter_sample_vault(&self) -> bool {
		if self.sample_only
			|| self.pairing.get_untracked()
			|| !self
				.snapshot
				.with_untracked(|s| matches!(s.link, Link::Unpaired))
		{
			return false;
		}
		let existed = self.sample_session.get().is_some();
		let session = self.sample_session.get_or_init(sample::new_session);
		if existed {
			sample::reset_session(session);
		}
		self.sample_open.set(true);
		true
	}

	/// Exit the isolated Sample vault, clearing its in-memory fixtures and
	/// returning immediately to the phone's actual state.
	pub fn exit_sample_vault(&self) {
		if self.sample_only {
			return;
		}
		if self.sample_open.get_untracked() {
			self.sample_open.set(false);
		}
		if let Some(session) = self.sample_session.get() {
			sample::clear_session(session);
		}
	}

	/// The isolated [`State`] backing the active Sample vault session, if
	/// Sample vault is currently open.
	pub(crate) fn active_sample_state(&self) -> Option<State> {
		if !self.in_sample_vault() {
			return None;
		}
		self.sample_session.get().cloned()
	}

	/// Align the capability selection switches with what is already enabled
	/// plus the focused segment's capability.
	pub(crate) fn sync_capability_toggles(&self, focus: CompanionCapability) {
		if self.sample_only {
			return;
		}
		let (has_stats, has_ask) = self.snapshot.with_untracked(|s| {
			(
				s.stats.access == StatsAccess::Ready,
				s.ask.access == StatsAccess::Ready,
			)
		});
		self.cap_stats
			.set(has_stats || focus == CompanionCapability::StatsSummary);
		self.cap_ask
			.set(has_ask || focus == CompanionCapability::AskAgents);
	}

	/// Switch between Phone, Vault, and Ask without prompting for any OS
	/// collection permissions.
	pub fn select_segment(&self, segment: Segment) {
		if self.sample_only {
			if matches!(segment, Segment::Vault | Segment::Ask) {
				if self.segment.get_untracked() != segment {
					self.segment.set(segment);
				}
				if segment == Segment::Vault
					&& self
						.vault_ui
						.with_untracked(|ui| ui.catalog_state == LoadState::Idle)
				{
					self.reload_vault();
				}
			}
			return;
		}
		if self.segment.get_untracked() != segment {
			self.segment.set(segment);
		}
		if self.manage_access.get_untracked() {
			self.manage_access.set(false);
		}
		match segment {
			Segment::Phone => {}
			Segment::Vault => {
				self.sync_capability_toggles(CompanionCapability::StatsSummary);
				let access = self.snapshot.with_untracked(|s| s.stats.access.clone());
				match access {
					StatsAccess::Ready => {
						if self
							.vault_ui
							.with_untracked(|ui| ui.catalog_state == LoadState::Idle)
						{
							self.reload_vault();
						}
					}
					StatsAccess::Checking => self.send(Command::RefreshCompanion),
					_ => {}
				}
			}
			Segment::Ask => {
				self.sync_capability_toggles(CompanionCapability::AskAgents);
				let access = self.snapshot.with_untracked(|s| s.ask.access.clone());
				match access {
					StatsAccess::Ready => {
						let idle = self.ask_ui.with_untracked(|ui| {
							ui.agents_state == LoadState::Idle
								|| ui.messages_state == LoadState::Idle
						});
						if idle {
							self.reload_ask();
						}
					}
					StatsAccess::Checking => self.send(Command::RefreshCompanion),
					_ => {}
				}
			}
		}
	}

	/// Change the Vault time range, invalidating any in-flight catalog or
	/// detail request from the previous range.
	pub fn set_stats_window(&self, window: StatsWindow) {
		let mut selected = None;
		let mut catalog_req = 0;
		let mut detail_req = 0;
		self.vault_ui.update(|ui| {
			ui.window = window;
			ui.catalog_seq = ui.catalog_seq.wrapping_add(1);
			ui.detail_seq = ui.detail_seq.wrapping_add(1);
			catalog_req = ui.catalog_seq;
			detail_req = ui.detail_seq;
			ui.catalog_state = LoadState::Loading;
			ui.loading_more = false;
			ui.streams.clear();
			ui.next_offset = None;
			ui.error = None;
			selected.clone_from(&ui.selected_stream);
			if selected.is_some() {
				ui.loading_detail = true;
				ui.detail = None;
				ui.detail_error = None;
				ui.next_channel_offset = None;
				ui.next_group_offset = None;
			}
		});
		self.act(Action::LoadVaultCatalog {
			window,
			offset: 0,
			append: false,
			request_id: catalog_req,
		});
		if let Some(stream) = selected {
			self.act(Action::LoadStreamDetail {
				stream,
				window,
				channel_offset: 0,
				group_offset: 0,
				append_channels: false,
				append_groups: false,
				request_id: detail_req,
			});
		}
	}

	/// Reload the currently visible Vault view (opened stream or catalog page
	/// 0).
	pub fn reload_vault(&self) {
		let mut window = StatsWindow::Day;
		let mut selected = None;
		let mut req = 0;
		self.vault_ui.update(|ui| {
			window = ui.window;
			selected.clone_from(&ui.selected_stream);
			if selected.is_some() {
				ui.detail_seq = ui.detail_seq.wrapping_add(1);
				req = ui.detail_seq;
				ui.loading_detail = true;
				ui.detail_error = None;
			} else {
				ui.catalog_seq = ui.catalog_seq.wrapping_add(1);
				req = ui.catalog_seq;
				ui.catalog_state.begin();
				ui.loading_more = false;
				ui.error = None;
			}
		});
		if let Some(stream) = selected {
			self.act(Action::LoadStreamDetail {
				stream,
				window,
				channel_offset: 0,
				group_offset: 0,
				append_channels: false,
				append_groups: false,
				request_id: req,
			});
		} else {
			self.act(Action::LoadVaultCatalog {
				window,
				offset: 0,
				append: false,
				request_id: req,
			});
		}
	}

	/// Load the next bounded page of permitted Vault streams.
	pub fn load_more_vault_streams(&self, offset: usize) {
		let mut window = StatsWindow::Day;
		let mut req = 0;
		let mut start = false;
		self.vault_ui.update(|ui| {
			if ui.loading_more {
				return;
			}
			window = ui.window;
			ui.catalog_seq = ui.catalog_seq.wrapping_add(1);
			req = ui.catalog_seq;
			ui.loading_more = true;
			ui.error = None;
			start = true;
		});
		if start {
			self.act(Action::LoadVaultCatalog {
				window,
				offset,
				append: true,
				request_id: req,
			});
		}
	}

	/// Open one stream for on-demand detail, ignoring any earlier stream's
	/// in-flight detail reply.
	pub fn open_vault_stream(&self, stream: String) {
		let mut window = StatsWindow::Day;
		let mut req = 0;
		self.vault_ui.update(|ui| {
			window = ui.window;
			ui.detail_seq = ui.detail_seq.wrapping_add(1);
			req = ui.detail_seq;
			ui.selected_stream = Some(stream.clone());
			ui.loading_detail = true;
			ui.detail = None;
			ui.detail_from = None;
			ui.detail_to = None;
			ui.detail_fetched = None;
			ui.total_channels = 0;
			ui.next_channel_offset = None;
			ui.total_groups = 0;
			ui.next_group_offset = None;
			ui.detail_error = None;
		});
		self.act(Action::LoadStreamDetail {
			stream,
			window,
			channel_offset: 0,
			group_offset: 0,
			append_channels: false,
			append_groups: false,
			request_id: req,
		});
	}

	/// Return from stream detail to the family-grouped catalog, invalidating
	/// any in-flight detail reply.
	pub fn close_vault_stream(&self) {
		self.vault_ui.update(|ui| {
			ui.detail_seq = ui.detail_seq.wrapping_add(1);
			ui.selected_stream = None;
			ui.loading_detail = false;
			ui.detail = None;
			ui.detail_error = None;
		});
	}

	/// Load the next bounded page of channels for the opened numeric stream.
	pub fn load_more_stream_channels(&self, channel_offset: usize) {
		let mut stream = None;
		let mut window = StatsWindow::Day;
		let mut req = 0;
		self.vault_ui.update(|ui| {
			if ui.loading_detail {
				return;
			}
			stream.clone_from(&ui.selected_stream);
			window = ui.window;
			if stream.is_some() {
				ui.detail_seq = ui.detail_seq.wrapping_add(1);
				req = ui.detail_seq;
				ui.loading_detail = true;
				ui.detail_error = None;
			}
		});
		if let Some(stream) = stream {
			self.act(Action::LoadStreamDetail {
				stream,
				window,
				channel_offset,
				group_offset: 0,
				append_channels: true,
				append_groups: false,
				request_id: req,
			});
		}
	}

	/// Load the next bounded page of duration groups for the opened event
	/// stream.
	pub fn load_more_stream_groups(&self, group_offset: usize) {
		let mut stream = None;
		let mut window = StatsWindow::Day;
		let mut req = 0;
		self.vault_ui.update(|ui| {
			if ui.loading_detail {
				return;
			}
			stream.clone_from(&ui.selected_stream);
			window = ui.window;
			if stream.is_some() {
				ui.detail_seq = ui.detail_seq.wrapping_add(1);
				req = ui.detail_seq;
				ui.loading_detail = true;
				ui.detail_error = None;
			}
		});
		if let Some(stream) = stream {
			self.act(Action::LoadStreamDetail {
				stream,
				window,
				channel_offset: 0,
				group_offset,
				append_channels: false,
				append_groups: true,
				request_id: req,
			});
		}
	}

	/// Apply a catalog page reply if its `request_id` is still current.
	pub fn apply_vault_catalog(&self, request_id: u64, append: bool, reply: StatsReply) {
		apply_vault_catalog_to(self.vault_ui, request_id, append, reply);
	}

	/// Apply a stream detail reply if its `request_id` is still current.
	pub fn apply_stream_detail(
		&self,
		request_id: u64,
		append_channels: bool,
		append_groups: bool,
		reply: StreamDetailReply,
	) {
		apply_stream_detail_to(
			self.vault_ui,
			request_id,
			append_channels,
			append_groups,
			reply,
		);
	}

	/// Refresh both the approved agent directory and this phone's messages.
	pub fn reload_ask(&self) {
		if self.sample_only {
			return;
		}
		let mut agents_req = 0;
		let mut messages_req = 0;
		let mut limit = 50;
		self.ask_ui.update(|ui| {
			ui.agents_seq = ui.agents_seq.wrapping_add(1);
			ui.messages_seq = ui.messages_seq.wrapping_add(1);
			agents_req = ui.agents_seq;
			messages_req = ui.messages_seq;
			ui.agents_state.begin();
			ui.messages_state.begin();
			ui.load_error = None;
			limit = ui.message_limit.max(50);
		});
		self.act(Action::LoadAskAgents {
			request_id: agents_req,
		});
		self.act(Action::LoadAskMessages {
			limit,
			request_id: messages_req,
		});
	}

	/// Refresh only this phone's messages (used by background auto-refresh
	/// while Ask is visible and waiting on an agent reply).
	pub fn refresh_ask_messages(&self) {
		if self.sample_only {
			return;
		}
		let mut req = 0;
		let mut limit = 50;
		self.ask_ui.update(|ui| {
			ui.messages_seq = ui.messages_seq.wrapping_add(1);
			req = ui.messages_seq;
			ui.messages_state.begin();
			limit = ui.message_limit.max(50);
		});
		self.act(Action::LoadAskMessages {
			limit,
			request_id: req,
		});
	}

	/// Load more messages up to `limit` (bounded to 200 by the vault).
	pub fn load_more_ask_messages(&self, limit: usize) {
		if self.sample_only {
			return;
		}
		let limit = limit.clamp(50, 200);
		let mut req = 0;
		self.ask_ui.update(|ui| {
			ui.message_limit = limit;
			ui.messages_seq = ui.messages_seq.wrapping_add(1);
			req = ui.messages_seq;
			ui.messages_state.begin();
		});
		self.act(Action::LoadAskMessages {
			limit,
			request_id: req,
		});
	}

	/// Choose which approved agent the composer addresses.
	pub fn select_ask_recipient(&self, id: String) {
		if self.sample_only {
			return;
		}
		self.ask_ui.update(|ui| {
			if ui.recipient_id.as_deref() != Some(id.as_str()) {
				ui.recipient_id = Some(id);
				ui.draft_dedupe = None;
				ui.send_error = None;
			}
		});
	}

	/// Update the editable draft question (survives segment switches; resets
	/// any unresolved dedupe key only when the text actually changes).
	pub fn set_ask_draft(&self, text: &str) {
		if self.sample_only {
			return;
		}
		self.ask_ui.update(|ui| {
			if ui.draft_question != text {
				text.clone_into(&mut ui.draft_question);
				ui.draft_dedupe = None;
				ui.send_error = None;
			}
		});
	}

	/// Prepare the composer for a follow-up question to `agent_id`.
	pub fn prepare_ask_followup(&self, agent_id: String) {
		if self.sample_only {
			return;
		}
		self.ask_ui.update(|ui| {
			if ui.agents.iter().any(|agent| agent.id == agent_id) {
				ui.recipient_id = Some(agent_id);
			}
			ui.draft_dedupe = None;
			ui.send_error = None;
		});
	}

	/// Submit the composed question, blocking duplicate taps while in flight
	/// and reusing the same `dedupe` key across unresolved retries.
	pub fn submit_ask_question(&self) {
		if self.sample_only {
			return;
		}
		let nonce = self.snapshot.with_untracked(|s| {
			let raw = s.session_nonce.as_str();
			if raw.len() >= 6
				&& raw
					.chars()
					.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
			{
				raw.to_owned()
			} else {
				"session".to_owned()
			}
		});
		let mut dispatch: Option<(String, String, String, u64)> = None;
		self.ask_ui.update(|ui| {
			if ui.sending {
				return;
			}
			let Some(to) = ui.recipient_id.clone().filter(|id| !id.trim().is_empty()) else {
				ui.send_error = Some("Choose an approved agent before sending.".to_owned());
				return;
			};
			let question = ui.draft_question.trim().to_owned();
			if question.is_empty() {
				ui.send_error = Some("Enter a question before sending.".to_owned());
				return;
			}
			let dedupe = if let Some(existing) = ui.draft_dedupe.clone() {
				existing
			} else {
				ui.draft_counter = ui.draft_counter.saturating_add(1);
				let minted = format!("m-{nonce}-{}", ui.draft_counter);
				ui.draft_dedupe = Some(minted.clone());
				minted
			};
			ui.send_seq = ui.send_seq.wrapping_add(1);
			ui.sending = true;
			ui.send_error = None;
			dispatch = Some((to, question, dedupe, ui.send_seq));
		});
		if let Some((to, question, dedupe, request_id)) = dispatch {
			self.act(Action::SendAskMessage {
				to,
				question,
				dedupe,
				request_id,
			});
		}
	}

	/// Refresh a single waiting message by id.
	pub fn check_ask_message(&self, id: String) {
		if self.sample_only {
			return;
		}
		let mut req = 0;
		self.ask_ui.update(|ui| {
			ui.messages_seq = ui.messages_seq.wrapping_add(1);
			req = ui.messages_seq;
		});
		self.act(Action::CheckAskMessage {
			id,
			request_id: req,
		});
	}

	/// Apply an approved-agent directory reply if its `request_id` is current.
	pub fn apply_ask_agents(&self, request_id: u64, reply: CompanionAgentsReply) {
		self.ask_ui.update(|ui| {
			if ui.agents_seq != request_id {
				return;
			}
			let succeeded = reply.access == StatsAccess::Ready && reply.problem.is_none();
			ui.agents_state.finish(succeeded);
			if succeeded {
				ui.agents = reply.agents;
				ui.load_error = None;
				let still_valid = ui
					.recipient_id
					.as_deref()
					.is_some_and(|id| ui.agents.iter().any(|agent| agent.id == id));
				if !still_valid {
					ui.recipient_id = ui.agents.first().map(|agent| agent.id.clone());
					ui.draft_dedupe = None;
				}
			} else if let Some(problem) = reply.problem {
				ui.load_error = Some(problem);
			}
		});
	}

	/// Apply a companion messages list reply if its `request_id` is current.
	pub fn apply_ask_messages(&self, request_id: u64, reply: CompanionMessagesReply) {
		self.ask_ui.update(|ui| {
			if ui.messages_seq != request_id {
				return;
			}
			let succeeded = reply.access == StatsAccess::Ready && reply.problem.is_none();
			ui.messages_state.finish(succeeded);
			if succeeded {
				ui.messages = reply.messages;
				ui.fetched = reply.fetched;
				ui.load_error = None;
			} else if let Some(problem) = reply.problem {
				ui.load_error = Some(problem);
			}
		});
	}

	/// Apply the result of submitting a question. On success, clears the draft
	/// and dedupe key and inserts the message; on failure, retains both draft
	/// and dedupe key for an idempotent retry.
	pub fn apply_ask_send(&self, request_id: u64, reply: CompanionMessageReply) {
		self.ask_ui.update(|ui| {
			if ui.send_seq != request_id {
				return;
			}
			ui.sending = false;
			if let Some(message) = reply.message {
				ui.draft_question.clear();
				ui.draft_dedupe = None;
				ui.send_error = None;
				ui.messages_state.mark_loaded();
				if let Some(slot) = ui.messages.iter_mut().find(|m| m.id == message.id) {
					*slot = message;
				} else {
					ui.messages.insert(0, message);
				}
			} else {
				ui.send_error = reply
					.problem
					.or_else(|| Some("Could not send your question; try again.".to_owned()));
			}
		});
	}

	/// Apply a single-message refresh reply if its `request_id` is current.
	pub fn apply_ask_message(&self, request_id: u64, reply: CompanionMessageReply) {
		self.ask_ui.update(|ui| {
			if ui.messages_seq != request_id {
				return;
			}
			if let Some(message) = reply.message {
				ui.load_error = None;
				if let Some(slot) = ui.messages.iter_mut().find(|m| m.id == message.id) {
					*slot = message;
				} else {
					ui.messages.insert(0, message);
				}
			} else if let Some(problem) = reply.problem {
				ui.load_error = Some(problem);
			}
		});
	}
}

#[cfg(companion_ui)]
pub(crate) fn apply_vault_catalog_to(
	vault_ui: RwSignal<vault::VaultUiState>,
	request_id: u64,
	append: bool,
	reply: StatsReply,
) {
	vault_ui.update(|ui| {
		if ui.catalog_seq != request_id {
			return;
		}
		let summary = reply.summary;
		let succeeded = summary
			.as_ref()
			.is_some_and(|summary| summary.window == ui.window);
		ui.catalog_state.finish(succeeded);
		ui.loading_more = false;
		if let Some(summary) = summary {
			if summary.window != ui.window {
				return;
			}
			ui.from = Some(summary.from);
			ui.to = Some(summary.to);
			ui.fetched = (!summary.fetched.is_empty()).then_some(summary.fetched);
			ui.total_streams = summary.total_streams.max(summary.streams.len());
			ui.next_offset = summary.next_offset;
			ui.error = None;
			if append {
				for stream in summary.streams {
					if let Some(slot) = ui
						.streams
						.iter_mut()
						.find(|existing| existing.stream == stream.stream)
					{
						*slot = stream;
					} else {
						ui.streams.push(stream);
					}
				}
			} else {
				ui.streams = summary.streams;
			}
		} else {
			ui.error = reply.problem;
		}
	});
}

#[cfg(companion_ui)]
pub(crate) fn apply_stream_detail_to(
	vault_ui: RwSignal<vault::VaultUiState>,
	request_id: u64,
	append_channels: bool,
	append_groups: bool,
	reply: StreamDetailReply,
) {
	vault_ui.update(|ui| {
		if ui.detail_seq != request_id {
			return;
		}
		ui.loading_detail = false;
		if reply.window != ui.window {
			return;
		}
		if let Some(incoming) = reply.stream {
			if ui.selected_stream.as_deref() != Some(incoming.stream.as_str()) {
				return;
			}
			ui.detail_from = reply.from;
			ui.detail_to = reply.to;
			ui.detail_fetched = reply.fetched;
			ui.total_channels = reply.total_channels;
			ui.next_channel_offset = reply.next_channel_offset;
			ui.total_groups = reply.total_groups;
			ui.next_group_offset = reply.next_group_offset;
			ui.detail_error = None;
			if append_channels
				&& let Some(existing) = ui.detail.as_mut()
				&& let (
					StatsDetail::Numeric {
						channels: cur_channels,
						channels_truncated,
						..
					},
					StatsDetail::Numeric {
						channels: new_channels,
						channels_truncated: new_trunc,
						..
					},
				) = (&mut existing.detail, &incoming.detail)
			{
				for ch in new_channels {
					if !cur_channels.iter().any(|c| c.name == ch.name) {
						cur_channels.push(ch.clone());
					}
				}
				*channels_truncated = *new_trunc;
			} else if append_groups
				&& let Some(existing) = ui.detail.as_mut()
				&& let (
					StatsDetail::Durations {
						groups: cur_groups,
						truncated,
						..
					},
					StatsDetail::Durations {
						groups: new_groups,
						truncated: new_trunc,
						..
					},
				) = (&mut existing.detail, &incoming.detail)
			{
				for group in new_groups {
					if !cur_groups.iter().any(|g| g.group == group.group) {
						cur_groups.push(group.clone());
					}
				}
				*truncated = *new_trunc;
			} else {
				ui.detail = Some(incoming);
			}
		} else {
			ui.detail_error = reply.problem;
		}
	});
}

#[cfg(companion_ui)]
/// The whole screen. One stage is built at a time, keyed so a pairing step
/// keeps its typed link and a snapshot does not rebuild the stage beneath it.
///
/// When paired (`Stage::Home`), the top bar and three-segment switcher
/// (`Phone · Vault · Ask`) stay pinned above the scroll area so navigation is
/// always discoverable and reachable at a 390×840 viewport.
#[component]
pub fn Screen(state: State) -> Element {
	let splash = state.splash;
	View()
		.class(theme::SCREEN)
		.child(screen_header(&state))
		.child(
			ScrollView().class("flex-1").test_id("phone-scroll").child(
				View()
					.class(theme::CONTENT)
					.child(storage_card(&state))
					.child(invite_card(&state))
					.child(stage_view(&state)),
			),
		)
		// The splash must be a direct child: `Show` would wrap it in a
		// zero-height region, and its `absolute inset-0` would then cover
		// that wrapper instead of the screen.
		.children(splash.get().then(splash::splash))
}

#[cfg(companion_ui)]
/// Which pinned header is active above the scroll view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum HeaderKind {
	Home,
	Sample,
}

#[cfg(companion_ui)]
/// Pinned header shown in [`Stage::Home`] (real paired navigation) or
/// [`Stage::Sample`] (clearly labelled read-only Sample vault with an exit
/// action and `Vault · Ask` navigation).
fn screen_header(state: &State) -> Element {
	let snapshot = state.snapshot;
	let pairing = state.pairing;
	let sample_open = state.sample_open;
	let state = state.clone();
	For(
		move || {
			let p = pairing.get();
			let sample = sample_open.get();
			let kind = match snapshot.with(|s| stage(&s.link, p, sample)) {
				Stage::Home => Some(HeaderKind::Home),
				Stage::Sample => Some(HeaderKind::Sample),
				Stage::Welcome | Stage::Pair => None,
			};
			kind.into_iter().collect::<Vec<_>>()
		},
		Clone::clone,
		move |kind| {
			match kind {
				HeaderKind::Home => {
					View()
						.class(
							"gap-3 px-5 pt-safe-offset-4 pb-3 border-b border-[#2A2560] \
							 bg-[#0E0C24]",
						)
						.child(top_bar(&state))
						.child(segment_bar(&state))
				}
				HeaderKind::Sample => {
					if let Some(session) = state.active_sample_state() {
						let exit = state.clone();
						sample::header(&session, move || exit.exit_sample_vault())
					} else {
						View()
					}
				}
			}
		},
	)
}

#[cfg(companion_ui)]
/// Three-segment navigation (`Phone · Vault · Ask`), sized to fit cleanly at
/// 390px wide without clipping or wrapping.
fn segment_bar(state: &State) -> Element {
	let segment = state.segment;
	let state = state.clone();
	For(
		move || vec![segment.get()],
		Clone::clone,
		move |active| {
			View()
				.class("flex-row gap-1 p-1 rounded-2xl border border-[#2A2560] bg-[#17143A]")
				.test_id("segment-bar")
				.children(Segment::ALL.into_iter().map(|tab| {
					let pick = state.clone();
					let is_active = tab == active;
					Button(tab.label())
						.class(if is_active {
							"flex-1 py-2.5 rounded-xl bg-[#6B5BF5] text-white text-sm \
							 font-semibold active:bg-[#5A4AE6]"
						} else {
							"flex-1 py-2.5 rounded-xl text-[#A9A3D6] text-sm font-medium \
							 active:bg-[#221E4F]"
						})
						.accessibility_label(format!("{} tab", tab.label()))
						.test_id(format!("tab-{}", tab.id()))
						.on_press(move || pick.select_segment(tab))
				}))
		},
	)
}

#[cfg(companion_ui)]
/// Which stage the screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Stage {
	/// The welcome screen, before the owner asks to pair.
	Welcome,
	/// Isolated, read-only Sample vault opened from Welcome.
	Sample,
	/// Pairing: the link and the approval code.
	Pair,
	/// Paired, or paired and waiting for the vault to answer.
	Home,
}

#[cfg(companion_ui)]
/// The stage a link and the owner's choice lead to.
fn stage(link: &Link, pairing: bool, sample_open: bool) -> Stage {
	match link {
		Link::Unpaired if pairing => Stage::Pair,
		Link::Unpaired if sample_open => Stage::Sample,
		Link::Unpaired => Stage::Welcome,
		Link::Connecting | Link::Pending { .. } => Stage::Pair,
		Link::Unreachable { .. } | Link::Revoked | Link::Ready => Stage::Home,
	}
}

#[cfg(companion_ui)]
fn stage_view(state: &State) -> Element {
	let snapshot = state.snapshot;
	let pairing = state.pairing;
	let sample_open = state.sample_open;
	let state = state.clone();
	For(
		move || {
			let p = pairing.get();
			let sample = sample_open.get();
			vec![snapshot.with(|s| stage(&s.link, p, sample))]
		},
		Clone::clone,
		move |stage| {
			match stage {
				Stage::Welcome => welcome_view(&state),
				Stage::Sample => {
					if let Some(session) = state.active_sample_state() {
						sample::body(&session)
					} else {
						welcome_view(&state)
					}
				}
				Stage::Pair => pair_stage(&state),
				Stage::Home => home_view(&state),
			}
		},
	)
}

#[cfg(companion_ui)]
/// The card for one link the operating system delivered.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct InvitePart {
	invite: Invite,
	replace: bool,
}

#[cfg(companion_ui)]
/// Shows a link the app received, above whichever stage is open.
///
/// Receiving a link only fills this card. The vault is replaced or paired
/// when, and only when, the owner taps Connect; Not now drops the link
/// without sending anything.
fn invite_card(state: &State) -> Element {
	let snapshot = state.snapshot;
	let invite = state.invite;
	let state = state.clone();
	For(
		move || {
			let replace = snapshot.with(|s| !matches!(s.link, Link::Unpaired));
			invite
				.with(Clone::clone)
				.map(|invite| InvitePart { invite, replace })
				.into_iter()
				.collect()
		},
		Clone::clone,
		move |part| {
			let connect = state.clone();
			let dismiss = state.clone();
			let link = part.invite.link().to_owned();
			let route = if part.invite.through_relay() {
				format!("through the relay at {}", part.invite.place())
			} else {
				format!("at {}", part.invite.place())
			};
			View()
				.class(theme::CARD)
				.child(
					Text(if part.replace {
						"Connect to another vault?"
					} else {
						"Connect to this vault?"
					})
					.class(theme::HEADING)
					.test_id("invite"),
				)
				.child(
					Text(format!(
						"This link points to the vault {route}. whelmo checks the vault's \
						 certificate, then asks your computer to approve this phone. Nothing is \
						 sent until you tap Connect. Only connect if you just ran `quant link` \
						 yourself."
					))
					.class(theme::MUTED),
				)
				.children(part.replace.then(|| {
					Text(
						"This phone is already connected. Connecting switches it to this vault; \
						 readings waiting on this phone stay.",
					)
					.class(theme::MUTED)
				}))
				.child(
					View()
						.class("gap-2")
						.child(
							Button("Connect")
								.class(theme::PRIMARY)
								.accessibility_label("Connect to the vault in the link")
								.test_id("invite-connect")
								.on_press(move || {
									connect.exit_sample_vault();
									connect.invite.set(None);
									connect.pairing.set(true);
									connect.send(Command::Pair { link: link.clone() });
								}),
						)
						.child(
							Button("Not now")
								.class(theme::QUIET)
								.test_id("invite-dismiss")
								.on_press(move || dismiss.invite.set(None)),
						),
				)
		},
	)
}

#[cfg(companion_ui)]
/// The first thing a new owner sees: connecting to desktop Quant and the three
/// promises that make it worth handing over a phone.
fn welcome_view(state: &State) -> Element {
	let start = state.clone();
	let sample = state.clone();
	View()
		.class("gap-4 pt-1")
		.child(
			theme::logo("w-14 h-14").entering(Presence::fade().scale(0.9).spring(Spring::GENTLE)),
		)
		.child(
			View()
				.class("gap-2")
				.child(Text("YOUR PRIVATE MEMORY").class(theme::EYEBROW))
				.child(
					Text("Measure your life. Keep it yours.")
						.class("text-2xl font-bold leading-tight text-[#F4F1FF]")
						.test_id("welcome"),
				)
				.child(
					Text(
						"Scan desktop whelmo's QR code or open a whelmo link to connect to your \
						 vault.",
					)
					.class(theme::MUTED),
				),
		)
		.child(
			View()
				.class("gap-2")
				.child(promise(
					0,
					Icon::Link,
					"Connect from desktop whelmo",
					"Open a whelmo link or scan desktop whelmo's QR code; review the vault before \
					 connecting, or paste as fallback.",
				))
				.child(promise(
					1,
					Icon::Lock,
					"Write-only by default",
					"Recording starts with write-only access. Stats and Ask stay off until you \
					 approve them on your computer.",
				))
				.child(promise(
					2,
					Icon::Pulse,
					"Collects quietly, even offline",
					"Collection permissions appear only when you turn sources on. Readings wait \
					 encrypted until your vault answers.",
				)),
		)
		.child(
			View()
				.class("gap-2")
				.child(
					Button("Connect to my vault")
						.class(theme::PRIMARY)
						.test_id("get-started")
						.on_press(move || {
							start.problem.set(None);
							start.pairing.set(true);
						}),
				)
				.child(
					Text(
						"Compare and approve the pairing code in desktop whelmo on your computer.",
					)
					.class(theme::CAPTION),
				)
				.child(
					Button("Explore sample vault")
						.class(theme::SECONDARY)
						.test_id("open-sample-vault")
						.on_press(move || {
							let _ = sample.enter_sample_vault();
						}),
				)
				.child(
					Text(
						"Browse fictional, read-only Vault stats and Ask examples offline. \
						 Nothing is paired or recorded.",
					)
					.class(theme::CAPTION),
				),
		)
}

#[cfg(companion_ui)]
/// One of the welcome screen's three promises, rising into place in turn.
fn promise(n: u8, icon: Icon, title: &'static str, text: &'static str) -> Element {
	View()
		.class("flex-row items-start gap-3 p-3 rounded-2xl bg-[#17143A]")
		.entering(
			Presence::fade()
				.slide_by(0.0, 18.0)
				.spring(Spring::GENTLE)
				.delay(150.0 + 120.0 * f32::from(n)),
		)
		.child(theme::tile(icon))
		.child(
			View()
				.class("flex-1 gap-0.5")
				.child(Text(title).class(theme::LABEL))
				.child(Text(text).class(theme::CAPTION)),
		)
}

#[cfg(companion_ui)]
/// Pairing: the link, then the code the owner approves.
fn pair_stage(state: &State) -> Element {
	let snapshot = state.snapshot;
	let problem = state.problem;
	let message = move || {
		let err = problem.with(Clone::clone);
		snapshot.with(|snapshot| {
			err.or_else(|| snapshot.notice.as_ref().map(|notice| notice.text.clone()))
				.filter(|text| !text.is_empty() && *text != snapshot.headline)
		})
	};
	let back = state.clone();
	View()
		.class("gap-6 pt-2")
		.child(Show(
			move || snapshot.with(|s| s.link == Link::Unpaired),
			move || {
				let back = back.clone();
				Button("Back")
					.class(theme::QUIET)
					.test_id("back")
					.on_press(move || {
						back.problem.set(None);
						back.pairing.set(false);
					})
			},
		))
		.child(vault_card(state))
		.child(Show(
			move || message().is_some(),
			move || {
				Text(move || message().unwrap_or_default())
					.class(theme::PROBLEM)
					.test_id("notice")
			},
		))
}

#[cfg(companion_ui)]
/// Paired: switches cleanly between Phone, Vault, and Ask.
fn home_view(state: &State) -> Element {
	let segment = state.segment;
	let state = state.clone();
	For(
		move || vec![segment.get()],
		Clone::clone,
		move |active| {
			match active {
				Segment::Phone => phone_segment(&state),
				Segment::Vault => vault::vault_segment(&state),
				Segment::Ask => ask::ask_segment(&state),
			}
		},
	)
}

#[cfg(companion_ui)]
/// The Phone segment: recording status, vault connection, permissions,
/// delivery, wearables, and local sources.
fn phone_segment(state: &State) -> Element {
	View()
		.class("gap-5")
		.child(hero(state))
		.child(vault_card(state))
		.child(permissions_card(state))
		.child(delivery_card(state))
		// The watch card sits above the source list rather than last: with
		// every permission still unasked, the cards above it already fill a
		// 3200-point test viewport, and the unchanged wearables test must be
		// able to reach its buttons.
		.child(wearables_card(state))
		.child(collecting_card(state))
}

#[cfg(companion_ui)]
/// The mark and the lettering that follows it on the left, whether the phone
/// is recording on the right.
fn top_bar(state: &State) -> Element {
	let snapshot = state.snapshot;
	let mut lettering = theme::wordmark_after_mark("w-[83px] h-[21px]").aria_hidden(true);
	lettering.props.accessibility_label = None;
	View()
		.class("flex-row items-center justify-between")
		.child(
			View()
				.class("flex-row items-center")
				.child(theme::logo("w-8 h-8"))
				.child(lettering),
		)
		.child(For(
			move || vec![snapshot.with(|s| s.collecting)],
			Clone::clone,
			status_pill,
		))
}

#[cfg(companion_ui)]
/// The recording or paused pill.
fn status_pill(collecting: bool) -> Element {
	let (pill, dot, label, ink) = if collecting {
		(
			"flex-row items-center gap-2 px-3 py-1.5 rounded-full bg-[#2B1C3A]",
			"w-2 h-2 rounded-full bg-[#FF7A59] animate-pulse",
			"RECORDING",
			"text-xs font-semibold text-[#FF9C82]",
		)
	} else {
		(
			"flex-row items-center gap-2 px-3 py-1.5 rounded-full bg-[#221E4F]",
			"w-2 h-2 rounded-full bg-[#6F68A8]",
			"PAUSED",
			"text-xs font-semibold text-[#A9A3D6]",
		)
	};
	View()
		.class(pill)
		.child(View().class(dot))
		.child(Text(label).class(ink))
}

#[cfg(companion_ui)]
/// What the phone is doing now, and the switch that starts or stops it.
fn hero(state: &State) -> Element {
	let snapshot = state.snapshot;
	let problem = state.problem;
	let message = move || {
		let err = problem.with(Clone::clone);
		snapshot.with(|snapshot| {
			err.or_else(|| snapshot.notice.as_ref().map(|notice| notice.text.clone()))
				.filter(|text| !text.is_empty() && *text != snapshot.headline)
		})
	};
	let toggle = state.clone();
	View()
		.class(theme::HERO)
		.child(
			Text(move || snapshot.with(|s| s.headline.clone()))
				.class(theme::TITLE)
				.test_id("headline"),
		)
		.child(Show(
			move || message().is_some(),
			move || {
				Text(move || message().unwrap_or_default())
					.class(theme::MUTED)
					.test_id("notice")
			},
		))
		.child(For(
			move || vec![snapshot.with(|s| s.collecting)],
			Clone::clone,
			move |collecting| {
				let toggle = toggle.clone();
				View()
					.class(
						"flex-row items-center justify-between gap-3 pt-4 border-t \
						 border-[#3A3380]",
					)
					.child(
						View()
							.class("flex-1 gap-1")
							.child(Text("Collect on this phone").class(theme::LABEL))
							.child(
								Text("Readings wait here, encrypted, until your vault takes them.")
									.class(theme::CAPTION),
							),
					)
					.child(
						Switch(collecting)
							.accessibility_label("Collect on this phone")
							.test_id("collecting")
							.on_toggle(move |enabled| {
								toggle.send(Command::Collect { enabled });
							}),
					)
			},
		))
}

#[cfg(companion_ui)]
/// Shown only when the encrypted spool can't be opened.
fn storage_card(state: &State) -> Element {
	let snapshot = state.snapshot;
	let pairing = state.pairing;
	let sample_open = state.sample_open;
	let state = state.clone();
	For(
		move || {
			let p = pairing.get();
			let sample = sample_open.get();
			let storage = snapshot.with(|s| {
				if stage(&s.link, p, sample) == Stage::Sample {
					Storage::Open
				} else {
					s.storage.clone()
				}
			});
			vec![storage]
		},
		Clone::clone,
		move |storage| {
			let Storage::Failed { reason } = storage else {
				return View();
			};
			let state = state.clone();
			View()
				.class(theme::CARD)
				.child(
					View()
						.class("flex-row items-center gap-3")
						.child(theme::tile_bad(Icon::Lock))
						.child(Text("This phone's storage can't be opened").class(theme::HEADING)),
				)
				.child(
					Text(format!(
						"Readings wait in an encrypted store whose key lives in this phone's \
						 keystore, and the two no longer match. ({reason})"
					))
					.class(theme::MUTED),
				)
				.child(
					Text(
						"Starting over deletes anything this phone has not delivered yet. What \
						 your vault already holds is untouched.",
					)
					.class(theme::MUTED),
				)
				.child(
					Button("Start storage over")
						.class(theme::SECONDARY)
						.test_id("reset-storage")
						.on_press(move || state.act(Action::ResetStorage)),
				)
		},
	)
}

#[cfg(companion_ui)]
/// What the vault card shows, as a region key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct VaultPart {
	link: Link,
	vault: Option<String>,
	approve: Option<String>,
}

#[cfg(companion_ui)]
fn vault_card(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || {
			vec![snapshot.with(|s| {
				VaultPart {
					link: s.link.clone(),
					vault: s.vault.clone(),
					approve: s.approve.clone(),
				}
			})]
		},
		Clone::clone,
		move |part| vault_view(&state, &part),
	)
}

#[cfg(companion_ui)]
fn vault_view(state: &State, part: &VaultPart) -> Element {
	let place = part.vault.clone().unwrap_or_default();
	match &part.link {
		Link::Unpaired => pair_view(state),
		Link::Connecting => {
			View()
				.class(theme::CARD)
				.child(
					View()
						.class("flex-row items-center gap-3")
						.child(ActivityIndicator(true))
						.child(
							Text("Connecting to your vault…")
								.class(theme::HEADING)
								.test_id("vault"),
						),
				)
				.child(Text(place).class(theme::MUTED))
		}
		Link::Pending { code } => {
			let again = state.clone();
			View()
				.class("gap-2")
				.child(Text("STEP 2 OF 2").class(theme::EYEBROW))
				.child(
					Text("Approve this phone")
						.class(theme::TITLE)
						.test_id("vault"),
				)
				.child(
					View()
						.class(format!("{} items-center", theme::HERO))
						.child(Text("PAIRING CODE").class(theme::CAPTION))
						.child(
							Text(code.clone())
								.class("text-4xl font-bold text-[#F4F1FF]")
								.test_id("code"),
						),
				)
				.child(
					Text(
						"In desktop whelmo, open Agents → Waiting for approval and approve this \
						 code — or run the command below. Pairing stays write-only; Stats and Ask \
						 stay off until you approve them separately.",
					)
					.class(theme::MUTED),
				)
				.children(
					part.approve
						.clone()
						.map(|command| Text(command).class(theme::CODE).test_id("approve")),
				)
				.child(
					View()
						.class("gap-2")
						.child(
							Button("I approved it")
								.class(theme::PRIMARY)
								.test_id("retry")
								.on_press(move || again.send(Command::Upload)),
						)
						.child(forget_button(state, "Use another link", theme::SECONDARY)),
				)
		}
		Link::Unreachable { reason } => {
			let again = state.clone();
			View()
				.class(theme::CARD)
				.child(
					View()
						.class("flex-row items-center gap-3")
						.child(theme::tile_warn(Icon::Sync))
						.child(
							View()
								.class("flex-1 gap-1")
								.child(
									Text("Your vault is out of reach")
										.class(theme::LABEL)
										.test_id("vault"),
								)
								.child(
									Text(format!(
										"Readings keep waiting on this phone and go out when it \
										 answers. {place} ({reason})"
									))
									.class(theme::MUTED),
								),
						),
				)
				.child(
					View()
						.class("gap-2")
						.child(
							Button("Try again")
								.class(theme::PRIMARY)
								.test_id("retry")
								.on_press(move || again.send(Command::Upload)),
						)
						.child(forget_button(state, "Use another link", theme::SECONDARY)),
				)
		}
		Link::Revoked => {
			View()
				.class(theme::CARD)
				.child(
					View()
						.class("flex-row items-center gap-3")
						.child(theme::tile_bad(Icon::Lock))
						.child(
							View()
								.class("flex-1 gap-1")
								.child(
									Text("Your vault no longer accepts this phone")
										.class(theme::LABEL)
										.test_id("vault"),
								)
								.child(
									Text(
										"Its access was revoked or ran out. Forget the vault, \
										 then pair again with a new link. What is waiting stays \
										 on this phone.",
									)
									.class(theme::MUTED),
								),
						),
				)
				.child(forget_button(state, "Forget this vault", theme::SECONDARY))
		}
		Link::Ready => {
			View()
				.class(theme::CARD)
				.child(
					View()
						.class("flex-row items-center gap-3")
						.child(theme::tile_ok(Icon::Shield))
						.child(
							View()
								.class("flex-1 gap-1")
								.child(
									Text("Connected to your vault")
										.class(theme::LABEL)
										.test_id("vault"),
								)
								.child(
									Text(format!(
										"{place} · Recording is write-only. Stats and Ask use \
										 separate access you approve."
									))
									.class(theme::MUTED),
								),
						),
				)
				.child(forget_button(state, "Forget this vault", theme::QUIET))
		}
	}
}

#[cfg(companion_ui)]
/// Connecting: scan desktop Quant's QR code or open a Quant link first, with
/// paste always available as a fallback.
fn pair_view(state: &State) -> Element {
	let link = state.link;
	let connect = state.clone();
	View()
		.class("gap-3")
		.child(Text("STEP 1 OF 2").class(theme::EYEBROW))
		.child(
			Text("Connect to your vault")
				.class(theme::TITLE)
				.test_id("vault"),
		)
		.child(
			View()
				.class(theme::CARD)
				.child(step(
					1,
					"Scan the QR code in desktop whelmo with your phone's camera, or open a \
					 quant://link on this phone.",
				))
				.child(
					Text("Review the vault before connecting. Or generate a link in a terminal:")
						.class(theme::MUTED),
				)
				.child(Text("quant link").class(theme::CODE)),
		)
		.child(
			View()
				.class(theme::CARD)
				.child(step(
					2,
					"Paste the quant://link here if you copied it instead.",
				))
				.child(
					TextInput()
						.class(theme::INPUT)
						.value(link.get_untracked())
						.placeholder("quant://link?addr=…")
						.accessibility_label("Pairing link")
						.test_id("link")
						.on_change(move |text: &str| link.set(text.to_owned())),
				)
				.child(
					Button("Connect")
						.class(theme::PRIMARY)
						.test_id("connect")
						.on_press(move || {
							let link = connect.link.get_untracked();
							if link.trim().is_empty() {
								connect.problem.set(Some(
									"Paste the link `quant link` prints first".to_owned(),
								));
							} else {
								connect.send(Command::Pair { link });
							}
						}),
				),
		)
}

#[cfg(companion_ui)]
/// One numbered step in the pairing instructions.
fn step(n: u8, text: &'static str) -> Element {
	View()
		.class("flex-row items-center gap-3")
		.child(
			View()
				.class("w-8 h-8 rounded-full items-center justify-center bg-[#251F5C]")
				.child(Text(n.to_string()).class("text-sm font-bold text-[#9D90FF]")),
		)
		.child(Text(text).class(theme::BODY).class("flex-1"))
}

#[cfg(companion_ui)]
fn forget_button(state: &State, label: &'static str, class: &'static str) -> Element {
	let state = state.clone();
	Button(label)
		.class(class)
		.test_id("forget")
		.on_press(move || {
			state.link.set(String::new());
			state.send(Command::Forget);
		})
}

#[cfg(companion_ui)]
/// What the collecting card shows, as a region key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CollectingPart {
	sources: Vec<SourceRow>,
	collector: Option<String>,
}

#[cfg(companion_ui)]
fn collecting_card(state: &State) -> Element {
	let snapshot = state.snapshot;
	let collector = state.collector;
	For(
		move || {
			let err = collector.with(Clone::clone);
			vec![snapshot.with(|s| {
				CollectingPart {
					sources: s.sources.clone(),
					collector: err,
				}
			})]
		},
		Clone::clone,
		move |part| {
			View()
				.class(theme::CARD)
				.child(Text("What this phone records").class(theme::HEADING))
				.children(
					part.collector
						.clone()
						.map(|problem| Text(problem).class(theme::PROBLEM).test_id("collector")),
				)
				.children(
					part.sources
						.iter()
						.filter(|row| {
							cfg!(feature = "watch")
								|| row.source != Source::Wearable
								|| row.readings > 0
								|| row.problem.is_some()
						})
						.map(source_row),
				)
		},
	)
}

#[cfg(companion_ui)]
fn source_row(row: &SourceRow) -> Element {
	let count = match (row.readings, &row.last) {
		(0, _) => "Nothing yet".to_owned(),
		(1, Some(last)) => format!("1 reading · last {last}"),
		(n, Some(last)) => format!("{n} readings · last {last}"),
		(n, None) => format!("{n} readings"),
	};
	View()
		.class(theme::ROW)
		.child(
			View()
				.class("flex-row items-center gap-3")
				.child(theme::tile(source_icon(row.source)))
				.child(Text(row.source.label()).class(theme::LABEL).class("flex-1"))
				.child(Text(count).class(theme::CAPTION)),
		)
		.children(
			row.problem
				.clone()
				.map(|problem| Text(problem).class(theme::PROBLEM)),
		)
}

#[cfg(companion_ui)]
/// The line icon that names a source in its row.
fn source_icon(source: Source) -> Icon {
	match source {
		Source::Location => Icon::Pin,
		Source::Usage => Icon::Apps,
		Source::Power => Icon::Battery,
		Source::Health => Icon::Heart,
		Source::Wearable => Icon::Watch,
		Source::Motion => Icon::Motion,
		Source::WatchSync => Icon::Sync,
		Source::Ble => Icon::Bluetooth,
	}
}

#[cfg(companion_ui)]
fn permissions_card(state: &State) -> Element {
	let permissions = state.permissions;
	let state = state.clone();
	For(
		move || vec![permissions.with(|p| *p)],
		Clone::clone,
		move |permissions| {
			let steps: Vec<_> = Step::ALL
				.into_iter()
				.filter(|step| permissions.get(*step) != Grant::Unavailable)
				.collect();
			if steps.is_empty() {
				return View();
			}
			let granted = steps
				.iter()
				.filter(|step| permissions.get(**step) == Grant::Granted)
				.count();
			let total = steps.len();
			View()
				.class(theme::CARD)
				.child(
					Text(if granted == total {
						"Permissions"
					} else {
						"Finish setup"
					})
					.class(theme::HEADING),
				)
				.child(Text(format!("{granted} of {total} allowed")).class(theme::CAPTION))
				.children(
					steps
						.into_iter()
						.map(|step| permission_row(&state, step, permissions.get(step))),
				)
		},
	)
}

#[cfg(companion_ui)]
fn permission_row(state: &State, step: Step, grant: Grant) -> Element {
	let state = state.clone();
	let granted = grant == Grant::Granted;
	View()
		.class(theme::ROW)
		.child(
			View()
				.class("flex-row items-center gap-3")
				.child(if granted {
					theme::tile_ok(Icon::Check)
				} else {
					theme::tile(step.icon())
				})
				.child(
					View()
						.class("flex-1 gap-0.5")
						.child(Text(step.title()).class(theme::LABEL))
						.child(
							Text(if granted {
								"Allowed"
							} else {
								"Not allowed yet"
							})
							.class(theme::CAPTION)
							.test_id(format!("grant-{}", step.id())),
						),
				),
		)
		.children((!granted).then(|| Text(step.why()).class(theme::MUTED)))
		.children((!granted).then(|| {
			Button(step.ask())
				.class(if step == Step::Location {
					theme::PRIMARY
				} else {
					theme::SECONDARY
				})
				.test_id(format!("allow-{}", step.id()))
				.on_press(move || state.act(Action::Allow(step)))
		}))
}

#[cfg(companion_ui)]
fn delivery_card(state: &State) -> Element {
	let snapshot = state.snapshot;
	let upload = state.clone();
	View()
		.class(theme::CARD)
		.child(Text("Delivery").class(theme::HEADING))
		.child(
			View()
				.class("flex-row items-center gap-4")
				.child(Text(move || snapshot.with(|s| s.waiting.to_string())).class(theme::STAT))
				.child(
					View()
						.class("flex-1 gap-1")
						.child(
							Text(move || {
								snapshot.with(|s| {
									match s.waiting {
										0 => "Nothing is waiting".to_owned(),
										1 => "1 reading is waiting on this phone".to_owned(),
										n => format!("{n} readings are waiting on this phone"),
									}
								})
							})
							.class(theme::BODY)
							.test_id("waiting"),
						)
						.child(
							Text(move || {
								snapshot.with(|s| {
									s.delivered.as_deref().map_or_else(
										|| "Nothing delivered since the app opened".to_owned(),
										|when| format!("Last delivered {when}"),
									)
								})
							})
							.class(theme::MUTED)
							.test_id("delivered"),
						),
				),
		)
		.child(Show(
			move || snapshot.with(|s| s.upload_problem.is_some()),
			move || {
				Text(move || snapshot.with(|s| s.upload_problem.clone().unwrap_or_default()))
					.class(theme::PROBLEM)
					.test_id("upload-problem")
			},
		))
		.child(Show(
			move || snapshot.with(|s| s.link == Link::Ready && s.waiting > 0),
			move || {
				let upload = upload.clone();
				Button("Deliver now")
					.class(theme::SECONDARY)
					.test_id("upload")
					.on_press(move || upload.send(Command::Upload))
			},
		))
}

#[cfg(companion_ui)]
fn wearables_card(state: &State) -> Element {
	let snapshot = state.snapshot;
	let push = state.clone();
	let scan = state.clone();
	View()
		.class(theme::CARD)
		.child(Text("Watches and sensors").class(theme::HEADING))
		.child(
			View()
				.class("flex-row items-center gap-3")
				.child(theme::tile(Icon::Watch))
				.child(
					Text(move || {
						snapshot.with(|s| {
							if s.watch_connected {
								s.watch_name.as_deref().map_or_else(
									|| "Watch connected".to_owned(),
									|name| format!("Watch connected · {name}"),
								)
							} else {
								"No watch linked yet · Wear OS, Apple Watch, Huawei Watch"
									.to_owned()
							}
						})
					})
					.class(theme::BODY)
					.class("flex-1")
					.test_id("watch-status"),
				),
		)
		.child(Show(
			move || snapshot.with(|s| s.latest_heart_rate_bpm.is_some() || s.steps_today.is_some()),
			move || {
				Text(move || {
					snapshot.with(|s| {
						match (s.latest_heart_rate_bpm, s.steps_today) {
							(Some(bpm), Some(steps)) => {
								format!("Latest: {bpm} bpm · {steps} steps")
							}
							(Some(bpm), None) => format!("Latest: {bpm} bpm"),
							(None, Some(steps)) => format!("Latest: {steps} steps"),
							(None, None) => String::new(),
						}
					})
				})
				.class(theme::MUTED)
				.test_id("phone-vitals")
			},
		))
		.child(
			Text(move || {
				snapshot.with(|s| {
					if s.ble_devices.is_empty() {
						"No Bluetooth straps or rings connected".to_owned()
					} else {
						format!("Bluetooth sensors: {}", s.ble_devices.join(", "))
					}
				})
			})
			.class(theme::MUTED)
			.test_id("ble-status"),
		)
		.child(
			View()
				.class("gap-2")
				.child(Show(
					move || snapshot.with(|s| s.link == Link::Ready),
					move || {
						let push = push.clone();
						Button("Pair watch with vault")
							.class(theme::SECONDARY)
							.test_id("push-watch-link")
							.on_press(move || push.act(Action::PushPairLinkToWatch))
					},
				))
				.child(
					Button("Scan Bluetooth sensors")
						.class(theme::SECONDARY)
						.test_id("scan-ble")
						.on_press(move || scan.act(Action::ScanBleSensors)),
				),
		)
}

#[cfg(test)]
mod tests {
	use std::sync::Mutex;

	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;
	use quant_model::Notice;

	use super::*;

	fn harness(snapshot: Snapshot) -> (WidgetTester, State, Arc<Mutex<Vec<Action>>>) {
		let done = Arc::new(Mutex::new(Vec::new()));
		let log = Arc::clone(&done);
		let state = State::new(Arc::new(move |action| log.lock().unwrap().push(action)));
		state.snapshot.set(snapshot);
		let view = state.clone();
		// Taller than a phone, so a test can reach every card without
		// scrolling.
		let tester = WidgetTester::new(move || Screen(view.clone()), 390.0, 3200.0).unwrap();
		(tester, state, done)
	}

	fn rows(location: u64) -> Vec<SourceRow> {
		Source::ALL
			.into_iter()
			.map(|source| {
				SourceRow {
					source,
					readings: if source == Source::Location {
						location
					} else {
						0
					},
					last: (source == Source::Location && location > 0).then(|| "14:02".into()),
					problem: None,
				}
			})
			.collect()
	}

	fn ready() -> Snapshot {
		Snapshot {
			version: 4,
			headline: "Collecting · 3 readings waiting".into(),
			link: Link::Ready,
			vault: Some("192.168.1.4:7717".into()),
			approve: None,
			storage: Storage::Open,
			collecting: true,
			waiting: 3,
			delivered: Some("Today 14:00".into()),
			upload_problem: None,
			sources: rows(12),
			notice: None,
			..Snapshot::default()
		}
	}

	#[test]
	fn an_unpaired_phone_asks_for_the_link_and_sends_it() {
		let (mut tester, _, done) = harness(Snapshot {
			headline: "Not connected to your vault".into(),
			collecting: true,
			sources: rows(0),
			..Snapshot::default()
		});
		tester
			.get_by_text("Measure your life. Keep it yours.")
			.unwrap();
		tester.tap(&Finder::test_id("get-started")).unwrap();
		tester.get_by_text("Connect to your vault").unwrap();

		// An empty field explains itself instead of asking the service.
		tester.tap(&Finder::test_id("connect")).unwrap();
		tester
			.get_by_text("Paste the link `quant link` prints first")
			.unwrap();
		assert!(done.lock().unwrap().is_empty());

		let link = "quant://link?addr=192.168.1.4:7717&fp=ab";
		tester.enter_text(&Finder::test_id("link"), link).unwrap();
		tester.tap(&Finder::test_id("connect")).unwrap();
		assert_eq!(
			*done.lock().unwrap(),
			[Action::Command(Command::Pair { link: link.into() })]
		);
	}

	#[test]
	fn the_welcome_screen_leads_to_pairing_and_back() {
		let (mut tester, _, done) = harness(Snapshot {
			headline: "Not connected to your vault".into(),
			collecting: true,
			sources: rows(0),
			..Snapshot::default()
		});
		tester.tap(&Finder::test_id("get-started")).unwrap();
		tester.get_by_text("STEP 1 OF 2").unwrap();

		tester.tap(&Finder::test_id("back")).unwrap();
		tester
			.get_by_text("Measure your life. Keep it yours.")
			.unwrap();
		assert!(tester.query_by_text("STEP 1 OF 2").unwrap().is_none());
		assert!(done.lock().unwrap().is_empty());
	}

	#[test]
	fn the_splash_covers_the_screen_until_it_is_cleared() {
		let (mut tester, state, _) = harness(ready());
		state.splash.set(true);
		tester.pump();
		tester
			.get_by_text("Your life, measured. Yours alone.")
			.unwrap();

		state.splash.set(false);
		tester.pump();
		assert!(
			tester
				.query_by_text("Your life, measured. Yours alone.")
				.unwrap()
				.is_none()
		);
	}

	#[test]
	fn a_waiting_phone_shows_the_code_and_the_command_that_approves_it() {
		let approve = "quant approve K7QD-M2XA --scope location:write --scope apps:write --scope \
		               device:write";
		let (mut tester, _, done) = harness(Snapshot {
			headline: "Waiting for approval · K7QD-M2XA".into(),
			link: Link::Pending {
				code: "K7QD-M2XA".into(),
			},
			vault: Some("192.168.1.4:7717".into()),
			approve: Some(approve.into()),
			sources: rows(0),
			..Snapshot::default()
		});
		tester.get_by_text("K7QD-M2XA").unwrap();
		tester.get_by_text(approve).unwrap();
		assert!(tester.query_by_text("Connect").unwrap().is_none());
		tester.tap(&Finder::test_id("retry")).unwrap();
		tester.tap(&Finder::test_id("forget")).unwrap();
		assert_eq!(
			*done.lock().unwrap(),
			[
				Action::Command(Command::Upload),
				Action::Command(Command::Forget)
			]
		);
	}

	#[test]
	fn a_paired_phone_shows_what_it_collected_and_what_is_waiting() {
		let (mut tester, state, done) = harness(ready());
		tester.get_by_text("Connected to your vault").unwrap();
		tester.get_by_text("12 readings · last 14:02").unwrap();
		tester
			.get_by_text("3 readings are waiting on this phone")
			.unwrap();
		tester.get_by_text("Last delivered Today 14:00").unwrap();
		tester.tap(&Finder::test_id("upload")).unwrap();
		tester.tap(&Finder::test_id("collecting")).unwrap();
		assert_eq!(
			*done.lock().unwrap(),
			[
				Action::Command(Command::Upload),
				Action::Command(Command::Collect { enabled: false })
			]
		);

		// A new snapshot rebuilds the cards it changes.
		state.snapshot.set(Snapshot {
			version: 5,
			headline: "Collecting · vault out of reach · 3 readings waiting".into(),
			link: Link::Unreachable {
				reason: "timed out".into(),
			},
			upload_problem: Some("The vault is out of reach".into()),
			notice: Some(Notice {
				text: "The vault did not answer: timed out".into(),
				error: true,
			}),
			..ready()
		});
		tester.pump();
		tester.get_by_text("Your vault is out of reach").unwrap();
		tester.get_by_text("The vault is out of reach").unwrap();
		tester
			.get_by_text("The vault did not answer: timed out")
			.unwrap();
		// Nothing can be delivered to a vault that is not answering.
		assert!(tester.query_by_text("Deliver now").unwrap().is_none());
	}

	#[test]
	fn each_permission_is_asked_for_on_its_own_and_disappears_once_allowed() {
		let (mut tester, state, done) = harness(ready());
		state.permissions.set(Permissions {
			location: Grant::Needed,
			always: Grant::Unknown,
			notifications: Grant::Granted,
			usage: Grant::Needed,
			battery: Grant::Unavailable,
			health: Grant::Unavailable,
			wearable: Grant::Unavailable,
			bluetooth: Grant::Unavailable,
		});
		state
			.collector
			.set(Some("Allow location to collect in the background".into()));
		tester.pump();
		tester
			.get_by_text("Allow location to collect in the background")
			.unwrap();
		assert!(
			tester
				.query_by_text("Allow notifications")
				.unwrap()
				.is_none()
		);
		// A phone with nothing to allow for a step does not list it.
		assert!(tester.query_by_text("Battery").unwrap().is_none());
		tester.tap(&Finder::test_id("allow-location")).unwrap();
		tester.tap(&Finder::test_id("allow-usage")).unwrap();
		assert_eq!(
			*done.lock().unwrap(),
			[Action::Allow(Step::Location), Action::Allow(Step::Usage)]
		);

		let mut allowed = state.permissions.get();
		allowed.set(Step::Location, Grant::Granted);
		state.permissions.set(allowed);
		tester.pump();
		assert!(tester.query_by_text("Allow location").unwrap().is_none());
		tester.get_by_text("Open Usage Access").unwrap();
	}

	#[test]
	fn wearables_card_pushes_pair_link_and_scans_ble_sensors() {
		let (mut tester, _, done) = harness(Snapshot {
			watch_connected: true,
			watch_name: Some("Galaxy Watch 7".into()),
			latest_heart_rate_bpm: Some(67),
			steps_today: Some(4_100),
			ble_devices: vec!["Polar H10".into()],
			..ready()
		});
		tester
			.get_by_text("Watch connected · Galaxy Watch 7")
			.unwrap();
		tester.get_by_text("Latest: 67 bpm · 4100 steps").unwrap();
		tester.get_by_text("Bluetooth sensors: Polar H10").unwrap();
		tester.tap(&Finder::test_id("push-watch-link")).unwrap();
		tester.tap(&Finder::test_id("scan-ble")).unwrap();
		assert_eq!(
			*done.lock().unwrap(),
			[Action::PushPairLinkToWatch, Action::ScanBleSensors]
		);
	}

	#[test]
	fn storage_that_cannot_be_opened_offers_to_start_over() {
		let (mut tester, _, done) = harness(Snapshot {
			headline: "This phone's storage can't be opened".into(),
			storage: Storage::Failed {
				reason: "file is not a database".into(),
			},
			..ready()
		});
		tester.tap(&Finder::test_id("reset-storage")).unwrap();
		assert_eq!(*done.lock().unwrap(), [Action::ResetStorage]);
	}

	/// A SHA-256 fingerprint as `quant link` prints it.
	const FINGERPRINT: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

	fn inbound(addr: &str) -> String {
		format!("quant://link?addr={addr}&fp={FINGERPRINT}&vault=v1")
	}

	#[test]
	fn an_inbound_link_names_its_vault_without_showing_the_url() {
		let link = inbound("192.168.1.4:7717");
		let invite = Invite::parse(&link).unwrap();
		assert_eq!(invite.link(), link.as_str());
		assert_eq!(invite.place(), "192.168.1.4:7717");
		assert!(!invite.through_relay());
	}

	#[test]
	fn a_relay_link_names_the_relay_and_a_direct_address_wins() {
		let rid = "abcdefghijklmnopqrstuvwxyz";
		let relay =
			format!("quant://link?relay=wss%3A%2F%2Frelay.example&rid={rid}&fp={FINGERPRINT}");
		let invite = Invite::parse(&relay).unwrap();
		assert_eq!(invite.place(), "relay.example");
		assert!(invite.through_relay());

		let both = format!(
			"quant://link?addr=192.168.1.4:7717&relay=wss%3A%2F%2Frelay.example&rid={rid}&\
			 fp={FINGERPRINT}"
		);
		let invite = Invite::parse(&both).unwrap();
		assert_eq!(invite.place(), "192.168.1.4:7717");
		assert!(!invite.through_relay());
	}

	#[test]
	fn malformed_and_unpinned_links_are_refused() {
		let malformed = [
			String::new(),
			"https://example.com/link".into(),
			"quant://link".into(),
			"quant://pair?addr=192.168.1.4:7717".into(),
			"quant://link?addr=192.168.1.4:7717".into(),
			"quant://link?addr=192.168.1.4:7717&fp=ab".into(),
			"quant://link?addr=192.168.1.4:7717&fp=zz".into(),
			format!("quant://link?relay=wss%3A%2F%2Frelay.example&fp={FINGERPRINT}"),
			format!("quant://link?addr=192.168.1.4%3A7717%00&fp={FINGERPRINT}"),
			format!(
				"quant://link?addr=192.168.1.4:7717&fp={FINGERPRINT}&pad={}",
				"a".repeat(Invite::MAX_BYTES)
			),
		];
		for malformed in malformed {
			assert!(Invite::parse(&malformed).is_none(), "{malformed}");
		}
	}

	#[test]
	fn an_incoming_link_is_reviewed_before_any_connection() {
		let link = inbound("192.168.1.4:7717");
		let (mut tester, state, done) = harness(Snapshot {
			headline: "Not connected to your vault".into(),
			collecting: true,
			sources: rows(0),
			..Snapshot::default()
		});
		state.invite.set(Some(Invite::parse(&link).unwrap()));
		tester.pump();

		tester.get_by_text("Connect to this vault?").unwrap();
		assert!(tester.query_by_text(&link).unwrap().is_none());
		assert!(done.lock().unwrap().is_empty());

		tester.tap(&Finder::test_id("invite-connect")).unwrap();
		assert!(state.invite.get().is_none());
		assert!(state.pairing.get());
		assert_eq!(
			*done.lock().unwrap(),
			[Action::Command(Command::Pair { link })]
		);
	}

	#[test]
	fn a_link_can_be_dismissed_without_sending_anything() {
		let link = inbound("192.168.1.4:7717");
		let (mut tester, state, done) = harness(Snapshot {
			headline: "Not connected to your vault".into(),
			collecting: true,
			sources: rows(0),
			..Snapshot::default()
		});
		state.invite.set(Some(Invite::parse(&link).unwrap()));
		tester.pump();

		tester.tap(&Finder::test_id("invite-dismiss")).unwrap();
		assert!(state.invite.get().is_none());
		assert!(done.lock().unwrap().is_empty());
		assert_eq!(state.snapshot.get().link, Link::Unpaired);
	}

	#[test]
	fn a_link_while_paired_warns_and_waits_for_connect() {
		let link = inbound("192.168.1.4:7717");
		let (mut tester, state, done) = harness(ready());
		state.invite.set(Some(Invite::parse(&link).unwrap()));
		tester.pump();

		tester.get_by_text("Connect to another vault?").unwrap();
		tester
			.get_by_text(
				"This phone is already connected. Connecting switches it to this vault; readings \
				 waiting on this phone stay.",
			)
			.unwrap();
		assert!(done.lock().unwrap().is_empty());
		assert_eq!(state.snapshot.get().link, Link::Ready);
	}

	#[test]
	fn one_link_at_a_time_is_shown() {
		let link = inbound("192.168.1.4:7717");
		let (mut tester, state, _) = harness(ready());
		let invite = Invite::parse(&link).unwrap();
		state.invite.set(Some(invite.clone()));
		state.invite.set(Some(invite));
		tester.pump();
		assert_eq!(tester.query_all(&Finder::test_id("invite")).len(), 1);
	}

	fn phone_viewport(snapshot: Snapshot) -> (WidgetTester, State, Arc<Mutex<Vec<Action>>>) {
		let done = Arc::new(Mutex::new(Vec::new()));
		let log = Arc::clone(&done);
		let state = State::new(Arc::new(move |action| log.lock().unwrap().push(action)));
		state.apply_snapshot(snapshot);
		let view = state.clone();
		let tester = WidgetTester::new(move || Screen(view.clone()), 390.0, 840.0).unwrap();
		(tester, state, done)
	}

	fn ready_with_companion(stats: StatsAccess, ask: StatsAccess) -> Snapshot {
		Snapshot {
			stats: quant_model::phone::StatsState {
				access: stats,
				approve: None,
				problem: None,
			},
			ask: quant_model::phone::StatsState {
				access: ask,
				approve: None,
				problem: None,
			},
			vault_generation: 1,
			session_nonce: "abc123def456".into(),
			..ready()
		}
	}

	#[test]
	fn three_segment_navigation_works_at_390x840_and_never_prompts_permissions() {
		let (mut tester, state, done) = phone_viewport(ready_with_companion(
			StatsAccess::NotRequested,
			StatsAccess::NotRequested,
		));

		// Recording-only user sees Phone · Vault · Ask at 390x840 and can
		// continue recording without enabling either companion capability.
		tester.get_by_text("Phone").unwrap();
		tester.get_by_text("Vault").unwrap();
		tester.get_by_text("Ask").unwrap();
		tester
			.get_by_text("Collecting · 3 readings waiting")
			.unwrap();

		// Switching to Vault and Ask never emits OS permission prompts.
		tester.tap(&Finder::test_id("tab-vault")).unwrap();
		tester.get_by_text("View stats on this phone").unwrap();
		tester
			.get_by_text("Counts, averages, and durations. Never raw records, text, or media.")
			.unwrap();
		assert!(
			done.lock()
				.unwrap()
				.iter()
				.all(|action| !matches!(action, Action::Allow(_)))
		);

		tester.tap(&Finder::test_id("tab-ask")).unwrap();
		tester.get_by_text("Ask your approved agents").unwrap();
		tester
			.get_by_text("Send questions to your approved agents. Their replies appear here.")
			.unwrap();
		assert!(
			done.lock()
				.unwrap()
				.iter()
				.all(|action| !matches!(action, Action::Allow(_)))
		);

		// Selecting only Ask sends one clear companion request for AskAgents.
		tester.tap(&Finder::test_id("companion-request")).unwrap();
		assert_eq!(
			*done.lock().unwrap(),
			[Action::Command(Command::RequestCompanion {
				capabilities: vec![CompanionCapability::AskAgents],
			})]
		);

		// Switching back to Phone keeps recording intact.
		tester.tap(&Finder::test_id("tab-phone")).unwrap();
		assert_eq!(state.segment.get_untracked(), Segment::Phone);
		tester
			.get_by_text("Collecting · 3 readings waiting")
			.unwrap();
	}

	#[test]
	fn first_run_leads_with_qr_and_link_with_paste_fallback() {
		let (mut tester, ..) = phone_viewport(Snapshot {
			headline: "Not connected to your vault".into(),
			collecting: true,
			sources: rows(0),
			..Snapshot::default()
		});
		tester.get_by_text("Connect from desktop whelmo").unwrap();
		tester.tap(&Finder::test_id("get-started")).unwrap();
		tester
			.get_by_text(
				"Scan the QR code in desktop whelmo with your phone's camera, or open a \
				 quant://link on this phone.",
			)
			.unwrap();
		tester
			.get_by_text("Paste the quant://link here if you copied it instead.")
			.unwrap();
	}

	#[test]
	#[allow(clippy::too_many_lines)]
	fn vault_browses_paged_and_custom_streams_shows_units_and_ignores_stale_replies() {
		use quant_model::phone::StatsChannel;
		use quant_model::phone::StatsDuration;
		use quant_model::phone::StatsKind;
		use quant_model::phone::StatsStream;
		use quant_model::phone::VaultStats;

		let (mut tester, state, done) = harness(ready_with_companion(
			StatsAccess::Ready,
			StatsAccess::Restricted,
		));
		state.apply_snapshot(ready_with_companion(
			StatsAccess::Ready,
			StatsAccess::Restricted,
		));
		tester.pump();

		// Opening Vault starts loading catalog page 0.
		tester.tap(&Finder::test_id("tab-vault")).unwrap();
		tester.get_by_text("Loading vault streams…").unwrap();
		let first_req = match done.lock().unwrap().pop() {
			Some(Action::LoadVaultCatalog {
				window: StatsWindow::Day,
				offset: 0,
				append: false,
				request_id,
			}) => request_id,
			other => panic!("expected initial catalog load, got {other:?}"),
		};

		// Page 1 arrives with heart rate + a custom stream, with more pages
		// remaining.
		state.apply_vault_catalog(
			first_req,
			false,
			StatsReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: None,
				summary: Some(VaultStats {
					window: StatsWindow::Day,
					span: "Past 24 hours".into(),
					from: "Yesterday 14:00".into(),
					to: "Today 14:00".into(),
					from_ms: 1,
					to_ms: 2,
					streams: vec![
						StatsStream {
							stream: "health.heart_rate".into(),
							label: "Heart rate".into(),
							family: "Health".into(),
							description: "Heart rate samples.".into(),
							kind: StatsKind::Series,
							count: 2,
							count_unit: "samples".into(),
							first: Some("Today 12:00".into()),
							last: Some("Today 13:00".into()),
							first_ms: Some(10),
							last_ms: Some(20),
							detail: StatsDetail::Bounded,
						},
						StatsStream {
							stream: "apps.focus".into(),
							label: "Focus".into(),
							family: "Apps".into(),
							description: "Foreground apps.".into(),
							kind: StatsKind::Event,
							count: 3,
							count_unit: "records".into(),
							first: Some("Today 10:00".into()),
							last: Some("Today 13:30".into()),
							first_ms: Some(5),
							last_ms: Some(25),
							detail: StatsDetail::Bounded,
						},
					],
					truncated: true,
					details_truncated: true,
					offset: 0,
					total_streams: 3,
					next_offset: Some(2),
					fetched: "Today 14:00".into(),
				}),
			},
		);
		tester.pump();
		tester
			.get_by_text("Range: Yesterday 14:00 – Today 14:00")
			.unwrap();
		tester.get_by_text("Heart rate").unwrap();
		tester.get_by_text("2 samples").unwrap();
		tester.get_by_text("Showing 2 of 3 streams").unwrap();

		// Load page 2 with a custom stream.
		tester.tap(&Finder::test_id("vault-load-more")).unwrap();
		let page2_req = match done.lock().unwrap().pop() {
			Some(Action::LoadVaultCatalog {
				offset: 2,
				append: true,
				request_id,
				..
			}) => request_id,
			other => panic!("expected page 2 load, got {other:?}"),
		};
		state.apply_vault_catalog(
			page2_req,
			true,
			StatsReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: None,
				summary: Some(VaultStats {
					window: StatsWindow::Day,
					span: "Past 24 hours".into(),
					from: "Yesterday 14:00".into(),
					to: "Today 14:00".into(),
					from_ms: 1,
					to_ms: 2,
					streams: vec![StatsStream {
						stream: "sensor.custom.ketones".into(),
						label: "Ketones".into(),
						family: "Sensors".into(),
						description: "Custom ketone sensor.".into(),
						kind: StatsKind::Series,
						count: 0,
						count_unit: "samples".into(),
						first: None,
						last: None,
						first_ms: None,
						last_ms: None,
						detail: StatsDetail::Numeric {
							channels: vec![],
							buckets: vec![],
							channels_truncated: false,
							buckets_truncated: false,
						},
					}],
					truncated: false,
					details_truncated: false,
					offset: 2,
					total_streams: 3,
					next_offset: None,
					fetched: "Today 14:00".into(),
				}),
			},
		);
		tester.pump();
		assert_eq!(state.vault_ui.get_untracked().streams.len(), 3);
		assert!(
			state
				.vault_ui
				.get_untracked()
				.streams
				.iter()
				.any(|s| s.stream == "sensor.custom.ketones")
		);

		// Open heart rate stream detail on demand and verify bpm values/units.
		tester
			.tap(&Finder::test_id("stream-health.heart_rate"))
			.unwrap();
		let hr_req = match done.lock().unwrap().pop() {
			Some(Action::LoadStreamDetail {
				stream,
				window: StatsWindow::Day,
				request_id,
				..
			}) if stream == "health.heart_rate" => request_id,
			other => panic!("expected heart_rate detail load, got {other:?}"),
		};
		state.apply_stream_detail(
			hr_req,
			false,
			false,
			StreamDetailReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: None,
				window: StatsWindow::Day,
				span: "Past 24 hours".into(),
				from: Some("Yesterday 14:00".into()),
				to: Some("Today 14:00".into()),
				from_ms: Some(1),
				to_ms: Some(2),
				fetched: Some("Today 14:00".into()),
				stream: Some(StatsStream {
					stream: "health.heart_rate".into(),
					label: "Heart rate".into(),
					family: "Health".into(),
					description: "Heart rate samples.".into(),
					kind: StatsKind::Series,
					count: 2,
					count_unit: "samples".into(),
					first: Some("Today 12:00".into()),
					last: Some("Today 13:00".into()),
					first_ms: Some(10),
					last_ms: Some(20),
					detail: StatsDetail::Numeric {
						channels: vec![StatsChannel {
							name: "bpm".into(),
							unit: "bpm".into(),
							samples: 2,
							min: Some(60.0),
							max: Some(84.0),
							mean: Some(72.0),
						}],
						buckets: vec![],
						channels_truncated: false,
						buckets_truncated: false,
					},
				}),
				channel_offset: 0,
				total_channels: 1,
				next_channel_offset: None,
				group_offset: 0,
				total_groups: 0,
				next_group_offset: None,
			},
		);
		tester.pump();
		tester
			.get_by_text("Mean 72 bpm · Min 60 bpm · Max 84 bpm")
			.unwrap();

		// Switch range to 7 days, then deliver a STALE Day detail reply: must
		// be ignored!
		tester.tap(&Finder::test_id("range-week")).unwrap();
		state.apply_stream_detail(
			hr_req,
			false,
			false,
			StreamDetailReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: None,
				window: StatsWindow::Day,
				span: "Past 24 hours".into(),
				from: Some("STALE_FROM".into()),
				to: Some("STALE_TO".into()),
				from_ms: Some(1),
				to_ms: Some(2),
				fetched: Some("STALE".into()),
				stream: Some(StatsStream {
					stream: "health.heart_rate".into(),
					label: "Heart rate".into(),
					family: "Health".into(),
					description: String::new(),
					kind: StatsKind::Series,
					count: 99,
					count_unit: "samples".into(),
					first: None,
					last: None,
					first_ms: None,
					last_ms: None,
					detail: StatsDetail::Durations {
						group_by: "app".into(),
						groups: vec![StatsDuration {
							group: Some("Stale".into()),
							count: 1,
							seconds: 60.0,
							duration: "1m".into(),
						}],
						truncated: false,
					},
				}),
				channel_offset: 0,
				total_channels: 0,
				next_channel_offset: None,
				group_offset: 0,
				total_groups: 0,
				next_group_offset: None,
			},
		);
		tester.pump();
		assert!(state.vault_ui.get_untracked().detail.is_none());

		// Losing Vault access clears session data immediately while recording
		// stays on.
		let mut revoked = ready_with_companion(StatsAccess::Revoked, StatsAccess::Revoked);
		revoked.vault_generation = 2;
		state.apply_snapshot(revoked);
		tester.pump();
		assert!(state.vault_ui.get_untracked().streams.is_empty());
		tester.get_by_text("Access ended").unwrap();
		assert!(state.snapshot.get_untracked().collecting);
	}

	#[test]
	#[allow(clippy::too_many_lines)]
	fn ask_ui_retains_draft_and_dedupe_across_retries_and_renders_real_cited_reply() {
		use quant_model::phone::CompanionAgentRow;
		use quant_model::phone::CompanionMessageRow;
		use quant_model::phone::CompanionReplyStatus;

		let (mut tester, state, done) =
			harness(ready_with_companion(StatsAccess::Ready, StatsAccess::Ready));

		tester.tap(&Finder::test_id("tab-ask")).unwrap();
		tester.get_by_text("Ask an agent").unwrap();
		tester
			.get_by_text(
				"A question waits until the chosen agent checks its whelmo inbox. Its saved reply \
				 appears here when it answers.",
			)
			.unwrap();

		let (agents_req, msgs_req) = {
			let mut log = done.lock().unwrap();
			let mut a = 0;
			let mut m = 0;
			for action in log.drain(..) {
				match action {
					Action::LoadAskAgents { request_id } => a = request_id,
					Action::LoadAskMessages { request_id, .. } => m = request_id,
					_ => {}
				}
			}
			(a, m)
		};
		assert!(agents_req > 0 && msgs_req > 0);

		state.apply_ask_agents(
			agents_req,
			CompanionAgentsReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: None,
				agents: vec![CompanionAgentRow {
					id: "agent-coach".into(),
					name: "Health Coach".into(),
					detail: Some("Claude Code · claude-opus".into()),
				}],
			},
		);
		state.apply_ask_messages(
			msgs_req,
			CompanionMessagesReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: None,
				messages: Vec::new(),
				fetched: Some("Today 14:00".into()),
			},
		);
		tester.pump();
		tester.get_by_text("To: Health Coach").unwrap();

		// Type a question, switch to Phone and back: recipient + draft survive!
		tester
			.enter_text(&Finder::test_id("ask-question"), "How was my heart rate?")
			.unwrap();
		tester.tap(&Finder::test_id("tab-phone")).unwrap();
		tester.tap(&Finder::test_id("tab-ask")).unwrap();
		assert_eq!(
			state.ask_ui.get_untracked().draft_question,
			"How was my heart rate?"
		);
		assert_eq!(
			state.ask_ui.get_untracked().recipient_id.as_deref(),
			Some("agent-coach")
		);

		// Send once; a duplicate tap while in-flight cannot create a second
		// request.
		tester.tap(&Finder::test_id("ask-send")).unwrap();
		tester.tap(&Finder::test_id("ask-send")).unwrap();
		let (first_req, first_dedupe) = {
			let mut log = done.lock().unwrap();
			let sends: Vec<_> = log
				.drain(..)
				.filter_map(|a| {
					match a {
						Action::SendAskMessage {
							to,
							question,
							dedupe,
							request_id,
						} => Some((to, question, dedupe, request_id)),
						_ => None,
					}
				})
				.collect();
			assert_eq!(sends.len(), 1, "duplicate tap must not send twice");
			assert_eq!(sends[0].0, "agent-coach");
			assert_eq!(sends[0].1, "How was my heart rate?");
			(sends[0].3, sends[0].2.clone())
		};

		// Simulate a transient network error: draft and dedupe are retained,
		// and retrying reuses the exact same dedupe key.
		state.apply_ask_send(
			first_req,
			CompanionMessageReply {
				access: StatsAccess::Unreachable {
					reason: "timed out".into(),
				},
				approve: None,
				problem: Some("The vault is out of reach".into()),
				message: None,
			},
		);
		tester.pump();
		tester.get_by_text("The vault is out of reach").unwrap();
		tester.get_by_text("Retry send").unwrap();

		tester.tap(&Finder::test_id("ask-send")).unwrap();
		let (retry_req, retry_dedupe) = match done.lock().unwrap().pop() {
			Some(Action::SendAskMessage {
				dedupe, request_id, ..
			}) => (request_id, dedupe),
			other => panic!("expected retry send, got {other:?}"),
		};
		assert_eq!(retry_dedupe, first_dedupe);

		// Vault accepts the message: shows WAITING FOR AGENT (distinct from
		// reply).
		state.apply_ask_send(
			retry_req,
			CompanionMessageReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: None,
				message: Some(CompanionMessageRow {
					id: "msg-1".into(),
					to_id: "agent-coach".into(),
					to_name: "Health Coach".into(),
					question: "How was my heart rate?".into(),
					submitted: "Today 14:01".into(),
					submitted_ms: 100,
					status: CompanionReplyStatus::Waiting,
					answer: None,
					answered: None,
					answered_ms: None,
					citations: Vec::new(),
				}),
			},
		);
		tester.pump();
		assert!(state.ask_ui.get_untracked().draft_question.is_empty());
		tester.get_by_text("WAITING FOR AGENT").unwrap();

		// Real agent replies with answer + citation.
		tester.tap(&Finder::test_id("msg-check-msg-1")).unwrap();
		let check_req = match done.lock().unwrap().pop() {
			Some(Action::CheckAskMessage { id, request_id }) if id == "msg-1" => request_id,
			other => panic!("expected check message, got {other:?}"),
		};
		state.apply_ask_message(
			check_req,
			CompanionMessageReply {
				access: StatsAccess::Ready,
				approve: None,
				problem: None,
				message: Some(CompanionMessageRow {
					id: "msg-1".into(),
					to_id: "agent-coach".into(),
					to_name: "Health Coach".into(),
					question: "How was my heart rate?".into(),
					submitted: "Today 14:01".into(),
					submitted_ms: 100,
					status: CompanionReplyStatus::Answered,
					answer: Some("Average was 72 bpm across 2 samples.".into()),
					answered: Some("Today 14:02".into()),
					answered_ms: Some(200),
					citations: vec!["rec-heart-1".into()],
				}),
			},
		);
		tester.pump();
		tester.get_by_text("REPLIED").unwrap();
		tester
			.get_by_text("Average was 72 bpm across 2 samples.")
			.unwrap();
		tester.get_by_text("1 citation").unwrap();
		tester.get_by_text("rec-heart-1").unwrap();

		// Follow-up preselects the same agent and gets a fresh dedupe key.
		tester.tap(&Finder::test_id("msg-followup-msg-1")).unwrap();
		state.set_ask_draft("What about sleep?");
		state.submit_ask_question();
		let followup_dedupe = match done.lock().unwrap().pop() {
			Some(Action::SendAskMessage { dedupe, .. }) => dedupe,
			other => panic!("expected follow-up send, got {other:?}"),
		};
		assert_ne!(followup_dedupe, first_dedupe);
	}

	#[test]
	fn companion_access_and_error_states_render_at_390x840() {
		let (mut tester, state, _) = phone_viewport(Snapshot {
			stats: quant_model::phone::StatsState {
				access: StatsAccess::Pending {
					code: "ABCD-1234".into(),
				},
				approve: Some("quant approve ABCD-1234 --scope '*:summary'".into()),
				problem: None,
			},
			ask: quant_model::phone::StatsState {
				access: StatsAccess::NotRequested,
				approve: None,
				problem: None,
			},
			..ready_with_companion(StatsAccess::NotRequested, StatsAccess::NotRequested)
		});

		tester.tap(&Finder::test_id("tab-vault")).unwrap();
		tester.get_by_text("ABCD-1234").unwrap();
		tester
			.get_by_text(
				"In desktop whelmo, open Agents → Waiting for approval and approve this code. \
				 Recording keeps working. Or run this in a terminal on your computer:",
			)
			.unwrap();
		tester
			.get_by_text("quant approve ABCD-1234 --scope '*:summary'")
			.unwrap();

		// Unreachable / offline state shows distinct offline treatment while
		// recording continues.
		state.apply_snapshot(ready_with_companion(
			StatsAccess::Unreachable {
				reason: "The vault is out of reach".into(),
			},
			StatsAccess::Unreachable {
				reason: "The vault is out of reach".into(),
			},
		));
		tester.pump();
		tester.get_by_text("Vault out of reach").unwrap();
		tester.get_by_text("The vault is out of reach").unwrap();

		// Restricted Ask on a stats-only grant explains stats-only clearly.
		state.apply_snapshot(ready_with_companion(
			StatsAccess::Ready,
			StatsAccess::Restricted,
		));
		tester.pump();
		tester.tap(&Finder::test_id("tab-ask")).unwrap();
		tester.get_by_text("Ask isn't on for this phone").unwrap();

		// Explicit capability change banner appears while existing access stays
		// live.
		let mut changing = ready_with_companion(StatsAccess::Ready, StatsAccess::Restricted);
		changing.companion_change = Some(quant_model::phone::CompanionChange {
			code: "ABCD-1234".into(),
			capabilities: vec![
				CompanionCapability::StatsSummary,
				CompanionCapability::AskAgents,
			],
			approve: "quant approve ABCD-1234 --scope '*:summary' --scope companion:write".into(),
		});
		state.apply_snapshot(changing);
		tester.pump();
		tester
			.get_by_text("Approve Stats + Ask on your computer")
			.unwrap();
		tester
			.get_by_text(
				"Your current access stays on until you approve this change for code ABCD-1234. \
				 Run this in a terminal on your computer, then tap I approved it:",
			)
			.unwrap();
		tester
			.get_by_text("quant approve ABCD-1234 --scope '*:summary' --scope companion:write")
			.unwrap();
	}

	#[test]
	#[allow(clippy::too_many_lines)]
	fn sample_vault_enters_from_welcome_shows_vault_and_ask_and_exits_to_actual_state() {
		let (mut tester, state, done) = harness(Snapshot {
			headline: "Not connected to your vault".into(),
			collecting: true,
			sources: rows(0),
			..Snapshot::default()
		});

		tester.get_by_text("Explore sample vault").unwrap();
		tester.tap(&Finder::test_id("open-sample-vault")).unwrap();
		assert!(state.in_sample_vault());

		// Clearly labelled fictional, read-only chrome and populated Vault.
		tester.get_by_text("SAMPLE DATA").unwrap();
		tester.get_by_text("SAMPLE VAULT · READ-ONLY").unwrap();
		tester
			.get_by_text("Fictional offline data. Nothing is paired or recorded.")
			.unwrap();
		tester.get_by_text("Exit sample").unwrap();
		tester
			.get_by_text("Range: Sample day 08:00 – Sample day 20:00")
			.unwrap();
		tester
			.get_by_text("4 streams · Fictional sample · read-only")
			.unwrap();
		tester.get_by_text("Heart rate").unwrap();
		tester.get_by_text("48 samples").unwrap();
		tester.get_by_text("Focus").unwrap();
		tester.get_by_text("Places").unwrap();
		tester.get_by_text("Battery").unwrap();

		// Paired, collector, permission, upload, and live controls stay absent.
		for forbidden in [
			"tab-phone",
			"tab-vault",
			"tab-ask",
			"collecting",
			"vault-refresh",
			"vault-manage-access",
			"allow-location",
			"upload",
			"forget",
			"push-watch-link",
			"scan-ble",
		] {
			assert!(
				tester.query_all(&Finder::test_id(forbidden)).is_empty(),
				"forbidden control {forbidden} rendered in Sample vault"
			);
		}
		assert!(tester.query_by_text("RECORDING").unwrap().is_none());
		assert!(
			tester
				.query_by_text("Connected to your vault")
				.unwrap()
				.is_none()
		);

		// Switching ranges and opening stream details works offline in memory.
		tester.tap(&Finder::test_id("range-week")).unwrap();
		tester
			.get_by_text("Range: Sample Mon 08:00 – Sample Sun 20:00")
			.unwrap();
		tester.get_by_text("336 samples").unwrap();

		tester
			.tap(&Finder::test_id("stream-health.heart_rate"))
			.unwrap();
		tester
			.get_by_text("Mean 66 bpm · Min 52 bpm · Max 124 bpm")
			.unwrap();
		tester.tap(&Finder::test_id("stream-back")).unwrap();

		tester.tap(&Finder::test_id("stream-apps.focus")).unwrap();
		tester.get_by_text("Time by app").unwrap();
		tester.get_by_text("Notes").unwrap();
		tester.get_by_text("11h 20m").unwrap();
		tester.tap(&Finder::test_id("stream-back")).unwrap();

		tester.tap(&Finder::test_id("stream-location.fix")).unwrap();
		tester.get_by_text("Discrete records").unwrap();
		tester
			.get_by_text(
				"Fictional sample counts (124 records). On a paired vault, individual record text \
				 stays in your vault.",
			)
			.unwrap();
		tester.tap(&Finder::test_id("stream-back")).unwrap();

		// Sample Ask shows prewritten fictional Q&A with no live send controls.
		tester.tap(&Finder::test_id("sample-tab-ask")).unwrap();
		tester.get_by_text("Sample Ask").unwrap();
		tester.get_by_text("Sample agents").unwrap();
		tester.get_by_text("Sample Health Coach").unwrap();
		tester.get_by_text("Sample Focus Analyst").unwrap();
		tester.get_by_text("Read-only sample").unwrap();
		assert_eq!(tester.query_all(&Finder::text("SAMPLE REPLY")).len(), 2);
		tester.get_by_text("2 citations").unwrap();
		tester.get_by_text("sample-rec-hr-01").unwrap();
		for forbidden in [
			"ask-question",
			"ask-send",
			"ask-refresh",
			"ask-manage-access",
			"msg-check-sample-msg-1",
			"msg-followup-sample-msg-1",
		] {
			assert!(
				tester.query_all(&Finder::test_id(forbidden)).is_empty(),
				"forbidden Ask control {forbidden} rendered in Sample vault"
			);
		}

		// Real state and action handler remained completely untouched.
		assert!(done.lock().unwrap().is_empty());
		assert_eq!(state.snapshot.get_untracked().link, Link::Unpaired);
		assert_eq!(state.segment.get_untracked(), Segment::Phone);
		assert!(!state.pairing.get_untracked());
		assert!(
			!state
				.vault_ui
				.with_untracked(vault::VaultUiState::has_session_state)
		);
		assert!(
			!state
				.ask_ui
				.with_untracked(ask::AskUiState::has_session_state)
		);

		// Exiting returns immediately to the actual Welcome state.
		tester.tap(&Finder::test_id("exit-sample-vault")).unwrap();
		assert!(!state.in_sample_vault());
		tester
			.get_by_text("Measure your life. Keep it yours.")
			.unwrap();
		assert!(tester.query_by_text("SAMPLE DATA").unwrap().is_none());
		assert!(tester.query_by_text("Sample Ask").unwrap().is_none());
		assert!(done.lock().unwrap().is_empty());

		// Re-entering starts fresh on Vault Past 24 hours.
		tester.tap(&Finder::test_id("open-sample-vault")).unwrap();
		tester
			.get_by_text("Range: Sample day 08:00 – Sample day 20:00")
			.unwrap();
		assert!(tester.query_by_text("Sample Ask").unwrap().is_none());
		assert!(done.lock().unwrap().is_empty());
	}

	#[test]
	#[allow(clippy::too_many_lines)]
	fn sample_vault_isolates_actions_storage_and_inbound_links() {
		let (mut tester, state, done) = harness(Snapshot {
			headline: "This phone's storage can't be opened".into(),
			storage: Storage::Failed {
				reason: "key mismatch".into(),
			},
			sources: rows(0),
			..Snapshot::default()
		});
		state.link.set("draft-link".into());
		state.permissions.set(Permissions {
			location: Grant::Needed,
			..Permissions::default()
		});
		tester.pump();
		tester.get_by_text("Start storage over").unwrap();

		tester.tap(&Finder::test_id("open-sample-vault")).unwrap();
		assert!(state.in_sample_vault());
		// Real storage reset card is hidden while inside Sample vault.
		assert!(
			tester
				.query_all(&Finder::test_id("reset-storage"))
				.is_empty()
		);

		// Programmatic real or sample-forbidden actions cannot leak out.
		let session = state.active_sample_state().unwrap();
		assert!(session.is_sample());
		assert!(!session.enter_sample_vault());
		session.select_segment(Segment::Phone);
		assert_eq!(session.segment.get_untracked(), Segment::Vault);
		session.set_ask_draft("ignored draft");
		session.submit_ask_question();
		session.reload_ask();
		session.refresh_ask_messages();
		session.load_more_ask_messages(100);
		session.check_ask_message("sample-msg-1".into());
		session.apply_snapshot(ready());
		assert_eq!(
			session.snapshot.get_untracked().vault.as_deref(),
			Some("Sample vault (offline)")
		);
		assert!(session.ask_ui.get_untracked().draft_question.is_empty());

		for blocked in [
			Action::Command(Command::Pair {
				link: inbound("192.168.1.4:7717"),
			}),
			Action::Command(Command::Forget),
			Action::Command(Command::Upload),
			Action::Command(Command::Collect { enabled: true }),
			Action::Command(Command::RequestCompanion {
				capabilities: vec![CompanionCapability::StatsSummary],
			}),
			Action::Allow(Step::Location),
			Action::ResetStorage,
			Action::PushPairLinkToWatch,
			Action::ScanBleSensors,
			Action::ToggleLiveWorkout,
			Action::LoadAskAgents { request_id: 99 },
			Action::LoadAskMessages {
				limit: 50,
				request_id: 99,
			},
			Action::SendAskMessage {
				to: "sample-health-coach".into(),
				question: "hi".into(),
				dedupe: "d1".into(),
				request_id: 99,
			},
			Action::CheckAskMessage {
				id: "sample-msg-1".into(),
				request_id: 99,
			},
		] {
			session.act(blocked.clone());
			state.act(blocked);
		}
		assert!(done.lock().unwrap().is_empty());

		// An unpaired snapshot update keeps Sample vault open while updating
		// actual underlying state for when the user exits.
		state.apply_snapshot(Snapshot {
			version: 2,
			headline: "Not connected to your vault".into(),
			storage: Storage::Failed {
				reason: "still mismatched".into(),
			},
			sources: rows(0),
			..Snapshot::default()
		});
		tester.pump();
		assert!(state.in_sample_vault());
		assert!(
			tester
				.query_all(&Finder::test_id("reset-storage"))
				.is_empty()
		);

		// Exiting restores the exact actual state, including storage card,
		// draft link, and permissions.
		tester.tap(&Finder::test_id("exit-sample-vault")).unwrap();
		assert!(!state.in_sample_vault());
		tester.get_by_text("Start storage over").unwrap();
		assert_eq!(state.link.get_untracked(), "draft-link");
		assert_eq!(state.permissions.get_untracked().location, Grant::Needed);
		assert!(done.lock().unwrap().is_empty());

		// A real inbound quant://link remains reviewable and Connect cleanly
		// exits Sample vault before pairing.
		let link = inbound("192.168.1.4:7717");
		tester.tap(&Finder::test_id("open-sample-vault")).unwrap();
		assert!(state.in_sample_vault());
		state.invite.set(Some(Invite::parse(&link).unwrap()));
		tester.pump();
		tester.get_by_text("Connect to this vault?").unwrap();
		tester.tap(&Finder::test_id("invite-dismiss")).unwrap();
		assert!(done.lock().unwrap().is_empty());

		state.invite.set(Some(Invite::parse(&link).unwrap()));
		tester.pump();
		tester.tap(&Finder::test_id("invite-connect")).unwrap();
		assert!(!state.in_sample_vault());
		assert!(state.pairing.get_untracked());
		assert_eq!(
			*done.lock().unwrap(),
			[Action::Command(Command::Pair { link })]
		);
	}

	#[test]
	fn sample_vault_is_blocked_when_paired_or_pairing_and_closes_on_pair() {
		// Paired startup never shows Sample vault and refuses entry.
		let (mut tester, state, done) = harness(ready());
		assert!(
			tester
				.query_all(&Finder::test_id("open-sample-vault"))
				.is_empty()
		);
		assert!(tester.query_by_text("SAMPLE DATA").unwrap().is_none());
		assert!(!state.enter_sample_vault());
		assert!(!state.in_sample_vault());

		for non_unpaired in [
			Link::Connecting,
			Link::Pending {
				code: "K7QD-M2XA".into(),
			},
			Link::Unreachable {
				reason: "offline".into(),
			},
			Link::Revoked,
			Link::Ready,
		] {
			state.apply_snapshot(Snapshot {
				link: non_unpaired,
				..ready()
			});
			assert!(!state.enter_sample_vault());
			assert!(!state.in_sample_vault());
		}

		// Pairing flow while unpaired also refuses Sample vault.
		state.apply_snapshot(Snapshot {
			link: Link::Unpaired,
			..Snapshot::default()
		});
		state.pairing.set(true);
		assert!(!state.enter_sample_vault());
		state.pairing.set(false);

		// Opening Sample vault then receiving a paired snapshot closes Sample
		// vault and restores real paired actions.
		assert!(state.enter_sample_vault());
		tester.pump();
		tester.get_by_text("SAMPLE DATA").unwrap();

		state.apply_snapshot(ready());
		tester.pump();
		assert!(!state.in_sample_vault());
		assert!(tester.query_by_text("SAMPLE DATA").unwrap().is_none());
		tester.get_by_text("Connected to your vault").unwrap();
		tester.tap(&Finder::test_id("upload")).unwrap();
		assert_eq!(*done.lock().unwrap(), [Action::Command(Command::Upload)]);
	}

	#[test]
	fn sample_vault_navigates_cleanly_at_390x840() {
		let (mut tester, state, done) = phone_viewport(Snapshot {
			headline: "Not connected to your vault".into(),
			collecting: true,
			sources: rows(0),
			..Snapshot::default()
		});
		tester.tap(&Finder::test_id("open-sample-vault")).unwrap();
		tester.get_by_text("SAMPLE DATA").unwrap();
		tester.get_by_text("Heart rate").unwrap();
		tester.tap(&Finder::test_id("sample-tab-ask")).unwrap();
		tester.get_by_text("Sample Ask").unwrap();
		tester.tap(&Finder::test_id("exit-sample-vault")).unwrap();
		assert!(!state.in_sample_vault());
		tester
			.get_by_text("Measure your life. Keep it yours.")
			.unwrap();
		assert!(done.lock().unwrap().is_empty());
	}
}
