//! Isolated, read-only Sample vault for unpaired phone users.
//!
//! Any unpaired phone user can enter Sample vault from the Welcome screen to
//! browse fictional Vault statistics and prewritten Ask examples offline.
//!
//! Sample vault runs on its own [`State`] instance with a pure in-memory action
//! handler that only resolves static catalog and stream-detail fixtures. It
//! never touches the real phone's snapshot, pairing state, native service,
//! keystore, OS permissions, collectors, uploads, external links, or network.

use std::sync::Arc;

use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::Get;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::Update;
use leptoskit::prelude::View;
use quant_model::phone::CompanionAgentRow;
use quant_model::phone::CompanionMessageRow;
use quant_model::phone::CompanionReplyStatus;
use quant_model::phone::Link;
use quant_model::phone::Snapshot;
use quant_model::phone::StatsAccess;
use quant_model::phone::StatsBucket;
use quant_model::phone::StatsBucketChannel;
use quant_model::phone::StatsChannel;
use quant_model::phone::StatsDetail;
use quant_model::phone::StatsDuration;
use quant_model::phone::StatsKind;
use quant_model::phone::StatsReply;
use quant_model::phone::StatsState;
use quant_model::phone::StatsStream;
use quant_model::phone::StatsWindow;
use quant_model::phone::Storage;
use quant_model::phone::StreamDetailReply;
use quant_model::phone::VaultStats;

use super::Act;
use super::Action;
use super::LoadState;
use super::Permissions;
use super::Segment;
use super::State;
use super::ask;
use super::ask::AskUiState;
use super::vault;
use super::vault::VaultUiState;
use crate::slot;
use crate::theme;

/// The two read-only segments exposed inside Sample vault.
const SEGMENTS: [Segment; 2] = [Segment::Vault, Segment::Ask];

/// Whether an [`Action`] is allowed inside an isolated Sample vault session.
///
/// Only pure in-memory Vault catalog and stream detail reads are permitted;
/// every service command, permission prompt, storage reset, collector action,
/// and live Ask network operation is refused.
pub(crate) fn allows(action: &Action) -> bool {
	matches!(
		action,
		Action::LoadVaultCatalog { .. } | Action::LoadStreamDetail { .. }
	)
}

/// Create a fresh, isolated [`State`] for Sample vault.
///
/// Its action handler captures only the sample's `vault_ui` signal (avoiding
/// any reference cycle) and resolves catalog/detail requests synchronously
/// from static fictional fixtures.
pub(crate) fn new_session() -> State {
	let vault_ui = RwSignal::new(VaultUiState::default());
	let act: Act = Arc::new(move |action| handle_action(vault_ui, action));
	let state = State::new_sample(vault_ui, act);
	reset_session(&state);
	state
}

/// Reset an isolated Sample vault session to its initial fictional Vault and
/// Ask fixtures on the `Vault` segment (`Past 24 hours`).
pub(crate) fn reset_session(state: &State) {
	state.snapshot.set(snapshot());
	state.permissions.set(Permissions::default());
	state.link.set(String::new());
	state.invite.set(None);
	state.problem.set(None);
	state.collector.set(None);
	state.live_workout.set(false);
	state.splash.set(false);
	state.pairing.set(false);
	state.segment.set(Segment::Vault);
	state.manage_access.set(false);
	state.cap_stats.set(false);
	state.cap_ask.set(false);

	let mut request_id = 0;
	state.vault_ui.update(|ui| {
		ui.clear_session();
		ui.window = StatsWindow::Day;
		ui.catalog_seq = ui.catalog_seq.wrapping_add(1);
		request_id = ui.catalog_seq;
		ui.catalog_state = LoadState::Loading;
	});
	super::apply_vault_catalog_to(
		state.vault_ui,
		request_id,
		false,
		catalog_reply(StatsWindow::Day, 0),
	);

	state.ask_ui.update(|ui| {
		ui.clear_all();
		ui.agents_state = LoadState::Loaded;
		ui.messages_state = LoadState::Loaded;
		ui.agents = sample_agents();
		ui.messages = sample_messages();
		ui.fetched = None;
		ui.recipient_id = None;
	});
}

