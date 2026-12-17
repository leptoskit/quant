//! The "Open Quant" window.
//!
//! The service sends a [`Snapshot`] whenever anything changes. Each section
//! below is a region keyed on the part of the snapshot it shows, so a
//! refresh rebuilds only what changed and the passphrase and rename fields
//! keep their text.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use leptoskit::native::reactive::For;
use leptoskit::native::reactive::Show;
use leptoskit::prelude::Button;
use leptoskit::prelude::Color;
use leptoskit::prelude::Dimension;
use leptoskit::prelude::Element;
use leptoskit::prelude::EventOutcome;
use leptoskit::prelude::Get;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::NativeEvent;
use leptoskit::prelude::NativeEventSlot;
#[cfg(not(feature = "ui-preview"))]
use leptoskit::prelude::PasswordInput;
use leptoskit::prelude::PathData;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::ScrollView;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::TextInput;
use leptoskit::prelude::Vector;
use leptoskit::prelude::VectorPath;
use leptoskit::prelude::View;
use leptoskit::prelude::ViewBox;
use leptoskit::prelude::With;
use leptoskit::prelude::WithUntracked;
use leptoskit::prelude::component;
use quant_model::AuditRow;
use quant_model::Command;
use quant_model::GrantRow;
use quant_model::Link;
use quant_model::Moment;
use quant_model::Notice;
use quant_model::OwnerDeviceRow;
use quant_model::PendingClient;
use quant_model::PhoneLink;
use quant_model::PhoneQr;
use quant_model::QuestionRow;
use quant_model::Reply;
use quant_model::ReplyData;
use quant_model::ScopeChoice;
use quant_model::Snapshot;

mod calls;
mod capture;
pub use calls::CallPanel;
pub use calls::finish as finish_calls;
mod history;
mod kit;
mod now;

pub use capture::CapturePanel;
pub use capture::finish as finish_capture;
pub use history::HistoryPanel;
pub use history::finish as finish_history;
use leptoskit::native::Role;

use crate::theme;
use crate::theme::Icon;

/// The window's sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
	/// What is recording, and clipping the last minutes back.
	Status,
	/// What this Mac captures, and what it never does.
	Capture,
	/// Everything captured, to find and delete.
	History,
	/// Review call notes and transcripts.
	Calls,
	/// Saved clips: moments and calls.
	Moments,
	/// Pending pairings and live grants.
	Agents,
	/// Owner devices: Touch ID and enrolled phones.
	Devices,
	/// What agents asked and answered.
	Questions,
	/// The audit log.
	Audit,
}

impl Tab {
	fn label(self) -> &'static str {
		match self {
			Tab::Status => "Now",
			Tab::Capture => "Capture",
			Tab::Calls => "Calls",
			Tab::History => "History",
			Tab::Moments => "Clips",
			Tab::Agents => "Agents",
			Tab::Devices => "Devices",
			Tab::Questions => "Questions",
			Tab::Audit => "Audit",
		}
	}
}

/// The owner's choices for one pending client, before approving it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Approval {
	client: String,
	choice: ScopeChoice,
	lookback: usize,
	deny_classes: Vec<String>,
	/// The owner ticked that the client shows the same pairing code.
	matched: bool,
}

/// Sends a command to the service.
pub type Send = Arc<dyn Fn(Command) + std::marker::Send + Sync>;

/// Whether this Mac can set up Touch ID, as `device-keys` reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TouchIdAvailability {
	/// Whether there is a Secure Enclave with enrolled biometrics.
	pub available: bool,
	/// Why not, for the window to show.
	pub reason: Option<String>,
}

/// What the window shows for pairing a phone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PhonePanel {
	/// Nothing asked for yet.
	#[default]
	Closed,
	/// Waiting for the service to make the link.
	Loading,
	/// The link and the QR code drawn from it.
	Ready(PhoneLink),
	/// Why there is no link, and the next step.
	Unavailable(String),
}

/// The window's state.
#[derive(Clone)]
pub struct State {
	/// The service's latest snapshot.
	pub snapshot: RwSignal<Snapshot>,
	/// The open section.
	pub tab: RwSignal<Tab>,
	/// The passphrase being typed. Cleared once it is sent.
	pub passphrase: RwSignal<String>,
	/// The moment being renamed.
	pub renaming: RwSignal<Option<String>>,
	/// The title being typed for it.
	pub title: RwSignal<String>,
	/// Choices for pending clients.
	pub approvals: RwSignal<Vec<Approval>>,
	/// Why the last command failed.
	pub problem: RwSignal<Option<String>>,
	/// This Mac's Touch ID hardware and enrollment.
	pub touch_id: RwSignal<TouchIdAvailability>,
	/// The phone-pairing card.
	pub phone: RwSignal<PhonePanel>,
	/// Recent calls or one open transcript.
	pub calls: RwSignal<CallPanel>,
	call_view: calls::Review,
	/// The History tab.
	pub history: RwSignal<HistoryPanel>,
	/// The Capture tab.
	pub capture: RwSignal<CapturePanel>,
	/// Whether the owner asked to unlock from the sidebar.
	pub unlocking: RwSignal<bool>,
	/// The service notice the owner closed, while it is still the one showing.
	dismissed: RwSignal<Option<Notice>>,
	/// The grant or device whose "Remove access" is waiting to be confirmed.
	pub confirming: RwSignal<Option<String>>,
	phone_generation: Arc<AtomicU64>,
	send: Send,
}

impl State {
	/// State that sends commands through `send`.
	pub fn new(send: Send) -> Self {
		Self {
			snapshot: RwSignal::new(Snapshot::default()),
			tab: RwSignal::new(Tab::Status),
			passphrase: RwSignal::new(String::new()),
			renaming: RwSignal::new(None),
			title: RwSignal::new(String::new()),
			approvals: RwSignal::new(Vec::new()),
			problem: RwSignal::new(None),
			touch_id: RwSignal::new(TouchIdAvailability::default()),
			phone: RwSignal::new(PhonePanel::Closed),
			calls: RwSignal::new(CallPanel::default()),
			call_view: calls::Review::new(),
			history: RwSignal::new(HistoryPanel::default()),
			capture: RwSignal::new(CapturePanel::default()),
			unlocking: RwSignal::new(false),
			dismissed: RwSignal::new(None),
			confirming: RwSignal::new(None),
			phone_generation: Arc::new(AtomicU64::new(0)),
			send,
		}
	}

	/// Share the phone-link request counter with the guest bridge callback.
	pub fn set_phone_generation(&mut self, generation: Arc<AtomicU64>) {
		self.phone_generation = generation;
	}

	/// The current phone-link request generation.
	pub fn phone_generation(&self) -> u64 {
		self.phone_generation.load(Ordering::SeqCst)
	}

	fn send(&self, command: Command) {
		// Sending a command is not news on its own: the notice the owner
		// closed stays closed until the service replies with something else.
		self.problem.set(None);
		(self.send)(command);
	}

	/// Show the service's latest snapshot.
	///
	/// The owner closed the notice they saw. The same words in a later
	/// refresh are not news, unless the notice now reads differently or the
	/// service confirms a newly saved clip; a notice that cleared or changed
	/// has replaced it, so if those words come back they are a new notice.
	pub fn apply_snapshot(&self, snapshot: Snapshot) {
		let dismissed = self.dismissed;
		// Saving another minute repeats the same confirmation. A leading
		// clip whose id was not in the list before is the fresh one; the
		// titles and times it shows are no help, since two minutes saved at
		// the same moment read alike.
		let fresh_clip = snapshot.moments.first().is_some_and(|latest| {
			!self
				.snapshot
				.with_untracked(|shown| shown.moments.iter().any(|moment| moment.id == latest.id))
		});
		let unchanged = snapshot.notice.as_ref().is_some_and(|notice| {
			dismissed.with_untracked(|closed| {
				closed
					.as_ref()
					.is_some_and(|closed| closed == notice && (notice.error || !fresh_clip))
			})
		});
		if !unchanged {
			dismissed.set(None);
		}
		if snapshot.owner.is_none() {
			calls::clear(self);
		}
		self.snapshot.set(snapshot);
	}

	/// The owner closed the banner showing `closed`.
	///
	/// A failed command is forgotten, so its next report is news again.
	/// When the service's own notice uses the same words, closing it at the
	/// same time keeps it from taking the failure's place; an unrelated
	/// notice the owner closed earlier stays closed.
	fn dismiss(&self, closed: Notice, from_failure: bool) {
		if from_failure {
			let matching = self.snapshot.with_untracked(|snapshot| {
				snapshot
					.notice
					.as_ref()
					.filter(|notice| notice.text == closed.text)
					.cloned()
			});
			if let Some(matching) = matching {
				self.dismissed.set(Some(matching));
			}
			self.problem.set(None);
		} else {
			self.dismissed.set(Some(closed));
		}
	}

	/// Leave the sidebar's unlock prompt: back to the page that was open,
	/// with nothing typed left behind.
	fn cancel_unlock(&self) {
		self.unlocking.set(false);
		self.passphrase.set(String::new());
	}

	fn approval(&self, client: &PendingClient) -> Approval {
		self.approvals
			.with_untracked(|list| list.iter().find(|a| a.client == client.id).cloned())
			.unwrap_or_else(|| {
				Approval {
					client: client.id.clone(),
					choice: ScopeChoice::new(&client.requested),
					lookback: quant_model::DEFAULT_LOOKBACK,
					deny_classes: Vec::new(),
					matched: false,
				}
			})
	}

	fn set_approval(&self, approval: Approval) {
		let mut approvals = self.approvals.get_untracked();
		approvals.retain(|a| a.client != approval.client);
		approvals.push(approval);
		self.approvals.set(approvals);
	}
}

// Quant is always night: the same palette as the phone, the icon and the
// launch screen. The window sets the dark appearance, so system controls
// draw dark too. The tokens and shared controls live in [`kit`].

use kit::BODY;
use kit::CARD;
use kit::CARD_TITLE;
use kit::DANGER;
use kit::EYEBROW;
use kit::FIELD;
use kit::FIELD_GROW;
use kit::HERO;
use kit::INPUT;
use kit::LABEL;
use kit::LIST;
use kit::LIST_FIRST;
use kit::LIST_ROW;
use kit::META;
use kit::MUTED;
use kit::PRIMARY;
use kit::PRIMARY_OFF;
use kit::QUIET;
use kit::QUIET_DANGER;
use kit::ROW_TITLE;
use kit::SECONDARY;
use kit::SEGMENTS;
use kit::Tone;

/// The steps under the pairing QR code.
const PHONE_SCAN: &str = "Open the camera on your phone and point it at this code.";
const PHONE_FALLBACK: &str = "If the camera can't open quant:// links, select the link below and \
                              copy it into the whelmo app on your phone.";
const PHONE_APPROVE: &str =
	"When the phone appears under Agents, check its pairing code matches, then approve it.";

/// The whole window: the sidebar, and the open page beside it.
#[component]
pub fn Screen(state: State) -> Element {
	View()
		.class("flex-1 flex-row bg-[#0E0C24]")
		.child(sidebar(&state))
		.child(
			View()
				.class("flex-1 min-w-0 min-h-0")
				.child(
					View()
						.class("w-full max-w-[820px] self-center")
						.child(notice(&state)),
				)
				.child(
					ScrollView().class("flex-1 min-h-0").child(
						View()
							.class(
								"w-full max-w-[820px] self-center gap-5 px-7 pt-6 pb-10 \
								 max-md:px-5",
							)
							.child(body(&state)),
					),
				),
		)
}

/// The sidebar: the mark, what Quant is doing, the pages, and the lock.
/// Below 768 points wide it narrows to icons.
fn sidebar(state: &State) -> Element {
	View()
		.class(
			"w-[200px] max-md:w-[68px] min-h-0 gap-5 px-3 pt-5 pb-4 border-r border-[#221E4F] \
			 bg-[#0B0A1F]",
		)
		.child(brand(state))
		.child(ScrollView().class("flex-1 min-h-0").child(nav(state)))
		.child(owner_box(state))
}

fn brand(state: &State) -> Element {
	let snapshot = state.snapshot;
	let live = move || snapshot.with(activity);
	let mut lettering =
		theme::wordmark_after_mark("w-[83px] h-[21px] max-md:hidden").aria_hidden(true);
	lettering.props.accessibility_label = None;
	let view = View()
		.class("shrink-0 gap-4")
		.child(
			View()
				.class("flex-row items-center px-1.5 max-md:justify-center max-md:px-0")
				.child(theme::logo("w-8 h-8"))
				.child(lettering),
		)
		.child(For(
			move || vec![live()],
			|pill| *pill,
			move |(label, live)| state_card(snapshot, label, live),
		));
	#[cfg(feature = "ui-preview")]
	let view = view
		.child(Text("PREVIEW · SAMPLE DATA").class(
			"px-1.5 text-[10px] leading-4 font-semibold tracking-wider text-[#FFC46B] \
			 max-md:hidden",
		))
		.child(
			View()
				.class(
					"md:hidden self-center w-[42px] items-center justify-center py-0.5 \
					 rounded-full border border-[#6B5320] bg-[#3D2E14]",
				)
				.accessibility_label("Preview · sample data")
				.child(
					Text("Demo")
						.class("text-[10px] leading-3 font-bold text-[#FFC46B]")
						.aria_hidden(true),
				),
		);
	view
}

/// What Quant is doing right now. Only a ready, unpaused app with a running
/// source records; a paused app says so, and one with every source stopped is
/// not recording even though its vault is open.
fn activity(snapshot: &Snapshot) -> (&'static str, bool) {
	match &snapshot.link {
		Link::Ready if snapshot.paused => ("Paused", false),
		Link::Ready if !snapshot.sources.iter().any(|source| source.running) => {
			("Not recording", false)
		}
		Link::Ready => ("Recording", true),
		Link::Starting => ("Connecting", false),
		Link::Pending { .. } => ("Waiting", false),
		Link::Unreachable { .. } => ("Offline", false),
		Link::Revoked => ("Revoked", false),
	}
}

/// What Quant is doing right now: a dot, a word, and the service's line.
fn state_card(snapshot: RwSignal<Snapshot>, label: &'static str, live: bool) -> Element {
	let frame = "gap-1 px-3 py-2.5 rounded-xl border border-[#2A2560] bg-[#120F2E] \
	             max-md:items-center max-md:px-0";
	// One word for the icon-sized sidebar, where the full label has no room.
	// The card keeps the full word as its accessible label.
	let compact = match label {
		"Recording" => "Rec",
		"Paused" => "Paused",
		"Connecting" => "Conn",
		"Waiting" => "Wait",
		"Revoked" => "Revoked",
		_ => "Off",
	};
	let (dot, ink, short) = if live {
		(
			"w-2.5 h-2.5 rounded-full bg-[#FF7A59] animate-pulse",
			"text-[13px] font-semibold text-[#F4F1FF] max-md:hidden",
			"md:hidden text-[10px] leading-3 font-semibold text-[#F4F1FF]",
		)
	} else {
		(
			"w-2.5 h-2.5 rounded-full border border-[#8E86D8]",
			"text-[13px] font-semibold text-[#E4E0FA] max-md:hidden",
			"md:hidden text-[10px] leading-3 font-semibold text-[#E4E0FA]",
		)
	};
	View()
		.class(frame)
		.accessibility_label(label)
		.child(
			View()
				.class("flex-row items-center gap-2 max-md:flex-col max-md:gap-0.5")
				.child(View().class(dot))
				.child(Text(label).class(ink).test_id("state"))
				.child(Text(compact).class(short).aria_hidden(true)),
		)
		.child(
			Text(move || snapshot.with(|s| detail(label, &s.headline)))
				.class("text-xs leading-snug text-[#B4AEE0] max-md:hidden")
				.test_id("headline"),
		)
}

/// The words the service puts at the front of its status line.
const ACTIVITY_WORDS: [&str; 8] = [
	"Recording",
	"Capture paused",
	"Paused",
	"Not recording",
	"Connecting",
	"Waiting",
	"Offline",
	"Revoked",
];

/// The service's line under the state's own word, without saying the word
/// twice: "Recording · 4 sources" under "Recording" reads "4 sources". The
/// service may name the activity its own way, so a leading status word is
/// dropped too: "Capture paused · take your time" reads "take your time".
fn detail(label: &str, headline: &str) -> String {
	if let Some(rest) = headline.strip_prefix(label) {
		return rest.trim_start_matches(" · ").to_owned();
	}
	for word in ACTIVITY_WORDS {
		if let Some(rest) = headline
			.strip_prefix(word)
			.and_then(|rest| rest.strip_prefix(" · "))
		{
			return rest.to_owned();
		}
	}
	headline.to_owned()
}

/// What a page is, for the sidebar.
fn tab_icon(tab: Tab) -> Icon {
	match tab {
		Tab::Status => Icon::Pulse,
		Tab::Moments => Icon::Clip,
		Tab::Calls => Icon::Call,
		Tab::History => Icon::Clock,
		Tab::Capture => Icon::Mic,
		Tab::Devices => Icon::Screen,
		Tab::Agents => Icon::Key,
		Tab::Questions => Icon::Chat,
		Tab::Audit => Icon::Shield,
	}
}

