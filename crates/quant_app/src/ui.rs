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
use leptoskit::prelude::Checkbox;
use leptoskit::prelude::Color;
use leptoskit::prelude::Dimension;
use leptoskit::prelude::Element;
use leptoskit::prelude::Get;
use leptoskit::prelude::GetUntracked;
#[cfg(not(feature = "ui-preview"))]
use leptoskit::prelude::PasswordInput;
use leptoskit::prelude::PathData;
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
use quant_model::OwnerDeviceRow;
use quant_model::PendingClient;
use quant_model::PhoneLink;
use quant_model::PhoneQr;
use quant_model::QuestionRow;
use quant_model::Reply;
use quant_model::ReplyData;
use quant_model::ScopeChoice;
use quant_model::Snapshot;
use quant_model::SourceRow;

mod capture;
mod history;

pub use capture::CapturePanel;
pub use capture::finish as finish_capture;
pub use history::HistoryPanel;
pub use history::finish as finish_history;

/// The window's sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
	/// The daemon and its capture sources.
	Status,
	/// What this Mac captures, and what it never does.
	Capture,
	/// Everything captured, to find and delete.
	History,
	/// Saved moments.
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
	const ALL: [Tab; 8] = [
		Tab::Status,
		Tab::Capture,
		Tab::History,
		Tab::Moments,
		Tab::Agents,
		Tab::Questions,
		Tab::Devices,
		Tab::Audit,
	];

	fn label(self) -> &'static str {
		match self {
			Tab::Status => "Status",
			Tab::Capture => "Capture",
			Tab::History => "History",
			Tab::Moments => "Moments",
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
	/// The History tab.
	pub history: RwSignal<HistoryPanel>,
	/// The Capture tab.
	pub capture: RwSignal<CapturePanel>,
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
			history: RwSignal::new(HistoryPanel::default()),
			capture: RwSignal::new(CapturePanel::default()),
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
		self.problem.set(None);
		(self.send)(command);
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

// Quant's night-and-lavender palette, the same as the phone's and the icon's,
// with a light day version. Light colors come first, `dark:` the night ones.

/// Secondary explanation.
const MUTED: &str = "text-xs leading-relaxed text-[#6A6590] dark:text-[#A9A3D6]";
/// The smallest label: a time, a count.
const CAPTION: &str = "text-[11px] text-[#8A83C4]";
/// A small heading over a group, such as an hour.
const EYEBROW: &str = "pt-2 text-[11px] font-semibold text-[#8A83C4]";
/// A bordered card.
const CARD: &str = "gap-3 p-4 rounded-2xl border border-[#E9E6FB] bg-white dark:border-[#2A2560] \
                    dark:bg-[#17143A]";
/// An ordinary action.
const CONTROL: &str = "px-3 py-2 rounded-lg bg-[#F1EFFC] text-[#2C2760] text-xs font-medium \
                       dark:bg-[#221E4F] dark:text-[#E4E0FA]";
/// The one main action in a card.
const PRIMARY: &str = "px-3 py-2 rounded-lg bg-[#6B5BF5] text-white text-xs font-semibold";
/// An action that deletes or stops something for good.
const DANGER: &str = "px-3 py-2 rounded-lg bg-[#D93A5B] text-white text-xs font-semibold";
/// A text-weight action that stays out of the way.
const QUIET: &str = "px-2 py-1 rounded-md text-[#8A83C4] text-xs";
/// A filter that is off.
const CHIP: &str = "px-3 py-1.5 rounded-full border border-[#E9E6FB] text-[#4A4478] text-xs \
                    dark:border-[#2A2560] dark:text-[#CFC8FF]";
/// A filter that is on.
const CHIP_ON: &str = "px-3 py-1.5 rounded-full border border-[#6B5BF5] bg-[#6B5BF5] text-white \
                       text-xs font-semibold";
/// A page title inside a tab.
const TITLE: &str = "text-lg font-semibold text-[#1B1840] dark:text-[#F4F1FF]";
/// A card's heading.
const HEADING: &str = "text-sm font-semibold text-[#1B1840] dark:text-[#F4F1FF]";
/// A paragraph.
const BODY: &str = "text-sm leading-relaxed text-[#2C2760] dark:text-[#E4E0FA]";
/// Why something failed.
const PROBLEM: &str = "text-sm leading-relaxed text-[#C2334D] dark:text-[#FF8FA3]";

/// The steps under the pairing QR code.
const PHONE_SCAN: &str = "Open the camera on your phone and point it at this code.";
const PHONE_FALLBACK: &str = "If the camera can't open `quant://` links, select the link below \
                              and copy it into the Quant app on your phone.";
const PHONE_APPROVE: &str =
	"When the phone appears under Agents, check its pairing code matches, then approve it.";

/// The whole window.
#[component]
pub fn Screen(state: State) -> Element {
	View()
		.class("flex-1 bg-[#F7F6FD] dark:bg-[#0E0C24]")
		.child(header(&state))
		.child(tabs(&state))
		.child(
			ScrollView()
				.class("flex-1")
				.child(View().class("gap-4 px-5 py-4").child(body(&state))),
		)
		.child(owner_bar(&state))
}

fn header(state: &State) -> Element {
	let snapshot = state.snapshot;
	let problem = state.problem;
	let message = move || {
		let err = problem.with(Clone::clone);
		snapshot.with(|snapshot| {
			err.or_else(|| snapshot.notice.as_ref().map(|notice| notice.text.clone()))
				.filter(|text| !text.is_empty() && *text != snapshot.headline)
		})
	};
	let view = View()
		.class("gap-3 px-5 pt-5 pb-4")
		.child(
			View()
				.class("flex-row items-center justify-between gap-4")
				.child(
					Text("quant")
						.class("text-3xl font-semibold text-[#1B1840] dark:text-[#F4F1FF]"),
				)
				.child(
					Text("YOUR PRIVATE MEMORY")
						.class("text-[10px] font-semibold text-[#6B5BF5] dark:text-[#9D90FF]"),
				),
		)
		.child(
			Text(move || snapshot.with(|s| s.headline.clone()))
				.class("text-sm font-medium text-[#2C2760] dark:text-[#E4E0FA]")
				.test_id("headline"),
		)
		.child(Show(
			move || message().is_some(),
			move || {
				Text(move || message().unwrap_or_default())
					.class(MUTED)
					.test_id("notice")
			},
		));
	#[cfg(feature = "ui-preview")]
	let view =
		view.child(Text("UI PREVIEW · ILLUSTRATIVE DATA").class("text-[10px] text-amber-700"));
	view
}

fn tabs(state: &State) -> Element {
	let tab = state.tab;
	For(
		move || vec![tab.get()],
		|open| *open,
		move |open| {
			View()
				.class(
					"flex-row flex-wrap gap-1 px-5 pb-4 border-b border-[#E9E6FB] \
					 dark:border-[#2A2560]",
				)
				.children(Tab::ALL.into_iter().map(|each| {
					Button(each.label())
						// Eight tabs fit one row of the default window.
						.class(if each == open {
							"px-2 py-2 rounded-lg bg-[#6B5BF5] text-white text-xs font-semibold"
						} else {
							"px-2 py-2 rounded-lg bg-transparent text-[#4A4478] \
							 dark:text-[#CFC8FF] text-xs"
						})
						.test_id(format!("tab-{}", each.label()))
						.on_press(move || tab.set(each))
				}))
		},
	)
}

fn body(state: &State) -> Element {
	let tab = state.tab;
	let (status, capture, history, moments, agents, devices, questions, audit) = (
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
		.class("gap-3")
		.child(Show(
			move || tab.get() == Tab::Status,
			move || status_tab(&status),
		))
		.child(Show(
			move || tab.get() == Tab::Capture,
			move || capture::tab(&capture),
		))
		.child(Show(
			move || tab.get() == Tab::History,
			move || history::tab(&history),
		))
		.child(Show(
			move || tab.get() == Tab::Moments,
			move || moments_tab(&moments),
		))
		.child(Show(
			move || tab.get() == Tab::Agents,
			move || agents_tab(&agents),
		))
		.child(Show(
			move || tab.get() == Tab::Devices,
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

/// What the status section shows, as a region key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct StatusPart {
	link: Link,
	daemon: Option<String>,
	paused: bool,
	sources: Vec<SourceRow>,
	opens_at_login: Option<bool>,
	moments: usize,
	grants: Option<usize>,
}

fn status_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	// The phone card sits outside the snapshot region so copying the link
	// keeps its selection while the status refreshes.
	View().class("gap-3").child(phone_card(&state)).child(For(
		move || {
			vec![snapshot.with(|s| {
				StatusPart {
					link: s.link.clone(),
					daemon: s.daemon.clone(),
					paused: s.paused,
					sources: s.sources.clone(),
					opens_at_login: s.opens_at_login,
					moments: s.moments.len(),
					grants: s.owner.as_ref().map(|owner| owner.grants.len()),
				}
			})]
		},
		Clone::clone,
		move |part| status_view(&state, &part),
	))
}

fn status_view(state: &State, part: &StatusPart) -> Element {
	let ready = part.link == Link::Ready;
	let mut view = View().class("gap-3").child(link_card(part));
	if ready {
		view = view.child(overview(part));
		view = view.child(sources_card(state, &part.sources, part.paused));
		view = view.child(capture_card(state, part.paused));
	}
	if let Some(enabled) = part.opens_at_login {
		let state = state.clone();
		view = view.child(
			View()
				.class("flex-row items-center gap-2")
				.child(
					Checkbox(enabled)
						.accessibility_label("Open Quant at login")
						.test_id("open-at-login")
						.on_toggle(move |enabled| state.send(Command::OpenAtLogin { enabled })),
				)
				.child(Text("Open Quant at login").class(BODY)),
		);
	}
	view
}

fn overview(part: &StatusPart) -> Element {
	let sources = if part.paused {
		0
	} else {
		part.sources.iter().filter(|source| source.running).count()
	};
	let grants = part
		.grants
		.map_or_else(|| "Locked".to_owned(), |count| format!("{count:02}"));
	View().class("flex-row gap-3").children(
		[
			(format!("{sources:02}"), "LIVE SOURCES"),
			(format!("{:02}", part.moments), "SAVED MOMENTS"),
			(grants, "ACTIVE GRANTS"),
		]
		.into_iter()
		.map(|(value, label)| {
			View()
				.class(
					"flex-1 gap-2 p-4 rounded-2xl border border-[#E9E6FB] bg-[#F1EFFC] \
					 dark:border-[#2A2560] dark:bg-[#1E1A4A]",
				)
				.child(
					Text(value).class("text-2xl font-semibold text-[#1B1840] dark:text-[#F4F1FF]"),
				)
				.child(
					Text(label)
						.class("text-[9px] font-semibold text-[#6A6590] dark:text-[#A9A3D6]"),
				)
		}),
	)
}

fn link_card(part: &StatusPart) -> Element {
	let (title, detail) = match &part.link {
		Link::Starting => ("Connecting to Quant…".to_owned(), String::new()),
		Link::Unreachable { reason } => {
			(
				"Quant isn't running".to_owned(),
				format!("Start it with `quant service install` or `quant daemon`. ({reason})"),
			)
		}
		Link::Pending { code } => {
			(
				format!("Waiting for approval · {code}"),
				format!(
					"Run `quant approve {code}` in a terminal, or unlock below and approve “Quant \
					 desktop” under Agents."
				),
			)
		}
		Link::Revoked => {
			(
				"Access revoked".to_owned(),
				"The owner revoked this app. Delete desktop.identity.json from Quant's clients \
				 folder to pair it again."
					.to_owned(),
			)
		}
		Link::Ready => {
			(
				part.daemon.as_deref().map_or_else(
					|| "Connected".to_owned(),
					|v| format!("Your private vault · {v}"),
				),
				"Your memory stays on this Mac. Only the agents you approve can read it."
					.to_owned(),
			)
		}
	};
	View()
		.class(CARD)
		.child(Text(title).class(HEADING).test_id("link"))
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
		.child(Text("Phones").class(HEADING))
		.child(
			Text(
				"Pair the Quant app on your phone with this vault. Your memory stays on this Mac.",
			)
			.class(MUTED),
		)
		.child(
			View()
				.class("flex-row flex-wrap gap-2")
				.child(
					Button("Connect a phone")
						.class(PRIMARY)
						.test_id("connect-phone")
						.on_press(move || start_phone_link(&connect)),
				)
				.children(open.then(|| {
					Button("Hide")
						.class(CONTROL)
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
			View()
				.class("gap-2 p-3 rounded-lg bg-[#FFF4DF] dark:bg-[#3D2E14]")
				.child(Text(reason).class(BODY).test_id("phone-unavailable"))
		}
		PhonePanel::Ready(link) => phone_ready(&link),
	}
}

fn phone_ready(link: &PhoneLink) -> Element {
	let mut view = View().class("gap-3");
	match link.qr.as_ref() {
		Some(qr) => {
			if let Some(element) = qr_element(qr) {
				view = view
					.child(View().class("flex-row justify-center").child(element))
					.child(Text(PHONE_SCAN).class(BODY))
					.child(Text(PHONE_FALLBACK).class(MUTED));
			} else {
				view = view.child(
					Text("This QR code can't be drawn. Select and copy the link below instead.")
						.class(MUTED)
						.test_id("phone-qr-broken"),
				);
			}
		}
		None => {
			view = view.child(
				Text("This link is too long for a QR code. Select and copy it below.")
					.class(MUTED)
					.test_id("phone-no-qr"),
			);
		}
	}
	view.child(Text(PHONE_APPROVE).class(MUTED)).child(
		TextInput()
			.class("text-xs")
			.value(link.link.clone())
			.read_only(true)
			.accessibility_label("Pairing link")
			.test_id("phone-link"),
	)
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

fn sources_card(state: &State, sources: &[SourceRow], paused: bool) -> Element {
	let rows = sources.iter().map(|source| {
		let state = state.clone();
		let mut row = View()
			.class("flex-row items-center gap-2")
			.child(
				Text(&source.name)
					.class("w-20 text-sm font-medium text-[#1B1840] dark:text-[#F4F1FF]"),
			)
			.child(
				Text(if source.running && !paused {
					"● Active"
				} else {
					"○ Paused"
				})
				.class(if source.running && !paused {
					"w-20 text-xs font-medium text-[#1E8F6A] dark:text-[#5BE0B3]"
				} else {
					"w-20 text-xs font-medium text-[#B7791F] dark:text-[#FFC46B]"
				}),
			)
			.child(
				Text(source.detail.clone().unwrap_or_default())
					.class("flex-1 text-xs text-[#6A6590] dark:text-[#A9A3D6]"),
			);
		if let Some(pane) = source.settings {
			row = row.child(
				Button("Open Settings")
					.test_id(format!("settings-{}", source.name))
					.on_press(move || state.send(Command::OpenSettings { pane })),
			);
		}
		row
	});
	View()
		.class(CARD)
		.child(Text("Capture sources").class(HEADING))
		.children(rows)
		.children(
			sources
				.is_empty()
				.then(|| Text("No sources have reported yet.").class(MUTED)),
		)
}

fn capture_card(state: &State, paused: bool) -> Element {
	let row = View().class("flex-row flex-wrap gap-2");
	let row = if paused {
		let state = state.clone();
		row.child(
			Button("Resume")
				.class(PRIMARY)
				.test_id("resume")
				.on_press(move || state.send(Command::Resume)),
		)
	} else {
		row.children(
			[
				("Pause 30 minutes", Some(30)),
				("Pause 1 hour", Some(60)),
				("Pause until resumed", None),
			]
			.into_iter()
			.map(|(label, minutes)| {
				let state = state.clone();
				Button(label)
					.class(CONTROL)
					.on_press(move || state.send(Command::Pause { minutes }))
			}),
		)
	};
	View()
		.class(CARD)
		.child(
			Text(if paused {
				"Capture is paused"
			} else {
				"Capture"
			})
			.class(HEADING),
		)
		.child(row)
}

fn moments_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let renaming = state.renaming;
	let state = state.clone();
	For(
		move || {
			let (ready, moments) = snapshot.with(|s| (s.link == Link::Ready, s.moments.clone()));
			vec![(ready, moments, renaming.get())]
		},
		Clone::clone,
		move |(ready, moments, renaming)| {
			moments_view(&state, ready, &moments, renaming.as_deref())
		},
	)
}

fn moments_view(state: &State, ready: bool, moments: &[Moment], renaming: Option<&str>) -> Element {
	let save = View()
		.class("flex-row flex-wrap gap-2")
		.children([5, 15, 30, 60].map(|minutes| {
			let state = state.clone();
			Button(format!("Save last {minutes} min"))
				.class(CONTROL)
				.enabled(ready)
				.test_id(format!("save-{minutes}"))
				.on_press(move || state.send(Command::Save { minutes }))
		}));
	let list = moments
		.iter()
		.map(|moment| moment_row(state, moment, renaming == Some(&moment.id)));
	View()
		.class("gap-3")
		.child(
			View()
				.class(CARD)
				.child(Text("Save what you just heard").class(HEADING))
				.child(
					Text("Quant keeps a rolling 24-hour audio buffer; saving keeps part of it.")
						.class(MUTED),
				)
				.child(save),
		)
		.children(list)
		.children(moments.is_empty().then(|| {
			Text("No saved moments yet. Save the last few minutes from here or the menu bar.")
				.class(MUTED)
		}))
}

fn moment_row(state: &State, moment: &Moment, renaming: bool) -> Element {
	let id = moment.id.clone();
	let mut card = View().class(CARD);
	if renaming {
		let title = state.title;
		let (save, cancel) = (state.clone(), state.clone());
		let save_id = id.clone();
		card = card.child(
			View()
				.class("flex-row items-center gap-2")
				.child(
					TextInput()
						.class("flex-1")
						.value(moment.title.clone())
						.accessibility_label("Title")
						.test_id("rename-title")
						.on_change(move |text: &str| title.set(text.to_owned())),
				)
				.child(Button("Save").test_id("rename-save").on_press(move || {
					save.send(Command::Rename {
						id: save_id.clone(),
						title: save.title.get_untracked(),
					});
					save.renaming.set(None);
				}))
				.child(Button("Cancel").on_press(move || cancel.renaming.set(None))),
		);
	} else {
		card = card.child(Text(&moment.title).class(HEADING));
	}
	card = card.child(Text(format!("{} · {}", moment.when, moment.duration)).class(MUTED));
	if let Some(snippet) = &moment.snippet {
		card = card.child(Text(snippet).class(BODY));
	}
	let (play, rename) = (state.clone(), state.clone());
	let (play_id, title) = (id.clone(), moment.title.clone());
	card.child(
		View()
			.class("flex-row gap-2")
			.child(
				Button("Play")
					.class(CONTROL)
					.enabled(moment.playable)
					.test_id(format!("play-{id}"))
					.on_press(move || {
						play.send(Command::Play {
							id: play_id.clone(),
						});
					}),
			)
			.child(
				Button("Rename")
					.class(CONTROL)
					.test_id(format!("rename-{id}"))
					.on_press(move || {
						rename.title.set(title.clone());
						rename.renaming.set(Some(id.clone()));
					}),
			),
	)
}

fn agents_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let approvals = state.approvals;
	let state = state.clone();
	For(
		move || {
			let agents = snapshot.with(|s| {
				s.owner
					.as_ref()
					.map(|o| (o.pending.clone(), o.grants.clone()))
			});
			vec![(agents, approvals.get())]
		},
		Clone::clone,
		move |(agents, _)| {
			match agents {
				Some((pending, grants)) => agents_view(&state, &pending, &grants),
				None => locked("Unlock to see and approve agents."),
			}
		},
	)
}

fn agents_view(state: &State, pending: &[PendingClient], grants: &[GrantRow]) -> Element {
	View()
		.class("gap-3")
		.child(Text("Waiting for approval").class(HEADING))
		.children(pending.iter().map(|client| pending_card(state, client)))
		.children(
			pending
				.is_empty()
				.then(|| Text("Nobody is waiting.").class(MUTED)),
		)
		.child(Text("Active grants").class(HEADING))
		.children(grants.iter().map(|grant| grant_card(state, grant)))
		.children(
			grants
				.is_empty()
				.then(|| Text("No live grants.").class(MUTED)),
		)
}

fn pending_card(state: &State, client: &PendingClient) -> Element {
	let approval = state.approval(client);
	let scopes = approval.choice.choices().iter().map(|(scope, granted)| {
		let state = state.clone();
		let (scope, approval) = (scope.clone(), approval.clone());
		let label = Text(scope.clone()).class(BODY);
		View()
			.class("flex-row items-center gap-2")
			.child(
				Checkbox(*granted)
					.accessibility_label(scope.clone())
					.test_id(format!("scope-{scope}"))
					.on_toggle(move |granted| {
						let mut approval = approval.clone();
						approval.choice.set(&scope, granted);
						state.set_approval(approval);
					}),
			)
			.child(label)
	});
	let lookbacks = View().class("flex-row flex-wrap gap-1").children(
		quant_model::LOOKBACKS
			.iter()
			.enumerate()
			.map(|(index, (label, _))| {
				let state = state.clone();
				let approval = approval.clone();
				let label = if index == approval.lookback {
					format!("● {label}")
				} else {
					(*label).to_owned()
				};
				Button(label).class(CONTROL).on_press(move || {
					state.set_approval(Approval {
						lookback: index,
						..approval.clone()
					});
				})
			}),
	);
	let deny_checks = (client.kind == "agent").then(|| {
		let rows = quant_model::SENSITIVE_CLASSES.iter().map(|(class, label)| {
			let state = state.clone();
			let approval = approval.clone();
			let class = (*class).to_owned();
			let denied = approval.deny_classes.contains(&class);
			View()
				.class("flex-row items-center gap-2")
				.child(
					Checkbox(denied)
						.accessibility_label(*label)
						.test_id(format!("deny-{class}"))
						.on_toggle(move |withhold| {
							let mut approval = approval.clone();
							approval.deny_classes.retain(|c| c != &class);
							if withhold {
								approval.deny_classes.push(class.clone());
							}
							state.set_approval(approval);
						}),
				)
				.child(Text(*label).class(BODY))
		});
		View()
			.class("gap-1")
			.child(Text("Sensitive classes to withhold").class(MUTED))
			.children(rows)
	});
	let command = quant_model::approve_with_denied(
		client,
		&approval.choice,
		approval.lookback,
		&approval.deny_classes,
	);
	let (approve, deny) = (state.clone(), state.clone());
	let id = client.id.clone();
	View()
		.class(CARD)
		.child(Text(format!("{} ({})", client.name, client.kind)).class(HEADING))
		.children(
			client
				.agent
				.as_deref()
				.map(|agent| Text(agent).class(MUTED)),
		)
		.child(
			Text(format!(
				"Pairing code {} · asked {}",
				client.code, client.asked
			))
			.class(MUTED),
		)
		.children(scopes)
		.children(
			client
				.requested
				.is_empty()
				.then(|| Text("It asked for no scopes.").class(MUTED)),
		)
		.children(deny_checks)
		.child(Text("How far back it may see").class(MUTED))
		.child(lookbacks)
		.child(
			View()
				.class("flex-row gap-2")
				.child(
					Button("Approve")
						.class(PRIMARY)
						.enabled(command.is_some())
						.test_id(format!("approve-{}", client.code))
						.on_press(move || {
							if let Some(command) = command.clone() {
								approve.send(command);
							}
						}),
				)
				.child(
					Button("Deny")
						.class(CONTROL)
						.test_id(format!("deny-{}", client.code))
						.on_press(move || deny.send(Command::Deny { client: id.clone() })),
				),
		)
}

fn grant_card(state: &State, grant: &GrantRow) -> Element {
	let state = state.clone();
	let id = grant.id.clone();
	let expires = grant
		.expires
		.as_ref()
		.map_or_else(String::new, |at| format!(" · expires {at}"));
	View()
		.class(CARD)
		.child(
			View()
				.class("flex-row items-center justify-between gap-2")
				.child(Text(&grant.label).class(HEADING))
				.child(
					Button("Revoke")
						.class(CONTROL)
						.test_id(format!("revoke-{}", grant.label))
						.on_press(move || state.send(Command::Revoke { grant: id.clone() })),
				),
		)
		.child(Text(grant.scopes.join("  ")).class(BODY))
		.child(Text(format!("Sees back {}{expires}", grant.lookback)).class(MUTED))
		.children(grant.agent.as_deref().map(|agent| Text(agent).class(MUTED)))
}

fn devices_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let touch_id = state.touch_id;
	let state = state.clone();
	For(
		move || {
			let (owner_devices, device_id) = snapshot.with(|s| {
				(
					s.owner
						.as_ref()
						.map(|o| (o.devices.clone(), o.passphrase_session)),
					s.touch_id.device_id.clone(),
				)
			});
			vec![(owner_devices, device_id, touch_id.get())]
		},
		Clone::clone,
		move |(owner_devices, device_id, availability)| {
			match owner_devices {
				Some((devices, passphrase_session)) => {
					devices_view(
						&state,
						&devices,
						passphrase_session,
						device_id.as_deref(),
						&availability,
					)
				}
				None => locked("Unlock to manage owner devices."),
			}
		},
	)
}

fn devices_view(
	state: &State,
	devices: &[OwnerDeviceRow],
	passphrase_session: bool,
	device_id: Option<&str>,
	availability: &TouchIdAvailability,
) -> Element {
	View()
		.class("gap-3")
		.child(touch_id_card(
			state,
			devices,
			passphrase_session,
			device_id,
			availability,
		))
		.child(Text("Owner devices").class(HEADING))
		.children(
			devices
				.iter()
				.map(|device| device_card(state, device, device_id == Some(device.id.as_str()))),
		)
		.children(
			devices
				.is_empty()
				.then(|| Text("No owner devices enrolled.").class(MUTED)),
		)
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
	let mut card = View().class(CARD).child(Text("Touch ID").class(HEADING));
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
						.class(CONTROL)
						.test_id("touch-id-off")
						.on_press(move || turn_off_touch_id(&state)),
				),
			);
	} else if availability.available && passphrase_session {
		card = card
			.child(Text("Unlock with a fingerprint instead of the passphrase.").class(MUTED))
			.child(
				Button("Set up Touch ID")
					.class(PRIMARY)
					.test_id("touch-id-set-up")
					.on_press(move || start_set_up_touch_id(&state)),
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

fn device_card(state: &State, device: &OwnerDeviceRow, this_mac: bool) -> Element {
	let state = state.clone();
	let id = device.id.clone();
	let last_used = device.last_used.as_deref().map_or_else(
		|| "never used".to_owned(),
		|when| format!("last used {when}"),
	);
	let is_this = this_mac;
	View()
		.class(CARD)
		.child(
			View()
				.class("flex-row items-center justify-between gap-2")
				.child(Text(&device.label).class(HEADING))
				.child(
					Button("Revoke")
						.class(CONTROL)
						.test_id(format!("revoke-device-{id}"))
						.on_press(move || revoke_device(&state, &id, is_this)),
				),
		)
		.child(Text(format!("fingerprint {} · {last_used}", device.fingerprint)).class(MUTED))
}

fn questions_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	For(
		move || vec![snapshot.with(|s| s.owner.as_ref().map(|o| o.questions.clone()))],
		Clone::clone,
		|questions| {
			match questions {
				Some(rows) => questions_view(&rows),
				None => locked("Unlock to read what agents asked."),
			}
		},
	)
}

fn questions_view(rows: &[QuestionRow]) -> Element {
	if rows.is_empty() {
		return View().class(CARD).child(
			Text(
				"No agent has asked anything yet. Each question an agent opens shows here with \
				 the purpose it gave and the answer it recorded.",
			)
			.class(MUTED)
			.test_id("questions-empty"),
		);
	}
	View()
		.class("gap-3")
		.child(
			Text(format!(
				"The last {} questions, newest first. `quant questions show <id>` prints every \
				 read behind one.",
				rows.len()
			))
			.class(MUTED),
		)
		.children(rows.iter().map(question_card))
}

fn question_card(row: &QuestionRow) -> Element {
	let status_class = match row.status.as_str() {
		"answered" => "text-xs text-green-600",
		"abandoned" => "text-xs text-[#8A83C4]",
		_ => "text-xs text-[#B7791F] dark:text-[#FFC46B]",
	};
	let model = row
		.model
		.as_deref()
		.map_or_else(String::new, |model| format!(" · {model}"));
	View()
		.class(CARD)
		.test_id(format!("question-{}", row.id))
		.child(
			View()
				.class("flex-row gap-2")
				.child(
					Text(&row.asker)
						.class("flex-1 text-xs font-medium text-[#2C2760] dark:text-[#E4E0FA]"),
				)
				.child(Text(&row.status).class(status_class)),
		)
		.child(Text(&row.question).class(HEADING))
		.child(Text(format!("Why: {}", row.purpose)).class(BODY))
		.children(row.answer.as_deref().map(|answer| {
			let cites = match row.citations {
				0 => String::new(),
				1 => " (cites 1 record)".to_owned(),
				n => format!(" (cites {n} records)"),
			};
			Text(format!("Answer{cites}: {answer}")).class(BODY)
		}))
		.child(
			Text(format!(
				"{}{model} · {} · {}",
				row.asked, row.served, row.id
			))
			.class(MUTED),
		)
}

fn audit_tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	For(
		move || vec![snapshot.with(|s| s.owner.as_ref().map(|o| (o.chain_ok, o.audit.clone())))],
		Clone::clone,
		|audit| {
			match audit {
				Some((chain_ok, rows)) => audit_view(chain_ok, &rows),
				None => locked("Unlock to read the audit log."),
			}
		},
	)
}

fn audit_view(chain_ok: Option<bool>, rows: &[AuditRow]) -> Element {
	let (chain, class) = match chain_ok {
		Some(true) => {
			(
				"✓ The audit log's hash chain verifies",
				"text-sm text-green-600",
			)
		}
		Some(false) => {
			(
				"✗ The audit log's hash chain is broken",
				"text-sm text-[#C2334D] dark:text-[#FF8FA3]",
			)
		}
		None => ("The audit log's hash chain wasn't checked", MUTED),
	};
	View()
		.class("gap-2")
		.child(Text(chain).class(class).test_id("chain"))
		.child(Text(format!("The last {} entries, newest first", rows.len())).class(MUTED))
		.children(rows.iter().map(|row| {
			View()
				.class("gap-1 py-1 border-b border-gray-200 dark:border-gray-700")
				.child(
					View()
						.class("flex-row gap-2")
						.child(Text(format!("#{}", row.seq)).class("w-12 text-xs text-gray-500"))
						.child(Text(&row.at).class("w-28 text-xs text-gray-500"))
						.child(
							Text(&row.actor).class(
								"flex-1 text-xs font-medium text-gray-900 dark:text-gray-100",
							),
						)
						.child(
							Text(&row.outcome).class(if row.outcome.starts_with("denied") {
								"text-xs text-[#C2334D] dark:text-[#FF8FA3]"
							} else {
								"text-xs text-gray-500"
							}),
						),
				)
				.child(
					Text(if row.target.is_empty() {
						row.action.clone()
					} else {
						format!("{} {}", row.action, row.target)
					})
					.class(BODY),
				)
				.children(
					row.purpose
						.as_deref()
						.map(|purpose| Text(format!("Why: {purpose}")).class(MUTED)),
				)
		}))
}

fn locked(text: &str) -> Element {
	View().class(CARD).child(Text(text).class(MUTED))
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
		match keys.sign(ALIAS, &message, "Unlock Quant").await {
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
	let panel = match reply.data {
		Some(ReplyData::PhoneLink(link)) if reply.ok => PhonePanel::Ready(link),
		_ => {
			PhonePanel::Unavailable(
				reply
					.error
					.unwrap_or_else(|| "Quant didn't return a pairing link. Try again.".to_owned()),
			)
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

fn owner_bar(state: &State) -> Element {
	let snapshot = state.snapshot;
	let (unlock, lock) = (state.clone(), state.clone());
	View()
		.class(
			"gap-3 px-5 py-4 border-t border-[#E9E6FB] bg-white dark:border-[#2A2560] \
			 dark:bg-[#17143A]",
		)
		.child(Show(
			move || snapshot.with(|s| s.owner.is_none()),
			move || unlock_form(&unlock),
		))
		.child(Show(
			move || snapshot.with(|s| s.owner.is_some()),
			move || lock_bar(&lock),
		))
}

#[cfg(feature = "ui-preview")]
fn unlock_form(state: &State) -> Element {
	let state = state.clone();
	Button("Unlock preview")
		.class(PRIMARY)
		.test_id("unlock")
		.on_press(move || {
			state.send(Command::Unlock {
				passphrase: String::new(),
			})
		})
}

#[cfg(not(feature = "ui-preview"))]
fn unlock_form(state: &State) -> Element {
	let snapshot = state.snapshot;
	let passphrase = state.passphrase;
	let submit = state.clone();
	let touch = state.clone();
	View()
		.class("gap-2")
		.child(
			Text(move || {
				snapshot.with(|s| {
					s.unlock_reason.clone().unwrap_or_else(|| {
						"Approving agents, pausing, and the audit log need your passphrase. It is \
						 kept for this session only, never stored."
							.to_owned()
					})
				})
			})
			.class(MUTED)
			.test_id("unlock-reason"),
		)
		.child(Show(
			move || snapshot.with(|s| s.touch_id.device_id.is_some()),
			move || {
				let touch = touch.clone();
				View().class("flex-row items-center gap-2").child(
					Button("Unlock with Touch ID")
						.test_id("unlock-touch-id")
						.on_press(move || start_unlock_touch_id(&touch)),
				)
			},
		))
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(
					PasswordInput()
						.class("flex-1")
						.placeholder("Vault passphrase")
						.accessibility_label("Vault passphrase")
						.test_id("passphrase")
						.on_change(move |text: &str| passphrase.set(text.to_owned())),
				)
				.child(
					Button("Unlock")
						.class(PRIMARY)
						.test_id("unlock")
						.on_press(move || {
							let typed = submit.passphrase.get_untracked();
							if typed.is_empty() {
								return;
							}
							submit.passphrase.set(String::new());
							submit.send(Command::Unlock { passphrase: typed });
						}),
				),
		)
}

fn lock_bar(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	View()
		.class("flex-row items-center justify-between gap-2")
		.child(
			Text(move || {
				snapshot.with(|s| {
					s.owner
						.as_ref()
						.map(|o| format!("Unlocked until {}", o.until))
						.unwrap_or_default()
				})
			})
			.class(MUTED),
		)
		.child(
			Button("Lock")
				.class(CONTROL)
				.test_id("lock")
				.on_press(move || state.send(Command::Lock)),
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

	use super::*;

	fn harness(snapshot: Snapshot) -> (WidgetTester, State, Arc<Mutex<Vec<Command>>>) {
		harness_sized(snapshot, 900.0)
	}

	/// A window taller than the real one, so a test reaches every row.
	fn harness_sized(
		snapshot: Snapshot,
		height: f32,
	) -> (WidgetTester, State, Arc<Mutex<Vec<Command>>>) {
		// The state's signals need a reactive owner. With Leptos's
		// `sandboxed-arenas` feature on (the landing crates turn it on in
		// a workspace build), a signal made outside one panics. The owner
		// lives for the rest of the test's thread.
		let owner = reactive_graph::owner::Owner::new();
		owner.set();
		std::mem::forget(owner);
		let sent = Arc::new(Mutex::new(Vec::new()));
		let log = Arc::clone(&sent);
		let state = State::new(Arc::new(move |c| log.lock().unwrap().push(c)));
		state.snapshot.set(snapshot);
		let view = state.clone();
		let tester = WidgetTester::new(move || Screen(view.clone()), 520.0, height).unwrap();
		(tester, state, sent)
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
		tester.get_by_text("Recording · 2 of 3 sources").unwrap();
		tester
			.get_by_text("Nothing recorded in that window")
			.unwrap();
		tester.get_by_text("Your private vault · 0.1.0").unwrap();
		tester.tap(&Finder::test_id("settings-screen")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::OpenSettings {
				pane: quant_model::Settings::ScreenRecording
			}]
		);
	}

	#[test]
	fn the_passphrase_is_sent_once_and_cleared() {
		let (mut tester, state, sent) = harness(ready());
		tester
			.enter_text(&Finder::test_id("passphrase"), "correct horse")
			.unwrap();
		tester.tap(&Finder::test_id("unlock")).unwrap();
		tester.tap(&Finder::test_id("unlock")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Unlock {
				passphrase: "correct horse".into()
			}]
		);
		assert_eq!(state.passphrase.get(), "");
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
	fn history_is_locked_until_the_owner_unlocks() {
		let (mut tester, _, sent) = harness(ready());
		tester.tap(&Finder::test_id("tab-History")).unwrap();
		tester
			.get_by_text(
				"Your history is private, even from this window. Unlock to see what Quant \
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
		tester.get_by_text("14:05 · 25 min").unwrap();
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
		tester.get_by_text("Recorded").unwrap();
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
				"Unlock to choose what Quant captures: the listener, calls, screenshots, and the \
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
		tester
			.toggle(&Finder::test_id("capture-listener"), true)
			.unwrap();
		tester
			.toggle(&Finder::test_id("capture-keep-calls"), false)
			.unwrap();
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
	fn capture_adds_an_app_by_id_and_clears_the_field() {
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
		tester.tap(&Finder::test_id("capture-add-app-go")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::ChangeCapture(CaptureChange::Exclude {
				app: "com.apple.MobileSMS".into()
			})]
		);
		assert_eq!(state.capture.get_untracked().typed, "");
		// Locking forgets the settings and what was typed.
		state.snapshot.set(ready());
		tester.pump();
		assert_eq!(state.capture.get_untracked(), CapturePanel::default());
	}

	#[test]
	fn moments_save_play_and_rename() {
		let (mut tester, _, sent) = harness(ready());
		tester.tap(&Finder::test_id("tab-Moments")).unwrap();
		tester.get_by_text("we agreed on Tuesday").unwrap();
		tester.tap(&Finder::test_id("save-15")).unwrap();
		tester.tap(&Finder::test_id("play-m1")).unwrap();
		tester.tap(&Finder::test_id("rename-m1")).unwrap();
		tester
			.enter_text(&Finder::test_id("rename-title"), "Budget agreed")
			.unwrap();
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
		tester.get_by_text("Claude Code (agent)").unwrap();
		tester
			.toggle(&Finder::test_id("scope-screen:read"), false)
			.unwrap();
		tester
			.toggle(&Finder::test_id("deny-health"), true)
			.unwrap();
		tester.tap(&Finder::text("30 days")).unwrap();
		tester.tap(&Finder::test_id("approve-K7QD-M2XA")).unwrap();
		tester.tap(&Finder::test_id("revoke-Phone")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[
				Command::Approve {
					client: "c1".into(),
					scopes: vec!["health:summary".into()],
					lookback_hours: Some(720),
					deny_classes: vec!["health".into()],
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
		tester
			.get_by_text("Why: planning a bedtime routine")
			.unwrap();
		tester
			.get_by_text("Answer (cites 2 records): After days with a long walk.")
			.unwrap();
		tester
			.get_by_text("Today 14:05 · claude-opus-5-5 · 12 records · 3.1 KB · ques_01")
			.unwrap();
		tester.get_by_text("answered").unwrap();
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
		tester
			.get_by_text("✓ The audit log's hash chain verifies")
			.unwrap();
		tester.get_by_text("grant.create c1").unwrap();
		tester.get_by_text("Unlocked until 15:42").unwrap();
	}

	#[test]
	fn touch_id_unlock_appears_once_set_up() {
		let mut snapshot = ready();
		snapshot.touch_id.device_id = Some("owd-1".into());
		let (tester, ..) = harness(snapshot);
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
			.get_by_text("fingerprint a1b2c3d4e5f6a7b8 · last used Today 13:30")
			.unwrap();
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
		tester.tap(&Finder::test_id("approve-K7QD-M2XA")).unwrap();
		assert!(matches!(
			sent.lock().unwrap().as_slice(),
			[Command::Approve { .. }]
		));
	}
}