/// Clear all in-memory Sample vault fixtures when leaving Sample vault.
pub(crate) fn clear_session(state: &State) {
	state.segment.set(Segment::Vault);
	state.manage_access.set(false);
	state.problem.set(None);
	state.vault_ui.update(|ui| {
		ui.clear_session();
		ui.window = StatsWindow::Day;
	});
	state.ask_ui.update(AskUiState::clear_all);
}

/// Pinned header shown while browsing Sample vault: brand mark, `SAMPLE DATA`
/// badge, read-only disclosure banner with an obvious exit button, and the
/// `Vault · Ask` switcher.
pub(crate) fn header(sample_state: &State, on_exit: impl Fn() + Send + Sync + 'static) -> Element {
	let mut lettering = theme::wordmark_after_mark("w-[83px] h-[21px]").aria_hidden(true);
	lettering.props.accessibility_label = None;
	View()
		.class("gap-3 px-5 pt-safe-offset-4 pb-3 border-b border-[#2A2560] bg-[#0E0C24]")
		.test_id("sample-header")
		.child(
			View()
				.class("flex-row items-center justify-between gap-2")
				.child(
					View()
						.class("flex-row items-center")
						.child(theme::logo("w-8 h-8"))
						.child(lettering),
				)
				.child(
					Text("SAMPLE DATA")
						.class(theme::BADGE_WARN)
						.test_id("sample-badge"),
				),
		)
		.child(
			View()
				.class(
					"flex-row items-center justify-between gap-3 px-3.5 py-2.5 rounded-2xl border \
					 border-[#3A3380] bg-[#17143A]",
				)
				.test_id("sample-banner")
				.child(
					View()
						.class("flex-1 gap-0.5")
						.child(Text("SAMPLE VAULT · READ-ONLY").class(theme::EYEBROW))
						.child(
							Text("Fictional offline data. Nothing is paired or recorded.")
								.class(theme::CAPTION),
						),
				)
				.child(
					Button("Exit sample")
						.class(theme::COMPACT)
						.accessibility_label("Exit sample vault")
						.test_id("exit-sample-vault")
						.on_press(on_exit),
				),
		)
		.child(segment_bar(sample_state))
}

/// Two-segment switcher (`Vault · Ask`) used only inside Sample vault.
fn segment_bar(sample_state: &State) -> Element {
	let segment = sample_state.segment;
	let state = sample_state.clone();
	For(
		move || vec![segment.get()],
		Clone::clone,
		move |active| {
			View()
				.class("flex-row gap-1 p-1 rounded-2xl border border-[#2A2560] bg-[#17143A]")
				.test_id("sample-segment-bar")
				.children(SEGMENTS.into_iter().map(|tab| {
					let pick = state.clone();
					let is_active = tab == active;
					let (label, a11y, id) = match tab {
						Segment::Ask => ("Ask", "Sample Ask tab", "sample-tab-ask"),
						Segment::Phone | Segment::Vault => {
							("Vault", "Sample Vault tab", "sample-tab-vault")
						}
					};
					Button(label)
						.class(if is_active {
							"flex-1 py-2.5 rounded-xl bg-[#6B5BF5] text-white text-sm \
							 font-semibold active:bg-[#5A4AE6]"
						} else {
							"flex-1 py-2.5 rounded-xl text-[#A9A3D6] text-sm font-medium \
							 active:bg-[#221E4F]"
						})
						.accessibility_label(a11y)
						.test_id(id)
						.on_press(move || pick.select_segment(tab))
				}))
		},
	)
}

/// Active Sample vault segment body (`Vault` or `Ask`).
pub(crate) fn body(sample_state: &State) -> Element {
	let segment = sample_state.segment;
	let state = sample_state.clone();
	slot::dyn_keyed(move || {
		match segment.get() {
			Segment::Ask => Some((2, ask::ask_segment(&state))),
			Segment::Phone | Segment::Vault => Some((1, vault::vault_segment(&state))),
		}
	})
}