fn nav(state: &State) -> Element {
	let tab = state.tab;
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || {
			let waiting = snapshot.with(|s| s.owner.as_ref().map_or(0, |o| o.pending.len()));
			vec![(tab.get(), waiting)]
		},
		Clone::clone,
		move |(open, waiting)| {
			let group = |label: &'static str, tabs: &[Tab]| {
				let mut view = View().class("gap-0.5");
				if !label.is_empty() {
					view = view
						.child(Text(label).class(
							"px-2.5 pb-1 text-xs font-semibold tracking-wider text-[#9A93D0] \
							 max-md:hidden",
						))
						.child(View().class("md:hidden h-px mx-3 mb-2 bg-[#2A2560]"));
				}
				view.children(tabs.iter().map(|each| {
					nav_item(
						&state,
						tab,
						*each,
						*each == open,
						(*each == Tab::Agents).then_some(waiting),
					)
				}))
			};
			View()
				.class("gap-4")
				.role(Role::Navigation)
				.child(group(
					"",
					&[Tab::Status, Tab::Calls, Tab::Moments, Tab::History],
				))
				.child(group("SET UP", &[Tab::Capture, Tab::Devices]))
				.child(group("SHARING", &[Tab::Agents, Tab::Questions, Tab::Audit]))
		},
	)
}

fn nav_item(
	state: &State,
	tab: RwSignal<Tab>,
	each: Tab,
	open: bool,
	waiting: Option<usize>,
) -> Element {
	let waiting = waiting.filter(|count| *count > 0);
	let label = match waiting {
		Some(count) => format!("{}, {count} waiting", each.label()),
		None => each.label().to_owned(),
	};
	let state = state.clone();
	let mut item = Pressable(label)
		.class(if open {
			"relative flex-row items-center gap-2.5 h-9 px-2.5 rounded-lg bg-[#241F55] \
			 max-md:justify-center"
		} else {
			"relative flex-row items-center gap-2.5 h-9 px-2.5 rounded-lg bg-transparent \
			 hover:bg-[#17143A] active:bg-[#17143A] max-md:justify-center"
		})
		.test_id(format!("tab-{}", each.label()))
		.on_press(move || {
			// Going to a page answers the sidebar's unlock prompt: nothing
			// typed is kept, and a later re-lock will not reopen it.
			state.cancel_unlock();
			if each != Tab::Calls {
				calls::clear(&state);
			}
			tab.set(each);
		})
		.child(theme::icon(
			tab_icon(each),
			if open {
				"w-[18px] h-[18px] text-[#F4F1FF]"
			} else {
				"w-[18px] h-[18px] text-[#9A93D0]"
			},
		))
		.child(Text(each.label()).class(if open {
			"flex-1 text-sm font-semibold text-[#F4F1FF] max-md:hidden"
		} else {
			"flex-1 text-sm font-medium text-[#B4AEE0] max-md:hidden"
		}));
	if open {
		item = item.aria_current(leptoskit::native::Current::Page);
	}
	if let Some(count) = waiting {
		item = item
			.child(
				View()
					.class(
						"min-w-[20px] h-5 px-1.5 items-center justify-center rounded-full \
						 bg-[#5B4BD6] max-md:hidden",
					)
					.child(Text(count.to_string()).class("text-xs font-bold text-white")),
			)
			.child(View().class(
				"md:hidden absolute top-0.5 right-0.5 w-2.5 h-2.5 rounded-full border \
				 border-[#0B0A1F] bg-[#8B7CFF]",
			));
	}
	item
}

/// What just happened, or why the last command failed, over the page.
fn notice(state: &State) -> Element {
	let snapshot = state.snapshot;
	let problem = state.problem;
	let dismissed = state.dismissed;
	let message = move || {
		let err = problem.with(Clone::clone);
		snapshot.with(|snapshot| {
			// A command failure is new information even when it repeats words
			// the owner closed; only the service's own notice stays closed.
			let (notice, from_failure) = match (err, snapshot.notice.as_ref()) {
				(Some(text), _) => (Notice { text, error: true }, true),
				(None, Some(notice)) => (notice.clone(), false),
				(None, None) => return None,
			};
			if notice.text.is_empty() || notice.text == snapshot.headline {
				return None;
			}
			if !from_failure && dismissed.with(|closed| closed.as_ref() == Some(&notice)) {
				return None;
			}
			Some((notice, from_failure))
		})
	};
	let state = state.clone();
	For(
		move || message().into_iter().collect::<Vec<_>>(),
		Clone::clone,
		move |(notice, from_failure)| {
			let close = state.clone();
			let text = notice.text.clone();
			notice_banner(&text, notice.error, move || {
				close.dismiss(notice.clone(), from_failure);
			})
		},
	)
}

fn notice_banner(
	text: &str,
	failed: bool,
	dismiss: impl Fn() + std::marker::Send + Sync + 'static,
) -> Element {
	let locked = text.starts_with("Locked");
	let (frame, ink, icon) = if failed {
		(
			"flex-row items-center gap-3 mx-7 mt-5 pl-4 pr-1.5 py-1.5 rounded-xl border \
			 border-[#7A2E45] bg-[#3D1626] max-md:mx-5",
			"flex-1 text-sm font-medium text-[#FF8FA3]",
			theme::icon(Icon::Bell, "w-[18px] h-[18px] text-[#FF8FA3]"),
		)
	} else {
		(
			"flex-row items-center gap-3 mx-7 mt-5 pl-4 pr-1.5 py-1.5 rounded-xl border \
			 border-[#3A3380] bg-[#1A1742] max-md:mx-5",
			"flex-1 text-sm font-medium text-[#F4F1FF]",
			if locked {
				theme::icon(Icon::Lock, "w-[18px] h-[18px] text-[#B7AEFF]")
			} else {
				theme::icon(Icon::Check, "w-[18px] h-[18px] text-[#5BE0B3]")
			},
		)
	};
	// The role belongs to the words, not the row. AppKit gives an `Alert` or
	// `Status` element no accessibility children, so a role on the row would
	// take the Dismiss button with it.
	View()
		.class(frame)
		.test_id("notice-banner")
		.child(icon)
		.child(
			Text(text.to_owned())
				.class(ink)
				.test_id("notice")
				.role(if failed { Role::Alert } else { Role::Status }),
		)
		.child(
			Pressable("Dismiss")
				.class(
					"w-8 h-8 items-center justify-center rounded-full bg-[#2A2466] \
					 hover:bg-[#3A3380]",
				)
				.test_id("notice-dismiss")
				.on_press(dismiss)
				.child(theme::icon(Icon::Close, "w-4 h-4 text-[#B4AEE0]")),
		)
}

/// Whether a page needs the vault unlocked to show anything.
fn needs_owner(tab: Tab) -> bool {
	!matches!(tab, Tab::Status | Tab::Moments | Tab::Devices)
}

fn body(state: &State) -> Element {
	let tab = state.tab;
	let snapshot = state.snapshot;
	let unlocking = state.unlocking;
	// The sidebar's Unlock opens the lock page over a page that needs no
	// unlock; a page that does shows it already.
	let asking =
		move || unlocking.get() && !needs_owner(tab.get()) && snapshot.with(|s| s.owner.is_none());
	let calls = state.clone();
	let (ask, cancel, status, capture, history, moments, agents, devices, questions, audit) = (
		state.clone(),
		state.clone(),
		state.clone(),
		state.clone(),
		state.clone(),
		state.clone(),
		state.clone(),
		state.clone(),
		state.clone(),
		state.clone(),
	);
	View()
		.class("gap-0")
		.child(Show(asking, move || {
			View()
				.class("gap-5")
				.child(lock_card(
					&ask,
					"Unlock to approve agents, see your history and change capture controls.",
				))
				.child(
					View().class("flex-row justify-center").child(
						Button("Cancel")
							.class(SECONDARY)
							.test_id("unlock-cancel")
							.on_press({
								let cancel = cancel.clone();
								move || cancel.cancel_unlock()
							}),
					),
				)
		}))
		.child(Show(
			move || !asking() && tab.get() == Tab::Status,
			move || now::tab(&status),
		))
		.child(Show(
			move || tab.get() == Tab::Capture,
			move || capture::tab(&capture),
		))
		.child(Show(
			move || tab.get() == Tab::Calls,
			move || calls::tab(&calls),
		))
		.child(Show(
			move || tab.get() == Tab::History,
			move || history::tab(&history),
		))
		.child(Show(
			move || !asking() && tab.get() == Tab::Moments,
			move || moments_tab(&moments),
		))
		.child(Show(
			move || tab.get() == Tab::Agents,
			move || agents_tab(&agents),
		))
		.child(Show(
			move || !asking() && tab.get() == Tab::Devices,
			move || devices_tab(&devices),
		))
		.child(Show(
			move || tab.get() == Tab::Questions,
			move || questions_tab(&questions),
		))
		.child(Show(
			move || tab.get() == Tab::Audit,
			move || audit_tab(&audit),
		))
}

fn link_card(link: &Link, daemon: Option<&str>) -> Element {
	let (title, detail) = match link {
		Link::Starting => ("Connecting to whelmo…".to_owned(), String::new()),
		Link::Unreachable { reason } => {
			(
				"whelmo isn't running".to_owned(),
				format!("Start it with `quant service install` or `quant daemon`. ({reason})"),
			)
		}
		Link::Pending { code } => {
			(
				format!("Waiting for approval · {code}"),
				format!(
					"Run `quant approve {code}` in a terminal, or unlock and approve “whelmo \
					 desktop” under Agents."
				),
			)
		}
		Link::Revoked => {
			(
				"Access revoked".to_owned(),
				"The owner revoked this app. Delete desktop.identity.json from whelmo's clients \
				 folder to pair it again."
					.to_owned(),
			)
		}
		Link::Ready => {
			(
				daemon.map_or_else(
					|| "Connected".to_owned(),
					|v| format!("Your private vault · {v}"),
				),
				"Your vault stays on this computer. Only the agents you approve can read it."
					.to_owned(),
			)
		}
	};
	View()
		.class(HERO)
		.child(theme::tile_warn(Icon::Sync))
		.child(Text(title).class(CARD_TITLE).test_id("link"))
		.children((!detail.is_empty()).then(|| Text(detail).class(MUTED)))
}

fn phone_card(state: &State) -> Element {
	let phone = state.phone;
	let state = state.clone();
	For(
		move || vec![phone.get()],
		Clone::clone,
		move |panel| phone_card_for(&state, panel),
	)
}

fn phone_card_for(state: &State, panel: PhonePanel) -> Element {
	let connect = state.clone();
	let hide = state.clone();
	let open = panel != PhonePanel::Closed;
	let mut view = View()
		.class(CARD)
		.child(
			View()
				.class("flex-row items-start gap-3")
				.child(theme::tile(Icon::Phone))
				.child(
					View()
						.class("flex-1 gap-1")
						.child(Text("Your phone").class(CARD_TITLE))
						.child(
							Text(
								"Pair the whelmo app on your phone with this computer. The phone \
								 sends what it notices here; your vault stays on this computer.",
							)
							.class(MUTED),
						),
				),
		)
		.child(
			View()
				.class("flex-row flex-wrap gap-2")
				.child(
					Button(if open {
						"New pairing link"
					} else {
						"Connect a phone"
					})
					.class(PRIMARY)
					.test_id("connect-phone")
					.on_press(move || start_phone_link(&connect)),
				)
				.children(open.then(|| {
					Button("Hide")
						.class(SECONDARY)
						.test_id("phone-hide")
						.on_press(move || close_phone_link(&hide))
				})),
		);
	if open {
		view = view.child(phone_panel(panel));
	}
	view
}

fn phone_panel(panel: PhonePanel) -> Element {
	match panel {
		PhonePanel::Closed => View(),
		PhonePanel::Loading => {
			Text("Making a pairing link…")
				.class(MUTED)
				.test_id("phone-loading")
		}
		PhonePanel::Unavailable(reason) => {
			kit::note("No pairing link yet", "")
				.child(Text(reason).class(MUTED).test_id("phone-unavailable"))
		}
		PhonePanel::Ready(link) => phone_ready(&link),
	}
}

fn phone_ready(link: &PhoneLink) -> Element {
	let field = View().class(FIELD).child(
		TextInput()
			.class(INPUT)
			.value(link.link.clone())
			.read_only(true)
			.accessibility_label("Pairing link")
			.test_id("phone-link"),
	);
	let steps = |first: Option<Element>| {
		View()
			.class("gap-2")
			.children(first)
			.child(Text(PHONE_APPROVE).class(MUTED))
	};
	let top = match link.qr.as_ref() {
		Some(qr) => {
			match qr_element(qr) {
				Some(element) => {
					View()
						.class("flex-row items-center gap-5")
						.child(View().class("p-2 rounded-2xl bg-white").child(element))
						.child(
							View()
								.class("flex-1 gap-2")
								.child(Text(PHONE_SCAN).class(BODY))
								.child(Text(PHONE_FALLBACK).class(MUTED))
								.child(Text(PHONE_APPROVE).class(MUTED)),
						)
				}
				None => {
					steps(Some(
						Text(
							"This QR code can't be drawn. Select and copy the link below instead.",
						)
						.class(MUTED)
						.test_id("phone-qr-broken"),
					))
				}
			}
		}
		None => {
			steps(Some(
				Text("This link is too long for a QR code. Select and copy it below.")
					.class(MUTED)
					.test_id("phone-no-qr"),
			))
		}
	};
	View().class("gap-3").child(top).child(field)
}

/// Draw a QR code in two vector paths: a white field covering the quiet zone
/// and one compound black path for every dark module. Whole points per module
/// keep the edges sharp on a Retina display while fitting the 620×780 window.
fn qr_element(qr: &PhoneQr) -> Option<Element> {
	if qr.side == 0 || qr.path.is_empty() {
		return None;
	}
	let side = f32::from(qr.side);
	let view_box = ViewBox::new(0.0, 0.0, side, side).ok()?;
	let background = PathData::rect(0.0, 0.0, side, side).ok()?;
	let modules = PathData::parse(&qr.path).ok()?;
	if modules.is_empty() {
		return None;
	}
	let pixels = f32::from(qr.side.saturating_mul(qr_pixels_per_module(qr.side)));
	Some(
		Vector(view_box)
			.class("bg-white")
			.aria_label("Pairing QR code")
			.test_id("phone-qr")
			.with_style(|style| {
				style.width = Dimension::Points(pixels);
				style.height = Dimension::Points(pixels);
			})
			.path(VectorPath::new(background).fill(Color::rgba(255, 255, 255, 255)))
			.path(VectorPath::new(modules).fill(Color::rgba(0, 0, 0, 255))),
	)
}

/// A code around 200 points wide, with a whole number of points per module.
fn qr_pixels_per_module(side: u16) -> u16 {
	(200 / side.max(1)).clamp(2, 5)
}

fn moments_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let renaming = state.renaming;
	let state = state.clone();
	For(
		move || {
			let (live, note, open, moments, drive) = snapshot.with(|s| {
				// Clips saves whatever the daemon already buffered, so only a
				// ready link gates its keys; paused or stopped Rewind still
				// leaves earlier audio to save.
				let live = s.link == Link::Ready;
				let stalled = s.paused
					|| s.sources
						.iter()
						.any(|source| source.name == "rewind" && !source.running);
				(
					live,
					if !live {
						Some("whelmo isn't connected right now.")
					} else if stalled {
						Some("Only audio already recorded can be saved.")
					} else {
						None
					},
					s.owner.is_some(),
					s.moments.clone(),
					s.drive.clone(),
				)
			});
			vec![(live, note, open, moments, renaming.get(), drive)]
		},
		Clone::clone,
		move |(live, note, open, moments, renaming, drive)| {
			moments_view(
				&state,
				live,
				note,
				open,
				&moments,
				renaming.as_deref(),
				&drive,
			)
		},
	)
}

/// Compact "Save the last" toolbar on Clips. Only the link gates its keys:
/// the daemon saves any audio it already has, so a paused or stopped Rewind
/// still leaves earlier audio to save.
fn save_row(state: &State, live: bool, note: Option<&'static str>) -> Element {
	let bar = View()
		.class("flex-row flex-wrap items-center justify-between gap-2.5")
		.child(Text("SAVE THE LAST").class(EYEBROW))
		.child(now::save_compact_tiles(state, live));
	let mut strip = View()
		.class("gap-2 px-4 py-3 rounded-xl border border-[#2A2560] bg-[#141134]")
		.test_id("clips-save-row")
		.child(bar);
	if let Some(note) = note {
		let (icon, ink) = if live {
			(Icon::Clock, "w-3.5 h-3.5 text-[#B4AEE0]")
		} else {
			(Icon::Warn, "w-3.5 h-3.5 text-[#FFC46B]")
		};
		strip = strip.child(
			View()
				.class("flex-row items-center gap-1.5")
				.child(theme::icon(icon, ink))
				.child(Text(note.to_owned()).class(if live {
					"text-xs leading-4 text-[#B4AEE0]"
				} else {
					"text-xs leading-4 text-[#FFC46B]"
				})),
		);
	}
	strip
}

fn drive_button(state: &State, label: &str, id: &str, action: quant_model::DriveAction) -> Element {
	let state = state.clone();
	Button(label.to_owned())
		.class(QUIET)
		.test_id(id.to_owned())
		.on_press(move || state.send(Command::Drive(action.clone())))
}