fn handle_action(vault_ui: RwSignal<VaultUiState>, action: Action) {
	match action {
		Action::LoadVaultCatalog {
			window,
			offset,
			append,
			request_id,
		} => {
			super::apply_vault_catalog_to(
				vault_ui,
				request_id,
				append,
				catalog_reply(window, offset),
			);
		}
		Action::LoadStreamDetail {
			stream,
			window,
			append_channels,
			append_groups,
			request_id,
			..
		} => {
			super::apply_stream_detail_to(
				vault_ui,
				request_id,
				append_channels,
				append_groups,
				detail_reply(&stream, window),
			);
		}
		// Exhaustively refuse every real service, collector, permission,
		// keystore, wearable, and live Ask action inside Sample vault.
		Action::Command(_)
		| Action::Allow(_)
		| Action::ResetStorage
		| Action::PushPairLinkToWatch
		| Action::ScanBleSensors
		| Action::ToggleLiveWorkout
		| Action::LoadAskAgents { .. }
		| Action::LoadAskMessages { .. }
		| Action::SendAskMessage { .. }
		| Action::CheckAskMessage { .. } => {}
	}
}

fn snapshot() -> Snapshot {
	Snapshot {
		version: 1,
		headline: "Sample vault · Read-only".to_owned(),
		link: Link::Ready,
		vault: Some("Sample vault (offline)".to_owned()),
		storage: Storage::Open,
		stats: StatsState {
			access: StatsAccess::Ready,
			approve: None,
			problem: None,
		},
		ask: StatsState {
			access: StatsAccess::Ready,
			approve: None,
			problem: None,
		},
		..Snapshot::default()
	}
}

struct WindowMeta {
	from: &'static str,
	to: &'static str,
	from_ms: i64,
	to_ms: i64,
}

fn window_meta(window: StatsWindow) -> WindowMeta {
	match window {
		StatsWindow::Day => {
			WindowMeta {
				from: "Sample day 08:00",
				to: "Sample day 20:00",
				from_ms: 28_800_000,
				to_ms: 72_000_000,
			}
		}
		StatsWindow::Week => {
			WindowMeta {
				from: "Sample Mon 08:00",
				to: "Sample Sun 20:00",
				from_ms: 28_800_000,
				to_ms: 590_400_000,
			}
		}
	}
}

fn catalog_reply(window: StatsWindow, offset: usize) -> StatsReply {
	let meta = window_meta(window);
	let all = catalog_streams(window);
	let total_streams = all.len();
	let streams = all.into_iter().skip(offset).collect();
	StatsReply {
		access: StatsAccess::Ready,
		approve: None,
		problem: None,
		summary: Some(VaultStats {
			window,
			span: window.label().to_owned(),
			from: meta.from.to_owned(),
			to: meta.to.to_owned(),
			from_ms: meta.from_ms,
			to_ms: meta.to_ms,
			streams,
			truncated: false,
			details_truncated: true,
			offset,
			total_streams,
			next_offset: None,
			fetched: String::new(),
		}),
	}
}

fn detail_reply(stream_id: &str, window: StatsWindow) -> StreamDetailReply {
	let meta = window_meta(window);
	let stream = detail_stream(stream_id, window);
	let (total_channels, total_groups) = match stream.as_ref().map(|item| &item.detail) {
		Some(StatsDetail::Numeric { channels, .. }) => (channels.len(), 0),
		Some(StatsDetail::Durations { groups, .. }) => (0, groups.len()),
		_ => (0, 0),
	};
	let problem = stream
		.is_none()
		.then(|| "That sample stream is not available.".to_owned());
	StreamDetailReply {
		access: StatsAccess::Ready,
		approve: None,
		problem,
		window,
		span: window.label().to_owned(),
		from: Some(meta.from.to_owned()),
		to: Some(meta.to.to_owned()),
		from_ms: Some(meta.from_ms),
		to_ms: Some(meta.to_ms),
		fetched: None,
		stream,
		channel_offset: 0,
		total_channels,
		next_channel_offset: None,
		group_offset: 0,
		total_groups,
		next_group_offset: None,
	}
}