fn drive_panel(state: &State, drive: &quant_model::DriveView) -> Element {
	use quant_model::DriveAction;
	let mut card = View()
		.class(CARD)
		.child(Text("Google Drive backup").class(CARD_TITLE))
		.child(
			Text(
				"Only clips you choose are sent as playable originals outside vault encryption. \
				 Get everyone’s permission. Local audio stays here.",
			)
			.class(MUTED),
		);
	if !drive.message.is_empty() {
		card = card.child(Text(drive.message.clone()).class(MUTED));
	}
	if !drive.connected && !drive.busy {
		return card
			.child(
				Text(
					"Off. Connect to check existing backups and move expired copies to Drive \
					 trash using your saved period (180 days by default, or 30).",
				)
				.class(MUTED),
			)
			.child(drive_button(
				state,
				"Connect Google Drive",
				"drive-connect",
				DriveAction::Connect,
			));
	}
	if drive.connected {
		let days = if drive.short { 30 } else { 180 };
		card = card.child(
			Text(format!(
				"Trash after {days} days from verification. Changes apply to existing copies \
				 immediately. Cleanup pauses when disconnected or locked."
			))
			.class(MUTED),
		);
		if !drive.busy {
			card = card.child(
				View()
					.class("flex-row gap-2")
					.child(drive_button(
						state,
						if drive.short {
							"Use 180 days"
						} else {
							"Use 30 days"
						},
						"drive-period",
						DriveAction::Retention {
							short: !drive.short,
						},
					))
					.child(drive_button(
						state,
						"Check now",
						"drive-check",
						DriveAction::Check,
					)),
			);
		}
	}
	card.child(drive_button(
		state,
		"Disconnect",
		"drive-stop",
		DriveAction::Disconnect,
	))
}

fn moments_view(
	state: &State,
	live: bool,
	note: Option<&'static str>,
	open: bool,
	moments: &[Moment],
	renaming: Option<&str>,
	drive: &quant_model::DriveView,
) -> Element {
	let calls = moments
		.iter()
		.filter(|m| m.title.starts_with("Call on "))
		.count();
	let summary = match (moments.len(), calls) {
		(0, _) => "Nothing kept yet. Save a stretch of recent audio above.".to_owned(),
		(1, _) => "1 clip, transcribed on this computer.".to_owned(),
		(n, 0) => format!("{n} clips, transcribed on this computer."),
		(n, 1) => format!("{n} clips, 1 from a call."),
		(n, c) => format!("{n} clips, {c} from calls."),
	};
	let mut view = View()
		.class("gap-4")
		.child(kit::page("Clips", summary, None))
		.child(save_row(state, live, note));

	if open && live {
		view = view.child(drive_panel(state, drive));
	} else if live {
		view = view.child(Text("Unlock to back up individual clips to Google Drive.").class(MUTED));
	}
	if moments.is_empty() {
		return view.child(kit::empty(
			Icon::Clip,
			"Your clips will live here",
			"Save the last few minutes whenever something is worth keeping. Calls are kept here \
			 on their own, with a transcript.",
		));
	}
	let mut list = View().class(LIST);
	for (index, moment) in moments.iter().enumerate() {
		list = list.child(moment_row(
			state,
			moment,
			index == 0,
			open,
			renaming == Some(&moment.id),
		));
		if open && live && drive.connected {
			use quant_model::BackupStatus;
			let status = drive.clips.get(&moment.id);
			if let Some(status) = status {
				list = list.child(
					Text(match status {
						BackupStatus::Pending => "Verification pending",
						BackupStatus::Verified => "Verified previously",
						BackupStatus::Confirmed => "Matched at last check",
						BackupStatus::Unconfirmed => "Could not confirm backup",
						BackupStatus::Trashed => "Moved to Drive trash",
					})
					.class(MUTED),
				);
			}
			if drive.busy {
				continue;
			}
			let upload = matches!(status, None | Some(BackupStatus::Pending));
			if moment.playable && upload {
				list = list.child(drive_button(
					state,
					"Back up original to Drive",
					&format!("drive-{}", moment.id),
					quant_model::DriveAction::Backup {
						id: moment.id.clone(),
					},
				));
			} else if !upload && status != Some(&BackupStatus::Trashed) {
				list = list.child(drive_button(
					state,
					"Check this backup",
					&format!("drive-recheck-{}", moment.id),
					quant_model::DriveAction::Recheck {
						id: moment.id.clone(),
					},
				));
			}
		}
	}
	view = view.child(list);
	view
}

/// Save the title being renamed, from Save or Enter alike.
fn submit_rename(state: &State, id: &str, title: String) {
	state.send(Command::Rename {
		id: id.to_owned(),
		title,
	});
	state.renaming.set(None);
}

fn moment_row(state: &State, moment: &Moment, first: bool, open: bool, renaming: bool) -> Element {
	let id = moment.id.clone();
	let editor = renaming.then(|| {
		let title = state.title;
		let (save, cancel, enter) = (state.clone(), state.clone(), state.clone());
		let (save_id, enter_id) = (id.clone(), id.clone());
		View()
			.class("flex-row items-center gap-2")
			.child(
				View().class(FIELD_GROW).child(
					TextInput()
						.class(INPUT)
						// The native field shows the committed value, so the
						// draft is bound: a redraw keeps what was typed.
						.value(state.title.get())
						.accessibility_label("Title")
						.test_id("rename-title")
						.on_change(move |text: &str| title.set(text.to_owned()))
						.on(NativeEventSlot::Submit, move |event| {
							if let NativeEvent::Submit { value } = event {
								submit_rename(&enter, &enter_id, value.clone());
							}
							EventOutcome::Handled
						}),
				),
			)
			.child(
				Button("Save")
					.class(PRIMARY)
					.test_id("rename-save")
					.on_press(move || {
						submit_rename(&save, &save_id, save.title.get_untracked());
					}),
			)
			.child(
				Button("Cancel")
					.class(QUIET)
					.on_press(move || cancel.renaming.set(None)),
			)
	});
	let rename = state.clone();
	let title = moment.title.clone();
	let more = kit::icon_action(
		Icon::Pencil,
		format!("Rename {}", moment.title),
		false,
		format!("rename-{id}"),
		move || {
			rename.title.set(title.clone());
			rename.renaming.set(Some(id.clone()));
		},
	);
	now::clip_row(state, moment, first, open, Some(more), editor)
}

fn agents_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let approvals = state.approvals;
	let confirming = state.confirming;
	let state = state.clone();
	For(
		move || {
			let agents = snapshot.with(|s| {
				s.owner
					.as_ref()
					.map(|o| (o.pending.clone(), o.grants.clone()))
			});
			vec![(agents, approvals.get(), confirming.get())]
		},
		Clone::clone,
		move |(agents, _, confirming)| {
			match agents {
				Some((pending, grants)) => {
					agents_view(&state, &pending, &grants, confirming.as_deref())
				}
				None => locked(&state, "Agents", "Unlock to see and approve agents."),
			}
		},
	)
}

/// A scope, as a person would put it: `health:summary` is "Health and
/// fitness, summaries only".
pub(crate) fn scope_words(scope: &str) -> String {
	let (kind, level) = scope.split_once(':').unwrap_or((scope, ""));
	let thing = match kind {
		"health" => "Health and fitness",
		"apps" => "Apps you used",
		"screen" => "Text on your screen",
		"audio" | "speech" => "What was said near you",
		"calls" => "Your calls",
		"location" | "places" => "Places you went",
		"moments" | "clips" => "Your saved clips",
		"notes" => "Your notes",
		"input" => "What you typed",
		"memory.profile" => "Your profile",
		"memory" => "Your memory",
		"phone" => "Your phone's readings",
		_ => return scope.to_owned(),
	};
	match level {
		"summary" => format!("{thing}, summaries only"),
		"read" => format!("{thing}, in full"),
		"" => thing.to_owned(),
		other => format!("{thing} ({other})"),
	}
}

fn agents_view(
	state: &State,
	pending: &[PendingClient],
	grants: &[GrantRow],
	confirming: Option<&str>,
) -> Element {
	let mut view = View().class("gap-5").child(kit::page(
		"Agents",
		"AI tools you let read your memory. Nothing is shared until you approve it.",
		None,
	));
	if pending.is_empty() && grants.is_empty() {
		return view.child(kit::empty(
			Icon::Key,
			"No agents yet",
			"When an AI tool such as Claude Code asks to read your memory, it shows here for you \
			 to approve, with exactly what it wants.",
		));
	}
	if !pending.is_empty() {
		view = view
			.child(Text("WAITING FOR YOU").class(EYEBROW))
			.children(pending.iter().map(|client| pending_card(state, client)));
	}
	let mut allowed = View().class("gap-3").child(Text("ALLOWED").class(EYEBROW));
	if grants.is_empty() {
		allowed = allowed.child(Text("No agent can read your memory right now.").class(MUTED));
	} else {
		let mut list = View().class(LIST);
		for (index, grant) in grants.iter().enumerate() {
			let asked = confirming == Some(grant.id.as_str());
			list = list.child(grant_row(state, grant, index == 0, asked));
		}
		allowed = allowed.child(list);
	}
	view.child(allowed)
}

fn pending_card(state: &State, client: &PendingClient) -> Element {
	let approval = state.approval(client);
	let scopes = approval.choice.choices().iter().map(|(scope, granted)| {
		let state = state.clone();
		let (scope, approval) = (scope.clone(), approval.clone());
		let label = scope_words(&scope);
		let test = format!("scope-{scope}");
		kit::check(&label, *granted, test, move |granted| {
			let mut approval = approval.clone();
			approval.choice.set(&scope, granted);
			state.set_approval(approval);
		})
	});
	let lookbacks = View()
		.class(SEGMENTS)
		.children(
			quant_model::LOOKBACKS
				.iter()
				.enumerate()
				.map(|(index, (label, _))| {
					let state = state.clone();
					let approval = approval.clone();
					kit::option(
						label,
						index == approval.lookback,
						format!("lookback-{index}"),
						move || {
							state.set_approval(Approval {
								lookback: index,
								..approval.clone()
							});
						},
					)
				}),
		);
	// Kinds it asked for by name are already up to the ticks above; the rest
	// can still turn up inside a summary, such as a profile.
	let asked_for = |class: &str| {
		client.requested.iter().any(|scope| {
			let kind = scope
				.split_once(':')
				.map_or(scope.as_str(), |(kind, _)| kind);
			match class {
				"location" => matches!(kind, "location" | "places"),
				other => kind == other,
			}
		})
	};
	let hidden = quant_model::SENSITIVE_CLASSES
		.iter()
		.filter(|(class, _)| !asked_for(class))
		.collect::<Vec<_>>();
	let deny_checks = (client.kind == "agent" && !hidden.is_empty()).then(|| {
		let rows = hidden.into_iter().map(|(class, label)| {
			let state = state.clone();
			let approval = approval.clone();
			let class = (*class).to_owned();
			let denied = approval.deny_classes.contains(&class);
			let test = format!("deny-{class}");
			let label = match class.as_str() {
				"health" => "Leave out health and fitness".to_owned(),
				"location" => "Leave out places you went".to_owned(),
				"others" => "Leave out other people's voices and messages".to_owned(),
				_ => label.replacen("Withhold", "Leave out", 1),
			};
			kit::check(&label, denied, test, move |withhold| {
				let mut approval = approval.clone();
				approval.deny_classes.retain(|c| c != &class);
				if withhold {
					approval.deny_classes.push(class.clone());
				}
				state.set_approval(approval);
			})
		});
		View()
			.class("gap-1")
			.child(Text("Even inside summaries").class(LABEL))
			.children(rows)
	});
	let command = quant_model::approve_with_denied(
		client,
		&approval.choice,
		approval.lookback,
		&approval.deny_classes,
	)
	.filter(|_| approval.matched);
	let (approve, deny) = (state.clone(), state.clone());
	let id = client.id.clone();
	let kind = match client.kind.as_str() {
		"agent" => "AI agent",
		"phone" => "Phone",
		"desktop" => "This computer's window",
		other => other,
	};
	let detail = client
		.agent
		.as_deref()
		.map(agent_words)
		.filter(|agent| !agent.is_empty());
	let matched = {
		let state = state.clone();
		let approval = approval.clone();
		kit::check(
			&format!("{} shows the same code", client.name),
			approval.matched,
			format!("match-{}", client.code),
			move |matched| {
				state.set_approval(Approval {
					matched,
					..approval.clone()
				});
			},
		)
	};
	let step = |number: &'static str, text: String| {
		View()
			.class("flex-row items-center gap-2.5")
			.child(
				View()
					.class("w-6 h-6 items-center justify-center rounded-full bg-[#2A2466]")
					.child(Text(number).class("text-xs font-bold text-[#F4F1FF]")),
			)
			.child(Text(text).class(LABEL))
	};
	View()
		.class(HERO)
		.child(
			View()
				.class("flex-row items-start gap-3")
				.child(theme::tile_warn(Icon::Key))
				.child(
					View()
						.class("flex-1 gap-1")
						.child(Text(&client.name).class(CARD_TITLE))
						.child(
							Text(match &detail {
								Some(detail) => {
									format!(
										"{kind} {detail} · asked {}",
										client.asked.to_lowercase()
									)
								}
								None => format!("{kind} · asked {}", client.asked.to_lowercase()),
							})
							.class(META),
						),
				)
				.child(kit::badge(Tone::Warn, "Wants access")),
		)
		.child(
			View()
				.class("gap-3")
				.child(step("1", format!("Look for this code in {}", client.name)))
				.child(
					View()
						.class("self-start ml-[34px] px-4 py-2 rounded-lg bg-[#2A2466]")
						.child(
							Text(&client.code).class(
								"text-xl font-medium font-mono tracking-widest text-[#F4F1FF]",
							),
						),
				)
				.child(View().class("ml-[34px]").child(matched)),
		)
		.child(
			View()
				.class("gap-1")
				.child(step("2", "Choose what it can read".to_owned()))
				.child(
					View().class("ml-[34px] gap-1").children(scopes).children(
						client
							.requested
							.is_empty()
							.then(|| Text("It asked for nothing to read.").class(MUTED)),
					),
				),
		)
		.children(deny_checks.map(|checks| View().class("ml-[34px]").child(checks)))
		.child(
			View()
				.class("ml-[34px] gap-2")
				.child(Text("How far back it may see").class(LABEL))
				.child(lookbacks),
		)
		.child(
			View()
				.class("flex-row items-center gap-2 pt-3 border-t border-[#3A3380]")
				.child(
					Text(if approval.matched {
						"Approve lets it read only what is ticked."
					} else {
						"Tick that the codes match to approve."
					})
					.class(format!("flex-1 {META}")),
				)
				.child(
					Button("Deny")
						.class(SECONDARY)
						.test_id(format!("deny-{}", client.code))
						.on_press(move || deny.send(Command::Deny { client: id.clone() })),
				)
				.child(
					Button("Approve")
						.class(if command.is_some() {
							PRIMARY
						} else {
							PRIMARY_OFF
						})
						.enabled(command.is_some())
						.test_id(format!("approve-{}", client.code))
						.on_press(move || {
							if let Some(command) = command.clone() {
								approve.send(command);
							}
						}),
				),
		)
}

/// What an agent says about itself, without its name or model: "Claude
/// Code (Anthropic) claude-opus-5-5 on studio" reads "from Anthropic, on
/// studio".
fn agent_words(agent: &str) -> String {
	let rest = agent.find(" (").map_or(agent, |at| &agent[at + 1..]).trim();
	let Some((maker, tail)) = rest
		.strip_prefix('(')
		.and_then(|inner| inner.split_once(')'))
	else {
		return String::new();
	};
	let maker = maker.trim();
	match tail.rsplit_once(" on ") {
		Some((_, host)) if !host.trim().is_empty() => format!("from {maker}, on {}", host.trim()),
		_ => format!("from {maker}"),
	}
}

fn grant_row(state: &State, grant: &GrantRow, first: bool, asked: bool) -> Element {
	let id = grant.id.clone();
	let expires = grant.expires.as_ref().map_or_else(
		|| " · until you remove it".to_owned(),
		|at| format!(" · access ends {}", at.to_lowercase()),
	);
	let reads = grant
		.scopes
		.iter()
		.map(|scope| scope_words(scope))
		.collect::<Vec<_>>()
		.join("; ");
	let mut text = View()
		.class("flex-1 gap-1")
		.child(Text(&grant.label).class(ROW_TITLE))
		.child(Text(format!("Can read: {}", lower_first(&reads))).class(MUTED))
		.child(Text(format!("History access · {}{expires}", grant.lookback)).class(META));
	if asked {
		text = text.child(confirm_remove(
			state,
			&format!("{} will stop reading your memory right away.", grant.label),
			format!("revoke-confirm-{}", grant.label),
			Command::Revoke { grant: id.clone() },
		));
	}
	let ask = state.clone();
	View()
		.class(if first { LIST_FIRST } else { LIST_ROW })
		.child(theme::tile_ok(Icon::Key))
		.child(text)
		.children((!asked).then(|| {
			Button("Remove access")
				.class(QUIET_DANGER)
				.accessibility_label(format!("Remove access for {}", grant.label))
				.test_id(format!("revoke-{}", grant.label))
				.on_press(move || ask.confirming.set(Some(id.clone())))
		}))
}

/// The second step of taking access back: what stops, Keep, and the red
/// button that does it.
fn confirm_remove(state: &State, what: &str, test: String, command: Command) -> Element {
	let (keep, remove) = (state.clone(), state.clone());
	View()
		.class("gap-3 mt-2 p-3 rounded-xl border border-[#7A2E45] bg-[#2A1222]")
		.child(Text(what.to_owned()).class(BODY).role(Role::Alert))
		.child(
			View()
				.class("flex-row justify-end gap-2")
				.child(
					Button("Keep")
						.class(SECONDARY)
						.on_press(move || keep.confirming.set(None)),
				)
				.child(
					Button("Remove access")
						.class(DANGER)
						.test_id(test)
						.on_press(move || {
							remove.confirming.set(None);
							remove.send(command.clone());
						}),
				),
		)
}

fn devices_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let touch_id = state.touch_id;
	let confirming = state.confirming;
	let phone = state.clone();
	let state = state.clone();
	// Pairing a phone needs no unlock, and sits outside the owner region so
	// copying the link keeps its selection while the snapshot refreshes.
	View()
		.class("gap-5")
		.child(kit::page(
			"Devices",
			"Your phone sends what it notices to this computer. The devices below can also unlock \
			 whelmo.",
			None,
		))
		.child(phone_card(&phone))
		.child(this_computer(&phone))
		.child(For(
			move || {
				let (owner_devices, device_id) = snapshot.with(|s| {
					(
						s.owner
							.as_ref()
							.map(|o| (o.devices.clone(), o.passphrase_session)),
						s.touch_id.device_id.clone(),
					)
				});
				vec![(owner_devices, device_id, touch_id.get(), confirming.get())]
			},
			Clone::clone,
			move |(owner_devices, device_id, availability, confirming)| {
				if let Some((devices, passphrase_session)) = owner_devices {
					devices_view(
						&state,
						&devices,
						passphrase_session,
						device_id.as_deref(),
						&availability,
						confirming.as_deref(),
					)
				} else {
					let unlock = state.clone();
					View()
						.class("gap-3")
						.child(Text("Can unlock whelmo").class(EYEBROW))
						.child(
							View()
								.class(
									"flex-row items-center gap-3 p-4 rounded-2xl border \
									 border-[#2A2560] bg-[#141134]",
								)
								.child(theme::icon(Icon::Lock, "w-[18px] h-[18px] text-[#9A93D0]"))
								.child(
									Text("Unlock to manage owner devices.")
										.class("flex-1 text-[13px] text-[#B4AEE0]"),
								)
								.child(
									Button("Unlock")
										.class(SECONDARY)
										.test_id("devices-unlock")
										.on_press(move || unlock.unlocking.set(true)),
								),
						)
				}
			},
		))
}

/// Settings for this computer that need no unlock: opening at login.
fn this_computer(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || vec![snapshot.with(|s| s.opens_at_login)],
		|login| *login,
		move |login| {
			let Some(enabled) = login else {
				return View();
			};
			let state = state.clone();
			View()
				.class("gap-3")
				.child(Text("THIS COMPUTER").class(EYEBROW))
				.child(View().class(CARD).child(kit::setting(
					"Open whelmo at login",
					"Start recording as soon as you sign in to this computer.",
					enabled,
					"open-at-login",
					move |enabled| state.send(Command::OpenAtLogin { enabled }),
				)))
		},
	)
}

fn devices_view(
	state: &State,
	devices: &[OwnerDeviceRow],
	passphrase_session: bool,
	device_id: Option<&str>,
	availability: &TouchIdAvailability,
	confirming: Option<&str>,
) -> Element {
	// Only a Mac answers the Touch ID check; elsewhere the card stays away.
	let touch_id = availability.available || availability.reason.is_some() || device_id.is_some();
	let mut list = View()
		.class("gap-3")
		.child(Text("Can unlock whelmo").class(EYEBROW));
	if devices.is_empty() {
		list = list.child(
			View()
				.class(
					"flex-row items-center gap-3 p-4 rounded-2xl border border-[#2A2560] \
					 bg-[#141134]",
				)
				.child(theme::icon(
					Icon::Shield,
					"w-[18px] h-[18px] text-[#9A93D0]",
				))
				.child(
					Text(
						"Only your passphrase unlocks whelmo. Devices you enroll, such as a Mac \
						 with Touch ID, show here.",
					)
					.class("flex-1 text-[13px] leading-relaxed text-[#B4AEE0]"),
				),
		);
	} else {
		let mut rows = View().class(LIST);
		for (index, device) in devices.iter().enumerate() {
			rows = rows.child(device_row(
				state,
				device,
				device_id == Some(device.id.as_str()),
				index == 0,
				confirming == Some(format!("device:{}", device.id).as_str()),
			));
		}
		list = list.child(rows);
	}
	View()
		.class("gap-5")
		.children(
			touch_id.then(|| {
				touch_id_card(state, devices, passphrase_session, device_id, availability)
			}),
		)
		.child(list)
}

fn touch_id_card(
	state: &State,
	devices: &[OwnerDeviceRow],
	passphrase_session: bool,
	device_id: Option<&str>,
	availability: &TouchIdAvailability,
) -> Element {
	let state = state.clone();
	let set_up = device_id.is_some();
	let label = devices
		.iter()
		.find(|device| device_id == Some(device.id.as_str()))
		.map(|device| device.label.clone());
	let mut card = View().class(CARD).child(
		View()
			.class("flex-row items-center gap-3")
			.child(if set_up {
				theme::tile_ok(Icon::Key)
			} else {
				theme::tile(Icon::Key)
			})
			.child(Text("Touch ID").class(CARD_TITLE)),
	);
	if set_up {
		let shown = label.unwrap_or_else(|| "this Mac".to_owned());
		card = card
			.child(
				Text(format!("Touch ID is on for {shown}."))
					.class(BODY)
					.test_id("touch-id-on"),
			)
			.child(
				View().class("flex-row gap-2").child(
					Button("Turn off")
						.class(SECONDARY)
						.test_id("touch-id-off")
						.on_press(move || turn_off_touch_id(&state)),
				),
			);
	} else if availability.available && passphrase_session {
		card = card
			.child(Text("Unlock with a fingerprint instead of the passphrase.").class(MUTED))
			.child(
				View().class("flex-row").child(
					Button("Set up Touch ID")
						.class(PRIMARY)
						.test_id("touch-id-set-up")
						.on_press(move || start_set_up_touch_id(&state)),
				),
			);
	} else if let Some(reason) = &availability.reason {
		card = card.child(Text(reason).class(MUTED).test_id("touch-id-unavailable"));
	} else if !passphrase_session {
		card = card.child(Text("Unlock with your passphrase to set up Touch ID.").class(MUTED));
	} else {
		card = card.child(Text("Touch ID isn't available on this Mac.").class(MUTED));
	}
	card
}

fn device_row(
	state: &State,
	device: &OwnerDeviceRow,
	this_mac: bool,
	first: bool,
	asked: bool,
) -> Element {
	let id = device.id.clone();
	let last_used = device.last_used.as_deref().map_or_else(
		|| "Never used".to_owned(),
		|when| format!("Last used {when}"),
	);
	let mut text = View()
		.class("flex-1 gap-1")
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(Text(&device.label).class(ROW_TITLE))
				.children(this_mac.then(|| kit::badge(Tone::Plain, "This computer"))),
		)
		.child(Text(format!("{last_used} · key {}", device.fingerprint)).class(META));
	if asked {
		let state = state.clone();
		let (keep, remove) = (state.clone(), state.clone());
		let (gone, is_this) = (id.clone(), this_mac);
		text = text.child(
			View()
				.class("gap-3 mt-2 p-3 rounded-xl border border-[#7A2E45] bg-[#2A1222]")
				.child(
					Text(format!(
						"{} won't be able to unlock whelmo any more. Your passphrase still will.",
						device.label
					))
					.class(BODY)
					.role(Role::Alert),
				)
				.child(
					View()
						.class("flex-row justify-end gap-2")
						.child(
							Button("Keep")
								.class(SECONDARY)
								.on_press(move || keep.confirming.set(None)),
						)
						.child(
							Button("Remove")
								.class(DANGER)
								.test_id(format!("revoke-device-confirm-{id}"))
								.on_press(move || {
									remove.confirming.set(None);
									revoke_device(&remove, &gone, is_this);
								}),
						),
				),
		);
	}
	let ask = state.clone();
	View()
		.class(if first { LIST_FIRST } else { LIST_ROW })
		.child(theme::tile(Icon::Screen))
		.child(text)
		.children((!asked).then(|| {
			Button("Remove")
				.class(QUIET_DANGER)
				.accessibility_label(format!("Remove {}", device.label))
				.test_id(format!("revoke-device-{id}"))
				.on_press(move || ask.confirming.set(Some(format!("device:{id}"))))
		}))
}

fn questions_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || vec![snapshot.with(|s| s.owner.as_ref().map(|o| o.questions.clone()))],
		Clone::clone,
		move |questions| {
			match questions {
				Some(rows) => questions_view(&rows),
				None => locked(&state, "Questions", "Unlock to read what agents asked."),
			}
		},
	)
}

fn questions_view(rows: &[QuestionRow]) -> Element {
	let subtitle = match rows.len() {
		0 => "What agents asked, why they asked, and what they were told.".to_owned(),
		1 => "The question an agent asked, why it asked, and what it was told.".to_owned(),
		n => format!("Every question agents asked, newest first. {n} so far."),
	};
	let view = View()
		.class("gap-5")
		.child(kit::page("Questions", subtitle, None));
	if rows.is_empty() {
		return view.child(
			kit::empty(
				Icon::Chat,
				"No questions yet",
				"Each question an agent asks shows here, with the reason it gave and the answer \
				 it recorded.",
			)
			.test_id("questions-empty"),
		);
	}
	view.children(rows.iter().map(question_card))
}

fn question_card(row: &QuestionRow) -> Element {
	let (tone, status) = match row.status.as_str() {
		"answered" => (Tone::Good, "Answered"),
		"abandoned" => (Tone::Plain, "Abandoned"),
		"open" => (Tone::Warn, "Open"),
		other => (Tone::Warn, other),
	};
	let cites = match row.citations {
		0 => String::new(),
		1 => " · used 1 in its answer".to_owned(),
		n => format!(" · used {n} in its answer"),
	};
	View()
		.class(CARD)
		.test_id(format!("question-{}", row.id))
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(theme::tile(Icon::Chat))
				.child(
					View()
						.class("flex-1 gap-0.5")
						.child(Text(&row.asker).class(ROW_TITLE))
						.child(Text(&row.asked).class(META)),
				)
				.child(kit::badge(tone, status)),
		)
		.child(Text(&row.question).class("text-base leading-6 font-semibold text-[#F4F1FF]"))
		.child(
			View()
				.class("gap-1")
				.child(Text("Why it asked").class(LABEL))
				.child(Text(sentence(&row.purpose)).class(MUTED)),
		)
		.children(row.answer.as_deref().map(|answer| {
			View()
				.class("gap-1.5")
				.child(Text("What it was told").class(LABEL))
				.child(
					View()
						.class("pl-3 border-l-2 border-[#4A4390]")
						.child(Text(answer).class(BODY)),
				)
		}))
		.child(Text(format!("Looked at {}{cites}", looked(&row.served))).class(META))
}

/// "Your profile, summaries only" inside a sentence: "your profile, …".
fn lower_first(text: &str) -> String {
	let mut chars = text.chars();
	chars.next().map_or_else(String::new, |first| {
		first.to_lowercase().chain(chars).collect()
	})
}

/// "drafting a reflection" as a sentence: "Drafting a reflection".
fn sentence(text: &str) -> String {
	let mut chars = text.chars();
	chars.next().map_or_else(String::new, |first| {
		first.to_uppercase().chain(chars).collect()
	})
}

/// What the service says it served, such as "18 records · 6.2 KB", as a
/// person would count it: "18 records".
fn looked(served: &str) -> String {
	served.split(" · ").next().unwrap_or(served).to_owned()
}

fn audit_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || vec![snapshot.with(|s| s.owner.as_ref().map(|o| (o.chain_ok, o.audit.clone())))],
		Clone::clone,
		move |audit| {
			match audit {
				Some((chain_ok, rows)) => audit_view(chain_ok, &rows),
				None => locked(&state, "Audit log", "Unlock to read the audit log."),
			}
		},
	)
}

/// What an audit entry did, in words.
fn action_words(action: &str) -> Option<&'static str> {
	Some(match action {
		"moment.save" => "Saved a clip",
		"moment.rename" => "Renamed a clip",
		"memory.profile" => "Read your profile",
		"grant.create" => "Approved an agent",
		"grant.revoke" => "Removed an agent's access",
		"pair.request" => "Asked to read your memory",
		"pair.deny" => "Was turned away",
		"owner.unlock" => "Unlocked whelmo",
		"owner.lock" => "Locked whelmo",
		"capture.configure" => "Changed what whelmo records",
		"capture.pause" => "Paused recording",
		"capture.resume" => "Resumed recording",
		"stream.register" => "Added a device",
		"derive.config" | "derive.configure" => "Changed summaries",
		"call.read" => "Opened call notes",
		"history.forget" | "forget" => "Deleted history",
		_ => return None,
	})
}

/// Splits a timestamp into its day and clock time, so "Today 11:58" and
/// "Wed 21 Aug 13:23" both fit the audit gutter without clipping.
fn at_parts(at: &str) -> (&str, Option<&str>) {
	at.rsplit_once(' ')
		.map_or((at, None), |(day, clock)| (day, Some(clock)))
}

fn audit_view(chain_ok: Option<bool>, rows: &[AuditRow]) -> Element {
	let chain = match chain_ok {
		Some(true) => kit::badge(Tone::Good, "✓ Verified, nothing altered"),
		Some(false) => kit::badge(Tone::Bad, "✗ Altered: the chain is broken"),
		None => kit::badge(Tone::Plain, "Not checked yet"),
	}
	.test_id("chain");
	let subtitle = match rows.len() {
		0 => {
			"Every time you or an agent reads or changes your history, it is written here."
				.to_owned()
		}
		1 => "The latest entry. Every read and change is written here.".to_owned(),
		n => format!("The last {n} entries, newest first. Every read and change is written here."),
	};
	let view = View()
		.class("gap-5")
		.child(kit::page("Audit log", subtitle, None))
		.child(View().class("flex-row items-center gap-3").child(chain));
	if rows.is_empty() {
		return view.child(kit::empty(
			Icon::Shield,
			"Nothing yet",
			"Approvals, reads and changes are recorded here, each sealed to the one before it.",
		));
	}
	let mut list = View().class(LIST);
	for (index, row) in rows.iter().enumerate() {
		let what = action_words(&row.action).map_or_else(
			|| row.action.clone(),
			|words| {
				if row.target.is_empty() {
					words.to_owned()
				} else {
					format!("{words} · {}", row.target)
				}
			},
		);
		let (day, clock) = at_parts(&row.at);
		list = list.child(
			View()
				.class(if index == 0 { LIST_FIRST } else { LIST_ROW })
				.child(
					View()
						.class("w-[84px] shrink-0 gap-0.5 pt-px max-md:hidden")
						.test_id(format!("audit-at-{}", row.seq))
						.child(
							Text(day)
								.class("text-[13px] leading-5 text-[#9A93D0]")
								.accessibility_label(format!("{}, entry {}", row.at, row.seq)),
						)
						.children(clock.map(|clock| {
							Text(clock)
								.class("text-[13px] leading-4 tabular-nums text-[#9A93D0]")
								.aria_hidden(true)
						})),
				)
				.child(
					View()
						.class("flex-1 gap-1")
						.child(
							Text(&row.at)
								.class("md:hidden text-xs leading-4 text-[#9A93D0]")
								.accessibility_label(format!("{}, entry {}", row.at, row.seq)),
						)
						.child(Text(&row.actor).class(ROW_TITLE))
						.child(Text(what).class(MUTED))
						.children(
							row.purpose
								.as_deref()
								.map(|purpose| Text(format!("Why: {purpose}")).class(MUTED)),
						)
						.children(row.outcome.strip_prefix("denied: ").map(|reason| {
							Text(format!("Blocked: {}", denied_words(reason)))
								.class("text-[13px] text-[#FF8FA3]")
						})),
				)
				.child(if row.action == "pair.request" {
					kit::badge(Tone::Warn, "Wants access")
				} else {
					outcome_badge(&row.outcome)
				}),
		);
	}
	view.child(list)
}

/// Why the vault said no, in words.
fn denied_words(reason: &str) -> String {
	match reason {
		"no grant" => "it isn't approved".to_owned(),
		"out of scope" => "it asked for more than it was allowed".to_owned(),
		"expired" => "its access had ended".to_owned(),
		other => other.to_owned(),
	}
}

/// An audit entry's result: allowed, denied (and why), or failed.
fn outcome_badge(outcome: &str) -> Element {
	if outcome == "allowed" || outcome.starts_with("allowed ") {
		kit::badge(Tone::Good, "Allowed")
	} else if outcome.starts_with("denied") {
		kit::badge(Tone::Bad, "Denied")
	} else if outcome.starts_with("failed") {
		kit::badge(Tone::Warn, "Failed")
	} else {
		let mut word = outcome.to_owned();
		if let Some(first) = word.get_mut(..1) {
			first.make_ascii_uppercase();
		}
		kit::badge(Tone::Plain, word)
	}
}

/// A page that needs the vault: its title, and the passphrase asked for
/// right here.
fn locked(state: &State, title: &str, text: &str) -> Element {
	View()
		.class("gap-5")
		.child(kit::page(title, "Private until you unlock whelmo.", None))
		.child(lock_card(state, text))
}

fn lock_card(state: &State, text: &str) -> Element {
	View()
		.class(
			"items-center gap-4 px-8 pt-10 pb-9 rounded-2xl border border-[#2A2560] bg-[#141134]",
		)
		.child(
			View()
				.class("w-14 h-14 items-center justify-center rounded-2xl bg-[#251F5C]")
				.child(theme::icon(Icon::Lock, "w-7 h-7 text-[#C9C3F0]")),
		)
		.child(
			View()
				.class("items-center gap-1.5")
				.child(Text("whelmo is locked").class("text-xl font-bold text-[#F4F1FF]"))
				.child(
					Text(text.to_owned())
						.class("max-w-[380px] text-sm leading-relaxed text-center text-[#B4AEE0]"),
				),
		)
		.child(
			View()
				.class("w-full max-w-[360px]")
				.child(unlock_form(state)),
		)
}