fn catalog_streams(window: StatsWindow) -> Vec<StatsStream> {
	[
		"health.heart_rate",
		"apps.focus",
		"location.fix",
		"device.battery",
	]
	.into_iter()
	.filter_map(|id| {
		let mut stream = detail_stream(id, window)?;
		stream.detail = StatsDetail::Bounded;
		Some(stream)
	})
	.collect()
}

fn detail_stream(stream_id: &str, window: StatsWindow) -> Option<StatsStream> {
	match (stream_id, window) {
		("health.heart_rate", StatsWindow::Day) => {
			Some(StatsStream {
				stream: "health.heart_rate".to_owned(),
				label: "Heart rate".to_owned(),
				family: "Health".to_owned(),
				description: "Fictional sample heart rate readings.".to_owned(),
				kind: StatsKind::Series,
				count: 48,
				count_unit: "samples".to_owned(),
				first: Some("Sample day 08:10".to_owned()),
				last: Some("Sample day 19:50".to_owned()),
				first_ms: Some(29_400_000),
				last_ms: Some(71_400_000),
				detail: StatsDetail::Numeric {
					channels: vec![StatsChannel {
						name: "bpm".to_owned(),
						unit: "bpm".to_owned(),
						samples: 48,
						min: Some(54.0),
						max: Some(112.0),
						mean: Some(68.0),
					}],
					buckets: vec![
						bucket(
							"Sample day 08:00",
							28_800_000,
							"bpm",
							"bpm",
							14,
							54.0,
							64.0,
							58.0,
						),
						bucket(
							"Sample day 12:00",
							43_200_000,
							"bpm",
							"bpm",
							18,
							62.0,
							112.0,
							78.0,
						),
						bucket(
							"Sample day 16:00",
							57_600_000,
							"bpm",
							"bpm",
							16,
							58.0,
							76.0,
							66.0,
						),
					],
					channels_truncated: false,
					buckets_truncated: false,
				},
			})
		}
		("health.heart_rate", StatsWindow::Week) => {
			Some(StatsStream {
				stream: "health.heart_rate".to_owned(),
				label: "Heart rate".to_owned(),
				family: "Health".to_owned(),
				description: "Fictional sample heart rate readings.".to_owned(),
				kind: StatsKind::Series,
				count: 336,
				count_unit: "samples".to_owned(),
				first: Some("Sample Mon 08:10".to_owned()),
				last: Some("Sample Sun 19:50".to_owned()),
				first_ms: Some(29_400_000),
				last_ms: Some(589_800_000),
				detail: StatsDetail::Numeric {
					channels: vec![StatsChannel {
						name: "bpm".to_owned(),
						unit: "bpm".to_owned(),
						samples: 336,
						min: Some(52.0),
						max: Some(124.0),
						mean: Some(66.0),
					}],
					buckets: vec![
						bucket(
							"Sample Mon–Tue",
							28_800_000,
							"bpm",
							"bpm",
							96,
							53.0,
							118.0,
							65.0,
						),
						bucket(
							"Sample Wed–Thu",
							201_600_000,
							"bpm",
							"bpm",
							108,
							52.0,
							124.0,
							68.0,
						),
						bucket(
							"Sample Fri–Sun",
							374_400_000,
							"bpm",
							"bpm",
							132,
							54.0,
							116.0,
							65.0,
						),
					],
					channels_truncated: false,
					buckets_truncated: false,
				},
			})
		}
		("apps.focus", StatsWindow::Day) => {
			Some(StatsStream {
				stream: "apps.focus".to_owned(),
				label: "Focus".to_owned(),
				family: "Apps".to_owned(),
				description: "Fictional sample foreground app durations.".to_owned(),
				kind: StatsKind::Event,
				count: 16,
				count_unit: "records".to_owned(),
				first: Some("Sample day 08:45".to_owned()),
				last: Some("Sample day 19:30".to_owned()),
				first_ms: Some(31_500_000),
				last_ms: Some(70_200_000),
				detail: StatsDetail::Durations {
					group_by: "app".to_owned(),
					groups: vec![
						duration("Notes", 9, 8_100.0, "2h 15m"),
						duration("Code Editor", 5, 6_000.0, "1h 40m"),
						duration("Calendar", 2, 2_100.0, "35m"),
					],
					truncated: false,
				},
			})
		}
		("apps.focus", StatsWindow::Week) => {
			Some(StatsStream {
				stream: "apps.focus".to_owned(),
				label: "Focus".to_owned(),
				family: "Apps".to_owned(),
				description: "Fictional sample foreground app durations.".to_owned(),
				kind: StatsKind::Event,
				count: 94,
				count_unit: "records".to_owned(),
				first: Some("Sample Mon 08:30".to_owned()),
				last: Some("Sample Sun 19:30".to_owned()),
				first_ms: Some(30_600_000),
				last_ms: Some(588_600_000),
				detail: StatsDetail::Durations {
					group_by: "app".to_owned(),
					groups: vec![
						duration("Notes", 44, 40_800.0, "11h 20m"),
						duration("Code Editor", 32, 35_100.0, "9h 45m"),
						duration("Calendar", 18, 11_400.0, "3h 10m"),
					],
					truncated: false,
				},
			})
		}
		("location.fix", StatsWindow::Day) => {
			Some(StatsStream {
				stream: "location.fix".to_owned(),
				label: "Places".to_owned(),
				family: "Location".to_owned(),
				description: "Fictional sample location check-in counts.".to_owned(),
				kind: StatsKind::Event,
				count: 18,
				count_unit: "records".to_owned(),
				first: Some("Sample day 08:20".to_owned()),
				last: Some("Sample day 19:15".to_owned()),
				first_ms: Some(30_000_000),
				last_ms: Some(69_300_000),
				detail: StatsDetail::Counted,
			})
		}
		("location.fix", StatsWindow::Week) => {
			Some(StatsStream {
				stream: "location.fix".to_owned(),
				label: "Places".to_owned(),
				family: "Location".to_owned(),
				description: "Fictional sample location check-in counts.".to_owned(),
				kind: StatsKind::Event,
				count: 124,
				count_unit: "records".to_owned(),
				first: Some("Sample Mon 08:20".to_owned()),
				last: Some("Sample Sun 19:15".to_owned()),
				first_ms: Some(30_000_000),
				last_ms: Some(587_700_000),
				detail: StatsDetail::Counted,
			})
		}
		("device.battery", StatsWindow::Day) => {
			Some(StatsStream {
				stream: "device.battery".to_owned(),
				label: "Battery".to_owned(),
				family: "Device".to_owned(),
				description: "Fictional sample phone battery level readings.".to_owned(),
				kind: StatsKind::Series,
				count: 24,
				count_unit: "samples".to_owned(),
				first: Some("Sample day 08:05".to_owned()),
				last: Some("Sample day 19:55".to_owned()),
				first_ms: Some(29_100_000),
				last_ms: Some(71_700_000),
				detail: StatsDetail::Numeric {
					channels: vec![StatsChannel {
						name: "level".to_owned(),
						unit: "%".to_owned(),
						samples: 24,
						min: Some(38.0),
						max: Some(96.0),
						mean: Some(74.0),
					}],
					buckets: vec![
						bucket(
							"Sample day 08:00",
							28_800_000,
							"level",
							"%",
							12,
							68.0,
							96.0,
							84.0,
						),
						bucket(
							"Sample day 14:00",
							50_400_000,
							"level",
							"%",
							12,
							38.0,
							67.0,
							64.0,
						),
					],
					channels_truncated: false,
					buckets_truncated: false,
				},
			})
		}
		("device.battery", StatsWindow::Week) => {
			Some(StatsStream {
				stream: "device.battery".to_owned(),
				label: "Battery".to_owned(),
				family: "Device".to_owned(),
				description: "Fictional sample phone battery level readings.".to_owned(),
				kind: StatsKind::Series,
				count: 168,
				count_unit: "samples".to_owned(),
				first: Some("Sample Mon 08:05".to_owned()),
				last: Some("Sample Sun 19:55".to_owned()),
				first_ms: Some(29_100_000),
				last_ms: Some(590_100_000),
				detail: StatsDetail::Numeric {
					channels: vec![StatsChannel {
						name: "level".to_owned(),
						unit: "%".to_owned(),
						samples: 168,
						min: Some(22.0),
						max: Some(100.0),
						mean: Some(71.0),
					}],
					buckets: vec![
						bucket(
							"Sample Mon–Thu",
							28_800_000,
							"level",
							"%",
							96,
							24.0,
							100.0,
							72.0,
						),
						bucket(
							"Sample Fri–Sun",
							374_400_000,
							"level",
							"%",
							72,
							22.0,
							98.0,
							70.0,
						),
					],
					channels_truncated: false,
					buckets_truncated: false,
				},
			})
		}
		_ => None,
	}
}