/// Touch ID flows that need the native guest's Secure Enclave key. They run
/// only on the native macOS guest; there is no software-key fallback anywhere.
#[cfg(all(target_arch = "wasm32", feature = "macos", not(feature = "ui-preview")))]
pub(crate) mod touch_id {
	use leptoskit::prelude::Set;
	use leptoskit::prelude::WithUntracked;
	use leptoskit_plugin_device_keys::Biometry;
	use leptoskit_plugin_device_keys::Hardware;
	use leptoskit_plugin_device_keys::KeyError;
	use leptoskit_plugin_device_keys::Policy;
	use leptoskit_plugin_device_keys::guest::DeviceKeys;
	use quant_model::Command;
	use quant_model::ReplyData;

	use super::State;
	use super::TouchIdAvailability;

	/// The Secure Enclave key alias.
	const ALIAS: &str = "quant-owner";

	/// Check the hardware and enrollment, and record it on `state`.
	#[cfg_attr(
		feature = "phone",
		allow(dead_code, reason = "the phone's screen has no Touch ID")
	)]
	pub async fn check(state: State) {
		let Ok(keys) = DeviceKeys::new() else {
			state.touch_id.set(TouchIdAvailability {
				available: false,
				reason: Some("Touch ID is not available on this Mac.".to_owned()),
			});
			return;
		};
		let available = keys.available().await;
		let (ok, reason) = if available.hardware != Hardware::SecureEnclave {
			(false, Some("This Mac has no Secure Enclave.".to_owned()))
		} else if available.biometry == Biometry::None {
			(false, Some("This Mac has no Touch ID sensor.".to_owned()))
		} else if !available.enrolled {
			(
				false,
				Some("Add a fingerprint in System Settings, then set up Touch ID.".to_owned()),
			)
		} else {
			(true, None)
		};
		state.touch_id.set(TouchIdAvailability {
			available: ok,
			reason,
		});
	}

	/// Unlock with the Secure Enclave key. On `Cancelled`, `LockedOut`, or
	/// `Unavailable` the passphrase field is left in place, and so it is when
	/// the daemon refuses: a lapsed challenge or a busy daemon is no reason
	/// to throw the key away. Only `Invalidated` or a missing key clears it
	/// and starts setup over; a device revoked elsewhere is forgotten the
	/// next time the window loads the device list.
	pub async fn unlock(state: State) {
		let Some(device) = state
			.snapshot
			.with_untracked(|s| s.touch_id.device_id.clone())
		else {
			return;
		};
		let Ok(keys) = DeviceKeys::new() else {
			state
				.problem
				.set(Some("Touch ID is not available.".to_owned()));
			return;
		};
		let reply = crate::bridge::send(&Command::TouchIdChallenge).await;
		let Some(ReplyData::TouchIdChallenge { challenge, message }) =
			reply.ok.then_some(reply.data).flatten()
		else {
			state.problem.set(reply.error);
			return;
		};
		match keys.sign(ALIAS, &message, "Unlock whelmo").await {
			Ok(signature) => {
				let reply = crate::bridge::send(&Command::UnlockWithDevice {
					device,
					challenge,
					signature: signature.der().to_vec(),
				})
				.await;
				if !reply.ok {
					state.problem.set(reply.error);
				}
			}
			Err(KeyError::Cancelled) => {
				state
					.problem
					.set(Some("Touch ID cancelled; use your passphrase.".to_owned()));
			}
			Err(KeyError::LockedOut) => {
				state.problem.set(Some(
					"Touch ID is locked out; use your passphrase.".to_owned(),
				));
			}
			Err(KeyError::Unavailable | KeyError::NotEnrolled) => {
				state.problem.set(Some(
					"Touch ID is unavailable; use your passphrase.".to_owned(),
				));
			}
			Err(KeyError::Invalidated) => {
				let _ = keys.delete(ALIAS).await;
				state.send(Command::TouchIdOff);
				state.problem.set(Some(
					"Your fingerprints changed; set up Touch ID again.".to_owned(),
				));
			}
			Err(KeyError::NotFound) => {
				state.send(Command::TouchIdOff);
				state
					.problem
					.set(Some("Touch ID needs setting up again.".to_owned()));
			}
			Err(KeyError::AlreadyExists | KeyError::Failed) => {
				state
					.problem
					.set(Some("Touch ID failed; use your passphrase.".to_owned()));
			}
		}
	}

	/// Create the Secure Enclave key and enrol its public half. The window
	/// offers this only with a passphrase session and enrolled biometrics.
	pub async fn set_up(state: State) {
		let Ok(keys) = DeviceKeys::new() else {
			state
				.problem
				.set(Some("Touch ID is not available.".to_owned()));
			return;
		};
		// An earlier attempt may have left a key; start clean.
		let _ = keys.delete(ALIAS).await;
		match keys.generate(ALIAS, Policy::Biometry).await {
			Ok(public) => {
				let reply = crate::bridge::send(&Command::EnrolTouchId {
					public_key: public.sec1().to_vec(),
				})
				.await;
				if !reply.ok {
					state.problem.set(reply.error);
				}
			}
			Err(error) => {
				state.problem.set(Some(match error {
					KeyError::Cancelled => "Touch ID cancelled.".to_owned(),
					KeyError::LockedOut => "Touch ID is locked out.".to_owned(),
					KeyError::NotEnrolled => {
						"Add a fingerprint in System Settings first.".to_owned()
					}
					KeyError::Unavailable => "Touch ID is not available.".to_owned(),
					_ => "Touch ID could not be set up.".to_owned(),
				}));
			}
		}
	}

	/// Delete the Secure Enclave key, best effort.
	pub async fn delete_key() {
		if let Ok(keys) = DeviceKeys::new() {
			let _ = keys.delete(ALIAS).await;
		}
	}
}

#[cfg(not(feature = "ui-preview"))]
fn start_unlock_touch_id(state: &State) {
	#[cfg(all(target_arch = "wasm32", feature = "macos"))]
	leptoskit::guest::spawn(touch_id::unlock(state.clone()));
	#[cfg(not(all(target_arch = "wasm32", feature = "macos")))]
	let _ = state;
}

fn start_set_up_touch_id(state: &State) {
	#[cfg(all(target_arch = "wasm32", feature = "macos", not(feature = "ui-preview")))]
	leptoskit::guest::spawn(touch_id::set_up(state.clone()));
	#[cfg(not(all(target_arch = "wasm32", feature = "macos", not(feature = "ui-preview"))))]
	let _ = state;
}

fn turn_off_touch_id(state: &State) {
	state.send(Command::TouchIdOff);
	delete_touch_id_key();
}

fn delete_touch_id_key() {
	#[cfg(all(target_arch = "wasm32", feature = "macos", not(feature = "ui-preview")))]
	leptoskit::guest::spawn(touch_id::delete_key());
}

fn start_phone_link(state: &State) {
	state.phone_generation.fetch_add(1, Ordering::SeqCst);
	state.phone.set(PhonePanel::Loading);
	state.send(Command::PhoneLink);
}

fn close_phone_link(state: &State) {
	state.phone_generation.fetch_add(1, Ordering::SeqCst);
	state.phone.set(PhonePanel::Closed);
}

/// Apply a `Command::PhoneLink` reply if no newer request or Hide superseded
/// it.
pub fn finish_phone_link(
	phone: RwSignal<PhonePanel>,
	current: &AtomicU64,
	generation: u64,
	reply: Reply,
) {
	if current.load(Ordering::SeqCst) != generation {
		return;
	}
	let panel =
		match reply.data {
			Some(ReplyData::PhoneLink(link)) if reply.ok => PhonePanel::Ready(link),
			_ => {
				PhonePanel::Unavailable(reply.error.unwrap_or_else(|| {
					"whelmo didn't return a pairing link. Try again.".to_owned()
				}))
			}
		};
	phone.set(panel);
}

fn revoke_device(state: &State, id: &str, this_mac: bool) {
	state.send(Command::RevokeDevice {
		device: id.to_owned(),
	});
	if this_mac {
		delete_touch_id_key();
	}
}

/// The foot of the sidebar: whether the vault is open, and the way to lock
/// or unlock it.
fn owner_box(state: &State) -> Element {
	let snapshot = state.snapshot;
	let (unlock, lock) = (state.clone(), state.clone());
	View()
		.class("gap-2")
		.child(Show(
			move || snapshot.with(|s| s.owner.is_none()),
			move || locked_box(&unlock),
		))
		.child(Show(
			move || snapshot.with(|s| s.owner.is_some()),
			move || lock_box(&lock),
		))
}

/// Locked: what Quant is still doing, and the way back in.
fn locked_box(state: &State) -> Element {
	let snapshot = state.snapshot;
	let unlocking = state.unlocking;
	View()
		.class(
			"gap-2 p-3 rounded-xl border border-[#2A2560] bg-[#141134] max-md:items-center \
			 max-md:p-1",
		)
		.child(
			Pressable("Unlock")
				.class(
					"md:hidden w-10 h-10 items-center justify-center rounded-lg hover:bg-[#221E4F]",
				)
				.test_id("unlock-open-compact")
				.on_press(move || unlocking.set(true))
				.child(theme::icon(Icon::Lock, "w-[18px] h-[18px] text-[#C9C3F0]")),
		)
		.child(
			View()
				.class("flex-row items-center gap-2 max-md:hidden")
				.child(theme::icon(Icon::Lock, "w-4 h-4 text-[#C9C3F0]"))
				.child(Text("Locked").class("text-[13px] font-semibold text-[#F4F1FF]")),
		)
		.child(
			Text(move || snapshot.with(locked_detail))
				.class("pb-1 text-[13px] leading-snug text-[#B4AEE0] max-md:hidden")
				.test_id("locked-state"),
		)
		.child(
			Button("Unlock")
				.class(format!("{SECONDARY} max-md:hidden"))
				.test_id("unlock-open")
				.on_press(move || unlocking.set(true)),
		)
}

/// What a locked vault is doing. "Still recording." is only true when a
/// source is actually running; paused, stopped and offline each say so.
fn locked_detail(snapshot: &Snapshot) -> String {
	match &snapshot.link {
		Link::Ready if snapshot.paused => "Capture is paused.".to_owned(),
		Link::Ready if !snapshot.sources.iter().any(|source| source.running) => {
			"Not recording. No source is running.".to_owned()
		}
		Link::Ready => "Still recording.".to_owned(),
		Link::Starting => "Connecting to whelmo…".to_owned(),
		Link::Pending { .. } => "Waiting for the owner to approve this app.".to_owned(),
		Link::Unreachable { .. } => "Offline. Start whelmo to resume.".to_owned(),
		Link::Revoked => "Access revoked. Pair this app again to use it.".to_owned(),
	}
}

/// Unlocked: until when, and the way to lock now.
fn lock_box(state: &State) -> Element {
	let snapshot = state.snapshot;
	// A successful unlock answers the sidebar's prompt. Closing it here means
	// a later automatic re-lock does not reopen a prompt already answered,
	// and no passphrase is left in a field that is no longer on screen.
	if state.unlocking.get_untracked() {
		state.cancel_unlock();
	}
	let state = state.clone();
	let compact = state.clone();
	View()
		.class(
			"gap-2 p-3 rounded-xl border border-[#2A2560] bg-[#141134] max-md:items-center \
			 max-md:p-1",
		)
		.child(
			Pressable("Lock now")
				.class(
					"md:hidden w-10 h-10 items-center justify-center rounded-lg hover:bg-[#221E4F]",
				)
				.test_id("lock-compact")
				.on_press(move || {
					compact.unlocking.set(false);
					compact.send(Command::Lock);
				})
				.child(theme::icon(
					Icon::Shield,
					"w-[18px] h-[18px] text-[#5BE0B3]",
				)),
		)
		.child(
			View()
				.class("flex-row items-center gap-2 max-md:hidden")
				.child(theme::icon(Icon::Shield, "w-4 h-4 text-[#5BE0B3]"))
				.child(Text("Unlocked").class("text-[13px] font-semibold text-[#F4F1FF]")),
		)
		.child(
			Text(move || {
				snapshot.with(|s| {
					s.owner
						.as_ref()
						.map(|o| format!("Locks again at {}", o.until))
						.unwrap_or_default()
				})
			})
			.class("pb-1 text-[13px] leading-snug text-[#B4AEE0] max-md:hidden")
			.test_id("unlocked-until"),
		)
		.child(
			Button("Lock now")
				.class(format!("{SECONDARY} max-md:hidden"))
				.test_id("lock")
				.on_press(move || {
					state.unlocking.set(false);
					state.send(Command::Lock);
				}),
		)
}

#[cfg(feature = "ui-preview")]
fn unlock_form(state: &State) -> Element {
	let state = state.clone();
	View().class("items-center gap-2").child(
		Button("Unlock preview")
			.class(PRIMARY)
			.test_id("unlock")
			.on_press(move || {
				state.send(Command::Unlock {
					passphrase: String::new(),
				});
			}),
	)
}

/// Unlock with the passphrase just typed, from the button or Enter alike.
#[cfg(not(feature = "ui-preview"))]
fn submit_passphrase(state: &State, passphrase: String) {
	if passphrase.is_empty() {
		return;
	}
	state.passphrase.set(String::new());
	state.send(Command::Unlock { passphrase });
}

#[cfg(not(feature = "ui-preview"))]
fn unlock_form(state: &State) -> Element {
	let snapshot = state.snapshot;
	let passphrase = state.passphrase;
	let (submit, enter) = (state.clone(), state.clone());
	let touch = state.clone();
	View()
		.class("gap-3")
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(
					View().class(FIELD_GROW).child(
						PasswordInput()
							.class(INPUT)
							.placeholder("Vault passphrase")
							.accessibility_label("Vault passphrase")
							.test_id("passphrase")
							// The native field shows the committed value, so
							// the edit is bound here: a redraw restores what
							// was typed, and clearing it visibly empties the
							// field the moment it is sent.
							.value(passphrase.get())
							.on_change(move |text: &str| passphrase.set(text.to_owned()))
							.on(NativeEventSlot::Submit, move |event| {
								if let NativeEvent::Submit { value } = event {
									submit_passphrase(&enter, value.clone());
								}
								EventOutcome::Handled
							}),
					),
				)
				.child(
					Button("Unlock")
						.class(
							"px-4 py-2.5 rounded-lg bg-[#5B4BD6] text-white text-[13px] \
							 font-semibold hover:bg-[#6656E0] active:bg-[#4A3BB8]",
						)
						.test_id("unlock")
						.on_press(move || {
							submit_passphrase(&submit, submit.passphrase.get_untracked());
						}),
				),
		)
		.child(Show(
			move || snapshot.with(|s| s.touch_id.device_id.is_some()),
			move || {
				let touch = touch.clone();
				Button("Unlock with Touch ID")
					.class(SECONDARY)
					.test_id("unlock-touch-id")
					.on_press(move || start_unlock_touch_id(&touch))
			},
		))
		.child(
			Text(move || {
				snapshot.with(|s| {
					s.unlock_reason.clone().unwrap_or_else(|| {
						"Your passphrase is kept for this session only, never stored.".to_owned()
					})
				})
			})
			.class("text-xs leading-relaxed text-center text-[#9A93D0]")
			.test_id("unlock-reason"),
		)
}
#[cfg(test)]
mod tests {
	use std::sync::Mutex;

	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;
	use quant_model::Notice;
	use quant_model::OwnerView;
	use quant_model::SourceRow;

	use super::*;

	fn harness(snapshot: Snapshot) -> (WidgetTester, State, Arc<Mutex<Vec<Command>>>) {
		harness_sized(snapshot, 1100.0)
	}

	/// A window taller than the real one, so a test reaches every row.
	fn harness_sized(
		snapshot: Snapshot,
		height: f32,
	) -> (WidgetTester, State, Arc<Mutex<Vec<Command>>>) {
		let sent = Arc::new(Mutex::new(Vec::new()));
		let log = Arc::clone(&sent);
		let state = State::new(Arc::new(move |c| log.lock().unwrap().push(c)));
		state.snapshot.set(snapshot);
		let view = state.clone();
		let tester = WidgetTester::new(move || Screen(view.clone()), 900.0, height).unwrap();
		(tester, state, sent)
	}

	/// The text the field with `test` shows, which is the value a backend
	/// sends with the next Submit after the person typed.
	fn shown(tester: &WidgetTester, test: &str) -> String {
		tester
			.get_by_test_id(test)
			.unwrap()
			.props
			.value
			.clone()
			.unwrap_or_default()
	}

	/// Sends the submit event a backend sends when Enter is pressed in the
	/// field with `test`, carrying what the field shows, then renders the
	/// result.
	fn press_enter(tester: &mut WidgetTester, test: &str) {
		let value = shown(tester, test);
		let mut pending = tester.surface().root().into_iter().collect::<Vec<_>>();
		let field = loop {
			let id = pending.pop().expect("the submitted field");
			if tester.surface().props(id).test_id() == Some(test) {
				break id;
			}
			pending.extend(tester.surface().children(id).iter().rev().copied());
		};
		assert_eq!(
			tester
				.surface()
				.dispatch_event(field, &NativeEvent::Submit { value }),
			EventOutcome::Handled,
		);
		tester.pump();
	}

	fn ready() -> Snapshot {
		Snapshot {
			version: 3,
			headline: "Recording · 2 of 3 sources".into(),
			link: Link::Ready,
			daemon: Some("0.1.0".into()),
			sources: vec![
				SourceRow {
					name: "apps".into(),
					running: true,
					detail: None,
					settings: None,
				},
				SourceRow {
					name: "screen".into(),
					running: false,
					detail: Some("screen recording permission not granted".into()),
					settings: Some(quant_model::Settings::ScreenRecording),
				},
			],
			moments: vec![Moment {
				id: "m1".into(),
				title: "Budget call".into(),
				when: "Today 14:03".into(),
				duration: "15 min".into(),
				snippet: Some("we agreed on Tuesday".into()),
				playable: true,
			}],
			notice: Some(Notice {
				text: "Nothing recorded in that window".into(),
				error: true,
			}),
			opens_at_login: Some(false),
			..Snapshot::default()
		}
	}

	fn unlocked() -> Snapshot {
		Snapshot {
			owner: Some(OwnerView {
				until: "15:42".into(),
				pending: vec![PendingClient {
					id: "c1".into(),
					name: "Claude Code".into(),
					kind: "agent".into(),
					agent: Some(
						"Claude Code (Anthropic) claude-opus-5-5 2.1.0 on mini, operated by Ada"
							.into(),
					),
					code: "K7QD-M2XA".into(),
					requested: vec!["health:summary".into(), "screen:read".into()],
					asked: "Today 14:00".into(),
				}],
				grants: vec![GrantRow {
					id: "g1".into(),
					label: "Phone".into(),
					scopes: vec!["motion:write".into()],
					lookback: "No limit".into(),
					expires: None,
					agent: None,
				}],
				audit: vec![AuditRow {
					seq: 7,
					at: "Today 14:01".into(),
					actor: "owner".into(),
					action: "grant.create".into(),
					target: "c1".into(),
					outcome: "allowed".into(),
					purpose: None,
				}],
				chain_ok: Some(true),
				devices: vec![OwnerDeviceRow {
					id: "owd-1".into(),
					label: "MacBook Touch ID".into(),
					fingerprint: "a1b2c3d4e5f6a7b8".into(),
					last_used: Some("Today 13:30".into()),
				}],
				passphrase_session: true,
				questions: vec![QuestionRow {
					id: "ques_01".into(),
					asker: "Claude Code · Claude Code (Anthropic) on mini".into(),
					asked: "Today 14:05".into(),
					question: "When do I sleep best?".into(),
					purpose: "planning a bedtime routine".into(),
					model: Some("claude-opus-5-5".into()),
					status: "answered".into(),
					answer: Some("After days with a long walk.".into()),
					citations: 2,
					served: "12 records · 3.1 KB".into(),
				}],
			}),
			..ready()
		}
	}