#[allow(
	clippy::too_many_arguments,
	reason = "flat constructor for static sample bucket rows"
)]
fn bucket(
	start: &str,
	start_ms: i64,
	name: &str,
	unit: &str,
	samples: u64,
	min: f64,
	max: f64,
	mean: f64,
) -> StatsBucket {
	StatsBucket {
		start: start.to_owned(),
		start_ms,
		channels: vec![StatsBucketChannel {
			name: name.to_owned(),
			unit: unit.to_owned(),
			samples,
			min,
			max,
			mean,
		}],
	}
}

fn duration(group: &str, count: u64, seconds: f64, label: &str) -> StatsDuration {
	StatsDuration {
		group: Some(group.to_owned()),
		count,
		seconds,
		duration: label.to_owned(),
	}
}

fn sample_agents() -> Vec<CompanionAgentRow> {
	vec![
		CompanionAgentRow {
			id: "sample-health-coach".to_owned(),
			name: "Sample Health Coach".to_owned(),
			detail: Some("Fictional example agent · offline".to_owned()),
		},
		CompanionAgentRow {
			id: "sample-focus-analyst".to_owned(),
			name: "Sample Focus Analyst".to_owned(),
			detail: Some("Fictional example agent · offline".to_owned()),
		},
	]
}

fn sample_messages() -> Vec<CompanionMessageRow> {
	vec![
		CompanionMessageRow {
			id: "sample-msg-1".to_owned(),
			to_id: "sample-health-coach".to_owned(),
			to_name: "Sample Health Coach".to_owned(),
			question: "How was my heart rate over the past 24 hours?".to_owned(),
			submitted: "Sample day 19:55".to_owned(),
			submitted_ms: 71_700_000,
			status: CompanionReplyStatus::Answered,
			answer: Some(
				"Fictional sample reply: Heart rate averaged 68 bpm across 48 sample readings, \
				 ranging from 54 bpm in the morning to 112 bpm during a midday walk."
					.to_owned(),
			),
			answered: Some("Sample day 19:56".to_owned()),
			answered_ms: Some(71_760_000),
			citations: vec!["sample-rec-hr-01".to_owned(), "sample-rec-hr-02".to_owned()],
		},
		CompanionMessageRow {
			id: "sample-msg-2".to_owned(),
			to_id: "sample-focus-analyst".to_owned(),
			to_name: "Sample Focus Analyst".to_owned(),
			question: "Where did most of my screen focus time go?".to_owned(),
			submitted: "Sample day 18:30".to_owned(),
			submitted_ms: 66_600_000,
			status: CompanionReplyStatus::Answered,
			answer: Some(
				"Fictional sample reply: Notes had the largest share at 2h 15m across 9 records, \
				 followed by Code Editor at 1h 40m and Calendar at 35m."
					.to_owned(),
			),
			answered: Some("Sample day 18:31".to_owned()),
			answered_ms: Some(66_660_000),
			citations: vec!["sample-rec-focus-01".to_owned()],
		},
	]
}