	#[test]
	fn status_shows_sources_and_offers_settings() {
		let (mut tester, _, sent) = harness(ready());
		tester.get_by_text("2 of 3 sources").unwrap();
		tester
			.get_by_text("Nothing recorded in that window")
			.unwrap();
		tester.get_by_test_id("page-title").unwrap();
		tester.get_by_test_id("save-card").unwrap();
		tester.tap(&Finder::test_id("settings-screen")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::OpenSettings {
				pane: quant_model::Settings::ScreenRecording
			}]
		);
	}

	#[test]
	fn the_sidebar_says_what_is_really_happening() {
		let (mut tester, state, _) = harness(ready());
		tester.get_by_label("Recording").unwrap();
		tester.get_by_text("2 of 3 sources").unwrap();

		let mut paused = ready();
		paused.paused = true;
		paused.headline = "Capture paused · take your time".into();
		state.snapshot.set(paused);
		tester.pump();
		tester.get_by_label("Paused").unwrap();
		tester.get_by_text("take your time").unwrap();

		let mut stopped = ready();
		for source in &mut stopped.sources {
			source.running = false;
		}
		state.snapshot.set(stopped);
		tester.pump();
		tester.get_by_label("Not recording").unwrap();

		let mut starting = ready();
		starting.link = Link::Starting;
		starting.headline = String::new();
		state.snapshot.set(starting);
		tester.pump();
		tester.get_by_label("Connecting").unwrap();

		let mut offline = ready();
		offline.link = Link::Unreachable {
			reason: "no daemon".into(),
		};
		state.snapshot.set(offline);
		tester.pump();
		tester.get_by_label("Offline").unwrap();
	}

	#[test]
	fn a_locked_vault_only_says_it_records_while_a_source_runs() {
		let (mut tester, state, _) = harness(ready());
		assert_eq!(
			tester
				.get_by_test_id("locked-state")
				.unwrap()
				.props
				.text
				.as_deref(),
			Some("Still recording.")
		);

		let mut paused = ready();
		paused.paused = true;
		state.snapshot.set(paused);
		tester.pump();
		assert_eq!(
			tester
				.get_by_test_id("locked-state")
				.unwrap()
				.props
				.text
				.as_deref(),
			Some("Capture is paused.")
		);

		let mut offline = ready();
		offline.link = Link::Unreachable {
			reason: "no daemon".into(),
		};
		state.snapshot.set(offline);
		tester.pump();
		assert_eq!(
			tester
				.get_by_test_id("locked-state")
				.unwrap()
				.props
				.text
				.as_deref(),
			Some("Offline. Start whelmo to resume.")
		);
	}

	#[test]
	fn now_clips_the_last_minutes_in_one_tap() {
		let (mut tester, state, sent) = harness(ready());
		tester.get_by_test_id("page-title").unwrap();
		tester.get_by_test_id("save-card").unwrap();
		tester.tap(&Finder::test_id("save-5")).unwrap();
		tester.tap(&Finder::test_id("save-60")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Save { minutes: 5 }, Command::Save { minutes: 60 }]
		);
		tester.tap(&Finder::test_id("all-clips")).unwrap();
		assert_eq!(state.tab.get(), Tab::Moments);
	}

	#[test]
	fn now_says_why_nothing_is_recording_while_paused() {
		let mut snapshot = ready();
		snapshot.paused = true;
		let (mut tester, _, sent) = harness_sized(snapshot, 1600.0);
		tester.get_by_text("Rewind is inactive").unwrap();
		tester
			.get_by_text("Capture is paused. Resume to keep recording.")
			.unwrap();
		assert!(tester.tap(&Finder::test_id("save-5")).is_err());
		// Changing capture needs the vault open: the tap opens the sidebar's
		// unlock prompt instead of queuing a command for a later unlock.
		tester.tap(&Finder::test_id("resume")).unwrap();
		tester.get_by_text("whelmo is locked").unwrap();
		assert!(sent.lock().unwrap().is_empty());
		tester.tap(&Finder::test_id("unlock-cancel")).unwrap();
		assert!(tester.query_by_text("whelmo is locked").unwrap().is_none());
		assert!(sent.lock().unwrap().is_empty());
	}

	#[test]
	fn a_narrow_window_keeps_the_pages_and_the_lock() {
		let (mut tester, state, _) = harness(ready());
		tester.resize(620.0, 780.0).unwrap();
		tester.tap(&Finder::test_id("tab-Clips")).unwrap();
		assert_eq!(state.tab.get(), Tab::Moments);
		tester.tap(&Finder::test_id("unlock-open-compact")).unwrap();
		tester.get_by_text("whelmo is locked").unwrap();
	}

	#[test]
	fn the_passphrase_is_sent_once_and_cleared() {
		let (mut tester, state, sent) = harness(ready());
		tester.tap(&Finder::test_id("unlock-open")).unwrap();
		tester.get_by_text("whelmo is locked").unwrap();
		tester
			.enter_text(&Finder::test_id("passphrase"), "correct horse")
			.unwrap();
		assert_eq!(shown(&tester, "passphrase"), "correct horse");
		tester.tap(&Finder::test_id("unlock")).unwrap();
		assert_eq!(shown(&tester, "passphrase"), "", "the button clears it too");
		// A refusal leaves the page up with an empty field, so pressing the
		// button again cannot send the old passphrase or an empty one.
		state.problem.set(Some("Wrong passphrase.".into()));
		tester.pump();
		assert_eq!(shown(&tester, "passphrase"), "");
		tester.tap(&Finder::test_id("unlock")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Unlock {
				passphrase: "correct horse".into()
			}]
		);
		assert_eq!(state.passphrase.get(), "");
	}

	#[test]
	fn the_sidebar_unlock_can_be_cancelled_without_leaving_the_tab() {
		let (mut tester, state, sent) = harness(ready());
		tester.tap(&Finder::test_id("unlock-open")).unwrap();
		tester
			.enter_text(&Finder::test_id("passphrase"), "half typed")
			.unwrap();
		tester.tap(&Finder::test_id("unlock-cancel")).unwrap();
		assert!(tester.query_by_text("whelmo is locked").unwrap().is_none());
		assert_eq!(state.tab.get(), Tab::Status);
		assert!(!state.unlocking.get());
		assert_eq!(state.passphrase.get(), "");
		assert!(sent.lock().unwrap().is_empty());
	}

	#[test]
	fn moving_to_a_page_answers_the_sidebar_unlock_prompt() {
		let (mut tester, state, _) = harness(ready());
		tester.tap(&Finder::test_id("unlock-open")).unwrap();
		tester
			.enter_text(&Finder::test_id("passphrase"), "half typed")
			.unwrap();
		tester.tap(&Finder::test_id("tab-Clips")).unwrap();
		assert_eq!(state.tab.get(), Tab::Moments);
		assert!(tester.query_by_text("whelmo is locked").unwrap().is_none());
		assert!(!state.unlocking.get());
		assert_eq!(state.passphrase.get(), "");

		// A later re-lock does not reopen a prompt the owner has left.
		state.snapshot.set(unlocked());
		tester.pump();
		state.snapshot.set(ready());
		tester.pump();
		assert!(tester.query_by_text("whelmo is locked").unwrap().is_none());
	}

	#[test]
	fn a_successful_unlock_closes_the_sidebar_prompt_for_later_locks() {
		let (mut tester, state, _) = harness(ready());
		tester.tap(&Finder::test_id("unlock-open")).unwrap();
		tester
			.enter_text(&Finder::test_id("passphrase"), "correct horse")
			.unwrap();
		state.snapshot.set(unlocked());
		tester.pump();
		assert!(!state.unlocking.get());
		assert_eq!(state.passphrase.get(), "");

		state.snapshot.set(ready());
		tester.pump();
		assert!(tester.query_by_text("whelmo is locked").unwrap().is_none());
	}

	#[test]
	fn a_closed_notice_stays_closed_until_the_service_reports_another() {
		let (mut tester, state, _) = harness(ready());
		let notice = tester.get_by_test_id("notice").unwrap();
		assert_eq!(notice.props.aria().role, Some(Role::Alert));
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);

		// An unrelated snapshot refresh does not bring a closed notice back.
		let mut next = ready();
		next.version += 1;
		state.apply_snapshot(next);
		tester.pump();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);

		// A command is not news on its own, so the notice stays closed until
		// the service answers: every History search sends one.
		state.send(Command::Pause { minutes: None });
		tester.pump();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);
		state.send(Command::History(quant_model::HistoryQuery::default()));
		tester.pump();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);
	}

	#[test]
	fn a_notice_that_cleared_or_changed_makes_the_same_words_new_again() {
		let (mut tester, state, _) = harness(ready());
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();

		// A different notice replaces the closed one.
		state.apply_snapshot(Snapshot {
			version: 4,
			notice: Some(Notice {
				text: "Saved the last minute.".into(),
				error: false,
			}),
			..ready()
		});
		tester.pump();
		tester.get_by_text("Saved the last minute.").unwrap();

		// The old words coming back are a new notice, not the closed one.
		state.apply_snapshot(Snapshot {
			version: 5,
			..ready()
		});
		tester.pump();
		tester
			.get_by_text("Nothing recorded in that window")
			.unwrap();

		// A notice that clears is replaced too, so it can report the same
		// words again later.
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		state.apply_snapshot(Snapshot {
			version: 6,
			notice: None,
			..ready()
		});
		tester.pump();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);
		state.apply_snapshot(Snapshot {
			version: 7,
			..ready()
		});
		tester.pump();
		tester
			.get_by_text("Nothing recorded in that window")
			.unwrap();
	}

	#[test]
	fn a_plain_notice_is_a_status_and_a_failed_command_is_an_alert() {
		let (mut tester, state, _) = harness(ready());
		state.snapshot.set(Snapshot {
			notice: Some(Notice {
				text: "Saved the last minute.".into(),
				error: false,
			}),
			..ready()
		});
		tester.pump();
		assert_eq!(
			tester.get_by_test_id("notice").unwrap().props.aria().role,
			Some(Role::Status)
		);
		// The row carries no role of its own: an `Alert` or `Status` row is a
		// single accessibility element with no children, which would take the
		// Dismiss button out of reach.
		assert!(
			tester
				.get_by_test_id("notice-banner")
				.unwrap()
				.props
				.aria()
				.role
				.is_none()
		);

		state.problem.set(Some("Wrong passphrase.".into()));
		tester.pump();
		assert_eq!(
			tester.get_by_test_id("notice").unwrap().props.aria().role,
			Some(Role::Alert)
		);
		tester.get_by_text("Wrong passphrase.").unwrap();
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		assert!(tester.query_by_text("Wrong passphrase.").unwrap().is_none());

		state.send(Command::Lock);
		state.problem.set(Some("Wrong passphrase.".into()));
		tester.pump();
		tester.get_by_text("Wrong passphrase.").unwrap();
	}

	#[test]
	fn a_command_failure_shows_even_when_the_same_service_notice_was_closed() {
		let (mut tester, state, _) = harness(ready());
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);

		// The command itself does not bring the closed notice back.
		state.send(Command::Pause { minutes: None });
		tester.pump();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);

		// The failure it reports is new information, even though the closed
		// service notice used the same words.
		state
			.problem
			.set(Some("Nothing recorded in that window".into()));
		tester.pump();
		assert_eq!(
			tester.get_by_test_id("notice").unwrap().props.aria().role,
			Some(Role::Alert)
		);
		tester
			.get_by_text("Nothing recorded in that window")
			.unwrap();

		// Closing the failure leaves the service's notice closed.
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);
	}

	#[test]
	fn closing_a_failure_closes_the_service_notice_with_the_same_words() {
		let (mut tester, state, _) = harness(ready());
		state
			.problem
			.set(Some("Nothing recorded in that window".into()));
		tester.pump();

		// The failure and the service's notice say the same words, so one
		// Dismiss closes both and the notice does not take the failure's
		// place.
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		tester.pump();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);

		// An unrelated refresh keeps both closed.
		state.apply_snapshot(Snapshot {
			version: 8,
			..ready()
		});
		tester.pump();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);
	}

	#[test]
	fn closing_a_failure_leaves_a_different_closed_notice_closed() {
		let (mut tester, state, _) = harness(ready());
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		state.problem.set(Some("Wrong passphrase.".into()));
		tester.pump();
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		tester.pump();

		// The failure said something else, so closing it must not reopen the
		// service notice the owner closed before it.
		state.apply_snapshot(Snapshot {
			version: 8,
			..ready()
		});
		tester.pump();
		assert!(
			tester
				.query_by_text("Nothing recorded in that window")
				.unwrap()
				.is_none()
		);
	}

	#[test]
	fn the_same_words_reporting_differently_are_a_new_notice() {
		let (mut tester, state, _) = harness(ready());
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();

		// The words repeat, but a notice that now reads as a success is not
		// the failure the owner closed.
		state.apply_snapshot(Snapshot {
			version: 4,
			notice: Some(Notice {
				text: "Nothing recorded in that window".into(),
				error: false,
			}),
			..ready()
		});
		tester.pump();
		assert_eq!(
			tester.get_by_test_id("notice").unwrap().props.aria().role,
			Some(Role::Status)
		);
	}

	#[test]
	fn a_new_clip_makes_a_repeated_success_confirmation_new_again() {
		let (mut tester, state, _) = harness(ready());
		let saved = Snapshot {
			version: 4,
			notice: Some(Notice {
				text: "Saved the last minute.".into(),
				error: false,
			}),
			..ready()
		};
		state.apply_snapshot(saved.clone());
		tester.pump();
		tester.tap(&Finder::test_id("notice-dismiss")).unwrap();
		assert!(
			tester
				.query_by_text("Saved the last minute.")
				.unwrap()
				.is_none()
		);

		// A refresh with nothing new keeps the confirmation closed.
		let mut refresh = saved.clone();
		refresh.version = 5;
		state.apply_snapshot(refresh);
		tester.pump();
		assert!(
			tester
				.query_by_text("Saved the last minute.")
				.unwrap()
				.is_none()
		);

		// A clip saved just now leads the list with a new id, even though it
		// reads exactly like the one before, so the confirmation is news.
		let mut fresh = saved;
		fresh.version = 6;
		let earlier = fresh.moments[0].clone();
		fresh.moments.insert(
			0,
			Moment {
				id: "m2".into(),
				..earlier
			},
		);
		state.apply_snapshot(fresh);
		tester.pump();
		tester.get_by_text("Saved the last minute.").unwrap();
	}

	fn history_view(query: quant_model::HistoryQuery) -> quant_model::HistoryView {
		use quant_model::HistoryKind;
		use quant_model::HistoryRow;
		quant_model::HistoryView {
			query,
			day_label: "Today".into(),
			rows: vec![
				HistoryRow {
					ids: vec!["rec-call".into()],
					kind: HistoryKind::Call,
					title: "Call on Zoom".into(),
					time: "14:05".into(),
					duration: Some("25 min".into()),
					text: Some("we ship on friday".into()),
					source: None,
					hour: 14,
					play: Some("rec-clip".into()),
					badge: Some("Recorded".into()),
				},
				HistoryRow {
					ids: vec!["rec-s1".into(), "rec-s2".into()],
					kind: HistoryKind::Screen,
					title: "Safari · 2 screenshots".into(),
					time: "13:02 – 13:10".into(),
					duration: None,
					text: Some("Quarterly budget".into()),
					source: None,
					hour: 13,
					play: None,
					badge: None,
				},
			],
			hours: (0..15).map(|h| if h >= 13 { 4 } else { 0 }).collect(),
			truncated: false,
			total: 1204,
		}
	}

	fn answer(state: &State) {
		let query = state.history.get_untracked().query;
		finish_history(
			state.history,
			Reply {
				ok: true,
				error: None,
				data: Some(ReplyData::History(history_view(query))),
			},
		);
	}

	#[test]
	fn calls_follow_a_quote_into_searchable_speech_and_drop_late_replies_on_lock() {
		let (mut tester, state, sent) = harness(ready());
		tester.tap(&Finder::test_id("tab-Calls")).unwrap();
		assert!(sent.lock().unwrap().is_empty());
		state.apply_snapshot(unlocked());
		tester.pump();
		assert_eq!(sent.lock().unwrap().as_slice(), [Command::Calls]);
		let reply = |data| {
			Reply {
				ok: true,
				data: Some(data),
				error: None,
			}
		};
		finish_calls(
			state.calls,
			CallPanel::generation(state.calls),
			reply(ReplyData::Calls(
				history_view(quant_model::HistoryQuery::default()).rows,
			)),
		);
		tester.pump();
		tester.tap(&Finder::test_id("call-open-rec-call")).unwrap();
		assert_eq!(
			sent.lock().unwrap().last(),
			Some(&Command::CallNotes {
				id: "rec-call".into()
			})
		);
		let notes = ReplyData::CallNotes(quant_model::CallNotes {
			provider: "Zoom".into(),
			transcript: "Hi. One. Two. Three. Four. Five. We decided to ship on Friday.".into(),
			cues: vec![("00:19".into(), "Hand raised".into())],
			..Default::default()
		});
		finish_calls(
			state.calls,
			CallPanel::generation(state.calls),
			reply(notes.clone()),
		);
		tester.pump();
		tester.tap(&Finder::test_id("quote-6")).unwrap();
		tester.get_by_test_id("passage-6").unwrap();
		tester.tap(&Finder::test_id("call-prev")).unwrap();
		tester.get_by_test_id("passage-0").unwrap();
		tester
			.enter_text(&Finder::test_id("call-search"), "FRIDAY")
			.unwrap();
		assert_eq!(shown(&tester, "call-search"), "FRIDAY");
		tester.get_by_test_id("passage-6").unwrap();
		assert!(tester.query_by_test_id("passage-0").unwrap().is_none());
		tester.tap(&Finder::test_id("call-Context")).unwrap();
		tester.get_by_text("Hand raised").unwrap();
		tester.tap(&Finder::test_id("calls-refresh")).unwrap();
		let old = CallPanel::generation(state.calls);
		state.apply_snapshot(ready());
		tester.pump();
		state.apply_snapshot(unlocked());
		tester.pump();
		finish_calls(state.calls, old, reply(notes));
		tester.pump();
		assert!(tester.query_by_test_id("quote-6").unwrap().is_none());
	}

	#[test]
	fn history_is_locked_until_the_owner_unlocks() {
		let (mut tester, _, sent) = harness(ready());
		tester.tap(&Finder::test_id("tab-History")).unwrap();
		tester
			.get_by_text(
				"Your history is private, even from this window. Unlock to see what whelmo \
				 captured and delete any of it.",
			)
			.unwrap();
		assert!(
			sent.lock().unwrap().is_empty(),
			"nothing is fetched while locked"
		);
	}

	#[test]
	fn history_lists_a_day_and_deletes_a_row_after_asking() {
		let (mut tester, state, sent) = harness_sized(unlocked(), 1600.0);
		tester.tap(&Finder::test_id("tab-History")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::History(quant_model::HistoryQuery::default())]
		);
		answer(&state);
		tester.pump();
		tester.get_by_text("Call on Zoom").unwrap();
		tester.get_by_text("14:05 · 25 min · audio kept").unwrap();
		tester.get_by_text("1,204 items").unwrap();
		tester.get_by_text("Safari · 2 screenshots").unwrap();

		sent.lock().unwrap().clear();
		tester.tap(&Finder::test_id("forget-rec-s1")).unwrap();
		assert!(sent.lock().unwrap().is_empty(), "the first tap only asks");
		tester.get_by_text("Delete all 2 for good?").unwrap();
		tester
			.tap(&Finder::test_id("forget-confirm-rec-s1"))
			.unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Forget {
				ids: vec!["rec-s1".into(), "rec-s2".into()]
			}]
		);
	}

	#[test]
	fn history_search_keeps_the_typed_words_when_a_reply_rebuilds() {
		let (mut tester, state, _) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-History")).unwrap();
		answer(&state);
		tester.pump();
		tester
			.enter_text(&Finder::test_id("history-search"), "budget")
			.unwrap();
		let typed = state.history.get_untracked().query.search;
		assert_eq!(typed, "budget", "typing asks for the words");
		answer(&state);
		tester.pump();
		assert_eq!(
			tester
				.get_by_test_id("history-search")
				.unwrap()
				.props
				.value
				.as_deref(),
			Some(typed.as_str()),
			"the field still shows the words that were typed"
		);
	}

	#[test]
	fn history_keep_cancels_a_delete() {
		let (mut tester, state, sent) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-History")).unwrap();
		answer(&state);
		tester.pump();
		sent.lock().unwrap().clear();
		tester.tap(&Finder::test_id("forget-recent-15")).unwrap();
		tester
			.get_by_text("Delete everything from the last 15 minutes, on every device?")
			.unwrap();
		tester.tap(&Finder::test_id("history-recent-keep")).unwrap();
		assert!(sent.lock().unwrap().is_empty());
		tester.tap(&Finder::test_id("forget-recent-60")).unwrap();
		tester
			.tap(&Finder::test_id("history-recent-confirm"))
			.unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::ForgetSpan(quant_model::Span::Recent {
				minutes: 60
			})]
		);
	}

	#[test]
	fn history_filters_hours_and_days() {
		let (mut tester, state, sent) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-History")).unwrap();
		answer(&state);
		tester.pump();
		sent.lock().unwrap().clear();

		tester
			.tap(&Finder::test_id("history-filter-Calls"))
			.unwrap();
		answer(&state);
		tester.pump();
		tester.tap(&Finder::test_id("history-hour-13")).unwrap();
		answer(&state);
		tester.pump();
		tester.get_by_text("13:00 – 14:00").unwrap();
		tester.tap(&Finder::test_id("history-delete-hour")).unwrap();
		tester
			.tap(&Finder::test_id("history-hour-confirm"))
			.unwrap();
		tester.tap(&Finder::test_id("history-older")).unwrap();
		let sent = sent.lock().unwrap();
		let calls = quant_model::HistoryQuery {
			filter: quant_model::HistoryFilter::Calls,
			..Default::default()
		};
		let hour = quant_model::HistoryQuery {
			hour: Some(13),
			..calls.clone()
		};
		assert_eq!(
			sent.as_slice(),
			[
				Command::History(calls.clone()),
				Command::History(hour),
				Command::ForgetSpan(quant_model::Span::Day {
					day: 0,
					hour: Some(13)
				}),
				Command::History(quant_model::HistoryQuery { day: 1, ..calls }),
			]
		);
	}

	#[test]
	fn locking_drops_the_history_from_memory() {
		let (mut tester, state, _) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-History")).unwrap();
		answer(&state);
		tester.pump();
		tester.get_by_text("Call on Zoom").unwrap();
		state.snapshot.set(ready());
		tester.pump();
		assert!(tester.get_by_text("Call on Zoom").is_err());
		assert_eq!(state.history.get_untracked(), HistoryPanel::default());
	}

	#[test]
	fn history_plays_a_recorded_call() {
		let (mut tester, state, sent) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-History")).unwrap();
		answer(&state);
		tester.pump();
		tester.get_by_text("14:05 · 25 min · audio kept").unwrap();
		sent.lock().unwrap().clear();
		tester
			.tap(&Finder::test_id("history-play-rec-call"))
			.unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Play {
				id: "rec-clip".into()
			}]
		);
	}

	fn capture_settings() -> quant_model::CaptureSettings {
		use quant_model::AppChoice;
		quant_model::CaptureSettings {
			rewind: true,
			calls_only: false,
			rewind_hours: 24,
			rewind_mic: true,
			rewind_system: true,
			listener: false,
			calls: true,
			keep_calls: true,
			call_browsers: true,
			screen: true,
			screen_every_secs: 10,
			screen_hours: None,
			skip_private: true,
			excluded: vec![AppChoice {
				id: "com.1password.*".into(),
				name: "1Password".into(),
			}],
			recent: vec![AppChoice {
				id: "com.apple.Notes".into(),
				name: "Notes".into(),
			}],
		}
	}

	fn settle_capture(state: &State, settings: quant_model::CaptureSettings) {
		finish_capture(
			state.capture,
			Reply {
				ok: true,
				error: None,
				data: Some(ReplyData::Capture(settings)),
			},
		);
	}

	#[test]
	fn capture_settings_need_the_owner() {
		let (mut tester, _, sent) = harness(ready());
		tester.tap(&Finder::test_id("tab-Capture")).unwrap();
		tester
			.get_by_text(
				"Unlock to choose what whelmo captures: the listener, calls, screenshots, and the \
				 apps it never records.",
			)
			.unwrap();
		assert!(sent.lock().unwrap().is_empty());
	}

	#[test]
	fn capture_switches_send_one_change_each() {
		use quant_model::CaptureChange;
		let (mut tester, state, sent) = harness_sized(unlocked(), 2400.0);
		tester.tap(&Finder::test_id("tab-Capture")).unwrap();
		assert_eq!(sent.lock().unwrap().as_slice(), [Command::CaptureSettings]);
		tester.get_by_text("Reading your settings…").unwrap();
		settle_capture(&state, capture_settings());
		tester.pump();
		tester
			.get_by_text("Keep call audio and a transcript")
			.unwrap();
		tester.get_by_text("Before you record a call").unwrap();
		tester.get_by_text("1Password").unwrap();

		sent.lock().unwrap().clear();
		tester.tap(&Finder::test_id("capture-calls-only")).unwrap();
		tester.tap(&Finder::test_id("capture-listener")).unwrap();
		tester.tap(&Finder::test_id("capture-keep-calls")).unwrap();
		tester.tap(&Finder::test_id("capture-every-30")).unwrap();
		tester
			.tap(&Finder::test_id("capture-exclude-com.apple.Notes"))
			.unwrap();
		tester
			.tap(&Finder::test_id("capture-include-com.1password.*"))
			.unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[
				Command::ChangeCapture(CaptureChange::CallsOnly { on: true }),
				Command::ChangeCapture(CaptureChange::Listener { on: true }),
				Command::ChangeCapture(CaptureChange::KeepCalls { on: false }),
				Command::ChangeCapture(CaptureChange::ScreenEvery { secs: 30 }),
				Command::ChangeCapture(CaptureChange::Exclude {
					app: "com.apple.Notes".into()
				}),
				Command::ChangeCapture(CaptureChange::Include {
					app: "com.1password.*".into()
				}),
			]
		);
	}

	#[test]
	fn capture_hours_step_an_hour_at_a_time() {
		use quant_model::CaptureChange;
		use quant_model::ScreenHours;
		let (mut tester, state, sent) = harness_sized(unlocked(), 2400.0);
		tester.tap(&Finder::test_id("tab-Capture")).unwrap();
		settle_capture(&state, capture_settings());
		tester.pump();
		sent.lock().unwrap().clear();
		tester.tap(&Finder::test_id("capture-hours-set")).unwrap();
		assert_eq!(
			sent.lock().unwrap().last(),
			Some(&Command::ChangeCapture(CaptureChange::ScreenHours {
				hours: Some(ScreenHours::default())
			}))
		);
		settle_capture(
			&state,
			quant_model::CaptureSettings {
				screen_hours: Some(ScreenHours::default()),
				..capture_settings()
			},
		);
		tester.pump();
		tester.get_by_text("09:00").unwrap();
		tester.get_by_text("18:00").unwrap();
		tester
			.tap(&Finder::test_id("capture-from-earlier"))
			.unwrap();
		tester.tap(&Finder::test_id("capture-to-later")).unwrap();
		tester.tap(&Finder::test_id("capture-weekdays")).unwrap();
		let sent = sent.lock().unwrap();
		assert_eq!(
			&sent[sent.len() - 3..],
			[
				Command::ChangeCapture(CaptureChange::ScreenHours {
					hours: Some(ScreenHours {
						from: 8,
						to: 18,
						weekdays: true
					})
				}),
				Command::ChangeCapture(CaptureChange::ScreenHours {
					hours: Some(ScreenHours {
						from: 9,
						to: 19,
						weekdays: true
					})
				}),
				Command::ChangeCapture(CaptureChange::ScreenHours {
					hours: Some(ScreenHours {
						from: 9,
						to: 18,
						weekdays: false
					})
				}),
			]
		);
	}

	#[test]
	fn capture_adds_an_app_by_enter_and_clears_the_field() {
		use quant_model::CaptureChange;
		let (mut tester, state, sent) = harness_sized(unlocked(), 2400.0);
		tester.tap(&Finder::test_id("tab-Capture")).unwrap();
		settle_capture(&state, capture_settings());
		tester.pump();
		sent.lock().unwrap().clear();
		tester.tap(&Finder::test_id("capture-add-app-go")).unwrap();
		assert!(
			sent.lock().unwrap().is_empty(),
			"nothing typed, nothing sent"
		);
		tester
			.enter_text(&Finder::test_id("capture-add-app"), "com.apple.MobileSMS")
			.unwrap();
		assert_eq!(
			shown(&tester, "capture-add-app"),
			"com.apple.MobileSMS",
			"the field commits the draft so a redraw restores it"
		);
		// A reply that redraws the settings above keeps the draft on screen.
		let mut panel = state.capture.get_untracked();
		panel.busy = true;
		state.capture.set(panel);
		tester.pump();
		assert_eq!(shown(&tester, "capture-add-app"), "com.apple.MobileSMS");
		press_enter(&mut tester, "capture-add-app");
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::ChangeCapture(CaptureChange::Exclude {
				app: "com.apple.MobileSMS".into()
			})]
		);
		assert_eq!(
			shown(&tester, "capture-add-app"),
			"",
			"the submitted field is visibly empty"
		);
		// Enter again with the field empty sends no second exclusion.
		press_enter(&mut tester, "capture-add-app");
		assert_eq!(sent.lock().unwrap().len(), 1);
		assert_eq!(state.capture.get_untracked().typed, "");
		// Locking forgets the settings and what was typed.
		state.snapshot.set(ready());
		tester.pump();
		assert_eq!(state.capture.get_untracked(), CapturePanel::default());
	}

	#[test]
	fn drive_requires_unlock_connection_and_individual_selection() {
		use quant_model::DriveAction;
		let (mut tester, state, sent) = harness(ready());
		tester.tap(&Finder::test_id("tab-Clips")).unwrap();
		assert!(tester.get_by_text("Connect Google Drive").is_err());
		state.snapshot.set(unlocked());
		tester.pump();
		tester.tap(&Finder::test_id("drive-connect")).unwrap();
		assert!(tester.get_by_text("Back up original to Drive").is_err());
		let mut snap = unlocked();
		snap.drive.connected = true;
		state.snapshot.set(snap.clone());
		tester.pump();
		tester.tap(&Finder::test_id("drive-m1")).unwrap();
		snap.drive
			.clips
			.insert("m1".into(), quant_model::BackupStatus::Verified);
		state.snapshot.set(snap.clone());
		tester.pump();
		tester.get_by_text("Verified previously").unwrap();
		tester.tap(&Finder::test_id("drive-recheck-m1")).unwrap();
		snap.drive
			.clips
			.insert("m1".into(), quant_model::BackupStatus::Confirmed);
		state.snapshot.set(snap.clone());
		tester.pump();
		tester.get_by_text("Matched at last check").unwrap();
		tester.tap(&Finder::test_id("drive-recheck-m1")).unwrap();
		snap.drive
			.clips
			.insert("m1".into(), quant_model::BackupStatus::Unconfirmed);
		state.snapshot.set(snap);
		tester.pump();
		tester.get_by_text("Could not confirm backup").unwrap();
		assert!(tester.get_by_text("Matched at last check").is_err());
		assert!(tester.get_by_text("Back up original to Drive").is_err());
		tester.tap(&Finder::test_id("drive-period")).unwrap();
		tester.tap(&Finder::test_id("drive-stop")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[
				Command::Drive(DriveAction::Connect),
				Command::Drive(DriveAction::Backup { id: "m1".into() }),
				Command::Drive(DriveAction::Recheck { id: "m1".into() }),
				Command::Drive(DriveAction::Recheck { id: "m1".into() }),
				Command::Drive(DriveAction::Retention { short: true }),
				Command::Drive(DriveAction::Disconnect)
			]
		);
	}

	#[test]
	fn moments_save_play_and_rename() {
		let (mut tester, _, sent) = harness(ready());
		tester.tap(&Finder::test_id("tab-Clips")).unwrap();
		// What was said stays hidden while the vault is locked.
		assert!(tester.get_by_text("“we agreed on Tuesday”").is_err());
		tester.tap(&Finder::test_id("save-15")).unwrap();
		tester.tap(&Finder::test_id("play-m1")).unwrap();
		tester.tap(&Finder::test_id("rename-m1")).unwrap();
		tester
			.enter_text(&Finder::test_id("rename-title"), "Budget agreed")
			.unwrap();
		assert_eq!(shown(&tester, "rename-title"), "Budget agreed");
		tester.tap(&Finder::test_id("rename-save")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[
				Command::Save { minutes: 15 },
				Command::Play { id: "m1".into() },
				Command::Rename {
					id: "m1".into(),
					title: "Budget agreed".into()
				},
			]
		);
	}

	#[test]
	fn agents_approve_with_the_ticked_scopes() {
		let (mut tester, _, sent) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-Agents")).unwrap();
		tester.get_by_text("Claude Code").unwrap();
		tester.get_by_text("Text on your screen, in full").unwrap();
		tester.tap(&Finder::test_id("scope-screen:read")).unwrap();
		// Health was asked for by name, so its tick above decides it; places
		// can still be hidden from inside a summary.
		assert!(tester.get_by_test_id("deny-health").is_err());
		tester.tap(&Finder::test_id("deny-location")).unwrap();
		tester.tap(&Finder::text("30 days")).unwrap();
		// Approve waits for the owner to check the pairing code.
		assert!(tester.tap(&Finder::test_id("approve-K7QD-M2XA")).is_err());
		tester.tap(&Finder::test_id("match-K7QD-M2XA")).unwrap();
		tester.tap(&Finder::test_id("approve-K7QD-M2XA")).unwrap();
		tester.tap(&Finder::test_id("revoke-Phone")).unwrap();
		tester
			.tap(&Finder::test_id("revoke-confirm-Phone"))
			.unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[
				Command::Approve {
					client: "c1".into(),
					scopes: vec!["health:summary".into()],
					lookback_hours: Some(720),
					deny_classes: vec!["location".into()],
				},
				Command::Revoke { grant: "g1".into() },
			]
		);
	}

	#[test]
	fn locked_sections_ask_for_the_passphrase() {
		let (mut tester, ..) = harness(ready());
		tester.tap(&Finder::test_id("tab-Agents")).unwrap();
		tester
			.get_by_text("Unlock to see and approve agents.")
			.unwrap();
		tester.tap(&Finder::test_id("tab-Questions")).unwrap();
		tester
			.get_by_text("Unlock to read what agents asked.")
			.unwrap();
		tester.tap(&Finder::test_id("tab-Audit")).unwrap();
		tester.get_by_text("Unlock to read the audit log.").unwrap();
	}

	#[test]
	fn questions_show_purpose_answer_and_what_was_served() {
		let (mut tester, ..) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-Questions")).unwrap();
		tester.get_by_text("When do I sleep best?").unwrap();
		tester.get_by_text("Planning a bedtime routine").unwrap();
		tester.get_by_text("After days with a long walk.").unwrap();
		tester
			.get_by_text("Looked at 12 records · used 2 in its answer")
			.unwrap();
		tester.get_by_text("Today 14:05").unwrap();
		tester.get_by_text("Answered").unwrap();
	}

	#[test]
	fn no_questions_says_what_will_show() {
		let mut snapshot = unlocked();
		if let Some(owner) = snapshot.owner.as_mut() {
			owner.questions.clear();
		}
		let (mut tester, ..) = harness(snapshot);
		tester.tap(&Finder::test_id("tab-Questions")).unwrap();
		tester.find(&Finder::test_id("questions-empty")).unwrap();
	}

	#[test]
	fn audit_shows_the_chain_and_entries() {
		let (mut tester, ..) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-Audit")).unwrap();
		tester.get_by_text("✓ Verified, nothing altered").unwrap();
		tester.get_by_text("Approved an agent · c1").unwrap();
		tester.get_by_text("Locks again at 15:42").unwrap();
	}

	#[test]
	fn touch_id_unlock_appears_once_set_up() {
		let mut snapshot = ready();
		snapshot.touch_id.device_id = Some("owd-1".into());
		let (mut tester, ..) = harness(snapshot);
		tester.tap(&Finder::test_id("tab-Agents")).unwrap();
		tester.get_by_test_id("unlock-touch-id").unwrap();
	}

	#[test]
	fn devices_offer_set_up_and_list_devices() {
		let (mut tester, state, ..) = harness(unlocked());
		state.touch_id.set(TouchIdAvailability {
			available: true,
			reason: None,
		});
		tester.tap(&Finder::test_id("tab-Devices")).unwrap();
		tester.get_by_text("Set up Touch ID").unwrap();
		tester.get_by_text("MacBook Touch ID").unwrap();
		tester
			.get_by_text("Last used Today 13:30 · key a1b2c3d4e5f6a7b8")
			.unwrap();
	}

	#[test]
	fn the_locked_devices_card_offers_an_inline_unlock() {
		let (mut tester, state, _) = harness(ready());
		tester.tap(&Finder::test_id("tab-Devices")).unwrap();
		tester
			.get_by_text("Unlock to manage owner devices.")
			.unwrap();
		tester.tap(&Finder::test_id("devices-unlock")).unwrap();
		tester.get_by_text("whelmo is locked").unwrap();
		tester.tap(&Finder::test_id("unlock-cancel")).unwrap();
		assert_eq!(state.tab.get(), Tab::Devices);
		tester.get_by_text("Connect a phone").unwrap();
	}

	#[test]
	fn touch_id_turn_off_and_revoke_send_commands() {
		let mut snapshot = unlocked();
		snapshot.touch_id.device_id = Some("owd-1".into());
		let (mut tester, state, sent) = harness(snapshot);
		state.touch_id.set(TouchIdAvailability {
			available: true,
			reason: None,
		});
		tester.tap(&Finder::test_id("tab-Devices")).unwrap();
		tester.tap(&Finder::test_id("touch-id-off")).unwrap();
		tester.tap(&Finder::test_id("revoke-device-owd-1")).unwrap();
		tester
			.tap(&Finder::test_id("revoke-device-confirm-owd-1"))
			.unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[
				Command::TouchIdOff,
				Command::RevokeDevice {
					device: "owd-1".into()
				},
			]
		);
	}

	#[test]
	fn touch_id_without_hardware_shows_why() {
		let (mut tester, state, ..) = harness(unlocked());
		state.touch_id.set(TouchIdAvailability {
			available: false,
			reason: Some("This Mac has no Touch ID sensor.".into()),
		});
		tester.tap(&Finder::test_id("tab-Devices")).unwrap();
		tester
			.get_by_text("This Mac has no Touch ID sensor.")
			.unwrap();
	}

	fn phone() -> PhoneLink {
		PhoneLink {
			link: "quant://link?addr=192.168.1.4:7717&fp=abc123&vault=v1".into(),
			qr: Some(PhoneQr {
				side: 29,
				path: "M4 4h7v1h-7ZM4 5h1v5h-1ZM10 5h1v5h-1ZM4 10h7v1h-7Z".into(),
			}),
		}
	}

	fn desktop_harness(snapshot: Snapshot) -> (WidgetTester, State, Arc<Mutex<Vec<Command>>>) {
		let (mut tester, state, sent) = harness(snapshot);
		// Match `[targets.desktop.native]` in `leptoskit.toml`.
		tester.resize(620.0, 780.0).unwrap();
		(tester, state, sent)
	}

	#[test]
	fn connect_a_phone_works_at_the_real_desktop_viewport() {
		let (mut tester, state, sent) = desktop_harness(ready());
		tester.tap(&Finder::test_id("tab-Devices")).unwrap();
		tester.tap(&Finder::test_id("connect-phone")).unwrap();
		assert_eq!(state.phone.get(), PhonePanel::Loading);
		assert_eq!(sent.lock().unwrap().as_slice(), [Command::PhoneLink]);
		tester.get_by_test_id("phone-loading").unwrap();

		let generation = state.phone_generation();
		finish_phone_link(
			state.phone,
			&state.phone_generation,
			generation,
			Reply {
				ok: true,
				error: None,
				data: Some(ReplyData::PhoneLink(phone())),
			},
		);
		tester.pump();

		let field = tester.get_by_test_id("phone-link").unwrap();
		assert_eq!(
			field.props.value.as_deref(),
			Some("quant://link?addr=192.168.1.4:7717&fp=abc123&vault=v1")
		);
		assert_eq!(field.props.read_only, Some(true));
		assert!(field.frame.width > 0.0 && field.frame.width <= 620.0);
		tester.get_by_text(PHONE_SCAN).unwrap();
		tester.get_by_text(PHONE_FALLBACK).unwrap();
		tester.get_by_text(PHONE_APPROVE).unwrap();

		let qr = tester.get_by_test_id("phone-qr").unwrap();
		let drawing = qr.props.drawing.as_ref().unwrap();
		assert_eq!(drawing.view_box().width(), 29.0);
		assert_eq!(drawing.view_box().height(), 29.0);
		// White background + single compound black module path.
		assert_eq!(drawing.paths().len(), 2);
		// Whole points per module: 29 * 5 = 145, fitting the 620x780 window.
		assert_eq!(qr.frame.width, 145.0);
		assert_eq!(qr.frame.height, 145.0);
		assert!(qr.frame.y + qr.frame.height < 780.0);

		tester.tap(&Finder::test_id("phone-hide")).unwrap();
		assert_eq!(state.phone.get(), PhonePanel::Closed);
	}

	#[test]
	fn missing_or_unrenderable_qr_omits_camera_instructions() {
		let (mut tester, state, _) = desktop_harness(ready());
		tester.tap(&Finder::test_id("tab-Devices")).unwrap();
		state.phone.set(PhonePanel::Ready(PhoneLink {
			link: "quant://link?addr=192.168.1.4:7717&fp=abc123&vault=v1".into(),
			qr: None,
		}));
		tester.pump();
		tester.get_by_test_id("phone-no-qr").unwrap();
		tester.get_by_test_id("phone-link").unwrap();
		tester.get_by_text(PHONE_APPROVE).unwrap();
		assert!(tester.find(&Finder::text(PHONE_SCAN)).is_err());
		assert!(tester.find(&Finder::text(PHONE_FALLBACK)).is_err());

		state.phone.set(PhonePanel::Ready(PhoneLink {
			link: "quant://link?addr=192.168.1.4:7717&fp=abc123&vault=v1".into(),
			qr: Some(PhoneQr {
				side: 29,
				path: "not valid svg path".into(),
			}),
		}));
		tester.pump();
		tester.get_by_test_id("phone-qr-broken").unwrap();
		tester.get_by_test_id("phone-link").unwrap();
		tester.get_by_text(PHONE_APPROVE).unwrap();
		assert!(tester.find(&Finder::text(PHONE_SCAN)).is_err());
		assert!(tester.find(&Finder::text(PHONE_FALLBACK)).is_err());
	}

	#[test]
	fn hiding_and_reopening_ignores_stale_phone_link_replies() {
		let (mut tester, state, _) = desktop_harness(ready());
		tester.tap(&Finder::test_id("tab-Devices")).unwrap();
		tester.tap(&Finder::test_id("connect-phone")).unwrap();
		let first = state.phone_generation();
		tester.tap(&Finder::test_id("phone-hide")).unwrap();
		tester.tap(&Finder::test_id("connect-phone")).unwrap();
		let second = state.phone_generation();
		assert_ne!(first, second);

		// First reply arrives late: must be ignored.
		finish_phone_link(
			state.phone,
			&state.phone_generation,
			first,
			Reply {
				ok: false,
				error: Some("stale error".into()),
				data: None,
			},
		);
		assert_eq!(state.phone.get(), PhonePanel::Loading);

		// Second reply arrives: applied.
		finish_phone_link(
			state.phone,
			&state.phone_generation,
			second,
			Reply {
				ok: true,
				error: None,
				data: Some(ReplyData::PhoneLink(phone())),
			},
		);
		assert!(matches!(state.phone.get(), PhonePanel::Ready(_)));
	}

	#[test]
	fn a_local_only_vault_shows_the_next_step() {
		let (mut tester, state, _) = desktop_harness(ready());
		tester.tap(&Finder::test_id("tab-Devices")).unwrap();
		tester.tap(&Finder::test_id("connect-phone")).unwrap();
		let generation = state.phone_generation();
		let next = "Run `quant service install --tcp 0.0.0.0:7717`, then try again.";
		finish_phone_link(
			state.phone,
			&state.phone_generation,
			generation,
			Reply {
				ok: false,
				error: Some(next.into()),
				data: None,
			},
		);
		tester.pump();
		tester.get_by_text(next).unwrap();
	}

	#[test]
	fn a_phone_panel_leaves_agent_approval_working() {
		let (mut tester, state, sent) = desktop_harness(unlocked());
		state.phone.set(PhonePanel::Ready(phone()));
		tester.pump();
		tester.tap(&Finder::test_id("tab-Agents")).unwrap();
		tester.tap(&Finder::test_id("match-K7QD-M2XA")).unwrap();
		// The taller approval card ends below a 780-point window.
		tester.resize(620.0, 1200.0).unwrap();
		tester.tap(&Finder::test_id("approve-K7QD-M2XA")).unwrap();
		assert!(matches!(
			sent.lock().unwrap().as_slice(),
			[Command::Approve { .. }]
		));
	}

	#[test]
	fn enter_saves_a_rename_once_and_leaves_the_editor() {
		let (mut tester, state, sent) = harness(ready());
		tester.tap(&Finder::test_id("tab-Clips")).unwrap();
		tester.tap(&Finder::test_id("rename-m1")).unwrap();
		assert_eq!(
			shown(&tester, "rename-title"),
			"Budget call",
			"the editor starts from the title it is changing"
		);
		tester
			.enter_text(&Finder::test_id("rename-title"), "Budget agreed")
			.unwrap();
		assert_eq!(
			shown(&tester, "rename-title"),
			"Budget agreed",
			"the field commits the edit rather than keeping the old title"
		);
		// An unrelated snapshot refresh keeps the edit on screen.
		let mut refreshed = ready();
		refreshed.version += 1;
		state.snapshot.set(refreshed);
		tester.pump();
		assert_eq!(shown(&tester, "rename-title"), "Budget agreed");
		press_enter(&mut tester, "rename-title");
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Rename {
				id: "m1".into(),
				title: "Budget agreed".into()
			}]
		);
		assert!(tester.query_by_test_id("rename-title").unwrap().is_none());
	}

	#[test]
	fn enter_unlocks_once_and_clears_the_passphrase() {
		let (mut tester, state, sent) = harness(ready());
		tester.tap(&Finder::test_id("unlock-open")).unwrap();
		// An empty submission keeps the button's guard: nothing is sent.
		press_enter(&mut tester, "passphrase");
		assert!(sent.lock().unwrap().is_empty());
		tester
			.enter_text(&Finder::test_id("passphrase"), "correct horse")
			.unwrap();
		assert_eq!(
			shown(&tester, "passphrase"),
			"correct horse",
			"the field commits what was typed, so a redraw restores it"
		);
		// An unrelated refresh while typing keeps the passphrase on screen.
		state.snapshot.set(Snapshot {
			version: 9,
			..ready()
		});
		tester.pump();
		assert_eq!(shown(&tester, "passphrase"), "correct horse");
		press_enter(&mut tester, "passphrase");
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Unlock {
				passphrase: "correct horse".into()
			}]
		);
		// Submission empties the field at once, before any reply.
		assert_eq!(shown(&tester, "passphrase"), "");
		assert_eq!(state.passphrase.get(), "");

		// A refused passphrase leaves the page asking, with nothing to send
		// again: no old passphrase and no empty unlock on the next Enter. A
		// refresh that redraws the page keeps the field empty too.
		state.problem.set(Some("Wrong passphrase.".into()));
		tester.pump();
		state.snapshot.set(Snapshot {
			version: 10,
			..ready()
		});
		tester.pump();
		assert_eq!(shown(&tester, "passphrase"), "");
		press_enter(&mut tester, "passphrase");
		assert_eq!(sent.lock().unwrap().len(), 1);
	}

	#[test]
	fn an_audit_date_keeps_its_whole_day_and_time() {
		let mut snapshot = unlocked();
		snapshot.owner.as_mut().unwrap().audit[0].at = "Wed 21 Aug 13:23".into();
		let (mut tester, ..) = harness(snapshot);
		tester.tap(&Finder::test_id("tab-Audit")).unwrap();
		let day = tester.get_by_text("Wed 21 Aug").unwrap();
		assert!(
			day.frame.width > 52.0,
			"the old 52 point gutter clipped full dates, got {}",
			day.frame.width
		);
		assert!(tester.get_by_test_id("audit-at-7").unwrap().frame.width >= 84.0);
		tester.get_by_text("13:23").unwrap();
		assert_eq!(at_parts("Today 11:58"), ("Today", Some("11:58")));
		assert_eq!(at_parts("11:58"), ("11:58", None));
	}

	#[test]
	fn a_grant_reads_as_history_access_for_any_lookback() {
		let (mut tester, ..) = harness(unlocked());
		tester.tap(&Finder::test_id("tab-Agents")).unwrap();
		tester
			.get_by_text("History access · No limit · until you remove it")
			.unwrap();

		let mut bounded = unlocked();
		let grant = &mut bounded.owner.as_mut().unwrap().grants[0];
		grant.lookback = "7 days".into();
		grant.expires = Some("Tomorrow".into());
		let (mut tester, ..) = harness(bounded);
		tester.tap(&Finder::test_id("tab-Agents")).unwrap();
		tester
			.get_by_text("History access · 7 days · access ends tomorrow")
			.unwrap();
	}
}
