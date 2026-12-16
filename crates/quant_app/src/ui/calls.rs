//! Call review. The owner requests a single full transcript on demand.
//! Neither the transcript nor derived notes live in the shared snapshot.

mod notes;

use std::sync::Arc;

use leptoskit::native::Role;
use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::Get;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::TextInput;
use leptoskit::prelude::View;
use leptoskit::prelude::With;
use leptoskit::prelude::WithUntracked;
use quant_model::CallNotes;
use quant_model::Command;
use quant_model::HistoryRow;
use quant_model::Reply;
use quant_model::ReplyData;

use self::notes::Kind;
use super::State;
use super::Tab;
use super::kit;
use super::kit::Tone;
use crate::theme;
use crate::theme::Icon;

/// A single in-flight request or the view that replaced it.
#[derive(Clone, Default)]
pub struct CallPanel {
	generation: u64,
	page: Page,
}

#[derive(Clone, Default)]
enum Page {
	#[default]
	Closed,
	Loading,
	List(Vec<HistoryRow>),
	Detail(CallNotes),
	Problem(String),
}

impl CallPanel {
	/// Identify replies that arrive after locking or changing pages.
	pub fn generation(panel: RwSignal<Self>) -> u64 {
		panel.with_untracked(|p| p.generation)
	}
}

fn replace(panel: RwSignal<CallPanel>, page: Page) {
	panel.set(CallPanel {
		generation: CallPanel::generation(panel).wrapping_add(1),
		page,
	});
}

pub(super) fn clear(state: &State) {
	let panel = state.calls;
	if !panel.with_untracked(|p| matches!(p.page, Page::Closed)) {
		replace(panel, Page::Closed);
		state.call_view.select(Section::Notes);
	}
}

/// Ignore stale replies even if the same call is reopened.
pub fn finish(panel: RwSignal<CallPanel>, generation: u64, reply: Reply) {
	if !panel.with_untracked(|p| p.generation == generation && matches!(p.page, Page::Loading)) {
		return;
	}
	replace(
		panel,
		match reply.data {
			Some(ReplyData::Calls(rows)) if reply.ok => Page::List(rows),
			Some(ReplyData::CallNotes(call)) if reply.ok => Page::Detail(call),
			_ => {
				Page::Problem(
					reply
						.error
						.unwrap_or_else(|| "Could not load calls.".into()),
				)
			}
		},
	);
}

fn load(state: &State) {
	replace(state.calls, Page::Loading);
	state.call_view.select(Section::Notes);
	state.send(Command::Calls);
}

pub(super) fn open(state: &State, id: String) {
	replace(state.calls, Page::Loading);
	state.call_view.select(Section::Notes);
	state.tab.set(Tab::Calls);
	state.send(Command::CallNotes { id });
}

pub(super) fn tab(state: &State) -> Element {
	let state = state.clone();
	let snapshot = state.snapshot;
	let panel = state.calls;
	For(
		move || vec![snapshot.with(|s| s.owner.is_some())],
		|unlocked| *unlocked,
		move |unlocked| {
			if !unlocked {
				clear(&state);
				return super::locked(
					&state,
					"Calls",
					"Unlock to read your private call notes and transcripts.",
				);
			}
			if panel.with_untracked(|p| matches!(p.page, Page::Closed)) {
				load(&state);
			}
			let state = state.clone();
			For(
				move || vec![panel.with(|p| p.generation)],
				|g| *g,
				move |_| {
					panel.with_untracked(|p| {
						match &p.page {
							Page::List(rows) => list(&state, rows),
							Page::Detail(call) => detail(&state, call),
							Page::Problem(message) => {
								View()
									.class(kit::CARD)
									.child(Text(message).class(kit::PROBLEM))
									.child(reload(&state, "Back to calls"))
							}
							_ => Text("Loading calls…").class(kit::MUTED),
						}
					})
				},
			)
		},
	)
}

fn reload(state: &State, label: &'static str) -> Element {
	let state = state.clone();
	Button(label)
		.class(kit::ROW_ACTION)
		.test_id("calls-refresh")
		.on_press(move || load(&state))
}

fn capture_status(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || {
			vec![snapshot.with(|s| {
				(
					s.paused,
					s.sources.iter().find(|s| s.name == "calls").cloned(),
					s.sources.iter().find(|s| s.name == "rewind").cloned(),
				)
			})]
		},
		Clone::clone,
		move |(paused, source, rewind)| {
			let state = state.clone();
			let running = !paused && source.as_ref().is_some_and(|s| s.running);
			let detail = source.and_then(|s| s.detail).unwrap_or_default();
			let active = running && detail.starts_with("on a call");
			let label = if paused {
				"Capture paused"
			} else if active {
				"Call in progress"
			} else if running {
				"Call detection is on"
			} else {
				"Call detection is off"
			};
			let text = if paused {
				"All capture is paused until you resume.".to_owned()
			} else if active {
				format!("whelmo is {detail}. Refresh after the call ends.")
			} else if running && rewind.as_ref().is_some_and(|r| r.running) {
				"Rewind is buffering audio now. Get everyone’s permission before recording.".into()
			} else if running
				&& rewind.as_ref().and_then(|r| r.detail.as_deref()) == Some("waiting for a call")
			{
				"Rewind starts when a calling app uses the microphone. Get everyone’s permission \
				 before recording."
					.into()
			} else {
				"Check call detection and Rewind in Capture to save audio and generate notes."
					.into()
			};
			View()
				.class(format!(
					"{} flex-row items-center max-md:flex-col max-md:items-start",
					kit::HERO
				))
				.child(
					View()
						.class("flex-1 gap-2")
						.child(kit::badge(
							if running { Tone::Good } else { Tone::Warn },
							label,
						))
						.child(Text(text).class(kit::MUTED)),
				)
				.child(if active || paused {
					let action = if paused {
						Command::Resume
					} else {
						Command::Pause { minutes: None }
					};
					Button(if paused {
						"Resume capture"
					} else {
						"Pause all capture"
					})
					.class(kit::SECONDARY)
					.test_id("calls-pause")
					.on_press(move || state.send(action.clone()))
				} else {
					Button("Capture settings")
						.class(kit::SECONDARY)
						.test_id("calls-settings")
						.on_press(move || {
							clear(&state);
							state.tab.set(Tab::Capture);
						})
				})
		},
	)
}

fn list(state: &State, rows: &[HistoryRow]) -> Element {
	let mut view = View()
		.class("gap-5")
		.child(kit::page(
			"Calls",
			"Review the last seven days. Find older calls in History.",
			Some(reload(state, "Refresh")),
		))
		.child(capture_status(state));
	if rows.is_empty() {
		return view.child(kit::empty(
			Icon::Call,
			"No recent calls",
			"After a recorded call ends, open it here to review notes and search the transcript.",
		));
	}
	view = view.child(Text("RECENT CALLS").class(kit::EYEBROW));
	let mut card = View().class(kit::LIST);
	for (i, row) in rows.iter().enumerate() {
		let Some(id) = row.ids.first().cloned() else {
			continue;
		};
		let mut when = row.time.clone();
		if let Some(length) = &row.duration {
			when.push_str(" · ");
			when.push_str(length);
		}
		let state = state.clone();
		let recorded = row.badge.as_deref() == Some("Recorded");
		let mut info = View()
			.class("flex-1 min-w-0 gap-1")
			.child(Text(&row.title).class(kit::CARD_TITLE))
			.child(Text(when).class(kit::META));
		if let Some(text) = &row.text {
			info = info.child(kit::excerpt(text));
		}
		card = card.child(
			View()
				.class(if i == 0 {
					kit::LIST_FIRST
				} else {
					kit::LIST_ROW
				})
				.child(theme::tile(Icon::Call))
				.child(info)
				.child(if recorded {
					Button("Open notes")
						.class(kit::ROW_ACTION)
						.test_id(format!("call-open-{id}"))
						.on_press(move || open(&state, id.clone()))
				} else {
					kit::badge(
						Tone::Plain,
						row.badge.clone().unwrap_or_else(|| "No recording".into()),
					)
				}),
		);
	}
	view.child(card)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Section {
	Notes,
	Transcript(Option<usize>),
	Context,
}

/// Keep the selection and search draft across a full window redraw.
#[derive(Clone, Copy)]
pub(super) struct Review {
	section: RwSignal<Section>,
	query: RwSignal<String>,
	page: RwSignal<usize>,
}

impl Review {
	pub(super) fn new() -> Self {
		Self {
			section: RwSignal::new(Section::Notes),
			query: RwSignal::new(String::new()),
			page: RwSignal::new(0),
		}
	}

	fn select(self, target: Section) {
		self.query.set(String::new());
		self.page.set(match target {
			Section::Transcript(Some(i)) => i / PAGE,
			_ => 0,
		});
		self.section.set(target);
	}
}

fn detail(state: &State, call: &CallNotes) -> Element {
	let review = state.call_view;
	let state_play = state.clone();
	let play = call.play.clone().map(|id| {
		Button("Play audio")
			.class(kit::SECONDARY)
			.test_id("call-play")
			.on_press(move || state_play.send(Command::Play { id: id.clone() }))
	});
	let parts = Arc::new(notes::passages(&call.transcript));
	let cues = call.cues.clone();
	let status = call.status.clone();
	let header = View()
		.class("gap-4")
		.child(
			View()
				.class("flex-row items-center justify-between")
				.child(reload(state, "All calls"))
				.child(kit::badge(Tone::Good, "On this computer")),
		)
		.child(kit::page(&call.provider, &call.when, play));
	View().class("gap-5").child(header).child(For(
		move || vec![review.section.get()],
		|s| *s,
		move |current| {
			let mut tabs = View()
				.class(kit::SEGMENTS_FULL)
				.role(Role::RadioGroup)
				.accessibility_label("Call view");
			for (label, target) in [
				("Notes", Section::Notes),
				("Transcript", Section::Transcript(None)),
				("Context", Section::Context),
			] {
				tabs = tabs.child(kit::option_fill(
					label,
					std::mem::discriminant(&target) == std::mem::discriminant(&current),
					format!("call-{label}"),
					move || review.select(target),
				));
			}
			let content = match current {
				Section::Context => context(&cues),
				_ if parts.is_empty() => {
					kit::empty(
						Icon::Mic,
						"No transcript yet",
						status.as_deref().unwrap_or("No speech was detected."),
					)
				}
				Section::Notes => summary(&parts, review),
				Section::Transcript(selected) => transcript(Arc::clone(&parts), selected, review),
			};
			View().class("gap-4").child(tabs).child(content)
		},
	))
}

fn summary(parts: &[String], review: Review) -> Element {
	let groups = notes::highlights(parts);
	if groups.is_empty() {
		return kit::empty(
			Icon::Note,
			"No highlights found",
			"Open Transcript to read the conversation.",
		);
	}
	let mut view = View().class("gap-4").child(
		Text("Selected from the transcript. Choose a line to read it in context.")
			.class(kit::MUTED),
	);
	for (kind, indices) in groups {
		let (label, icon, color) = match kind {
			Kind::Key => ("Key points", Icon::Note, "#B7AEFF"),
			Kind::Decision => ("Decisions", Icon::Check, "#5BE0B3"),
			Kind::Action => ("Follow-ups", Icon::Forward, "#FFC46B"),
			Kind::Question => ("Questions", Icon::Chat, "#99CBFF"),
		};
		let mut group = View()
			.class("gap-2 px-4 py-3 rounded-2xl border border-[#2A2560] bg-[#17143A]")
			.child(
				View()
					.class("flex-row items-center gap-2")
					.child(theme::icon(icon, "w-4 h-4 text-[#CFCBF2]"))
					.child(Text(label).class(format!("text-sm font-semibold text-[{color}]"))),
			);
		for i in indices {
			group = group.child(
				Pressable(format!("Read passage {} in transcript", i + 1))
					.class("flex-row items-center gap-3 py-1 rounded-lg hover:bg-[#252059]")
					.test_id(format!("quote-{i}"))
					.on_press(move || review.select(Section::Transcript(Some(i))))
					.child(Text(&parts[i]).class(format!("flex-1 {}", kit::BODY)))
					.child(Text(format!("§ {}", i + 1)).class(kit::META)),
			);
		}
		view = view.child(group);
	}
	view
}

fn context(cues: &[(String, String)]) -> Element {
	let mut view = View()
		.class(kit::CARD)
		.child(Text("On-screen activity").class(kit::CARD_TITLE))
		.child(
			Text(
				"Times start when the call was detected. whelmo reads visible controls and \
				 notifications from saved screen text. It can miss or misread them.",
			)
			.class(kit::MUTED),
		);
	if cues.is_empty() {
		return view.child(Text("No matching controls or reactions were found.").class(kit::BODY));
	}
	for (time, label) in cues {
		view = view.child(
			View()
				.class("flex-row items-center gap-4 py-2 border-t border-[#2A2560]")
				.child(Text(time).class(kit::META))
				.child(theme::icon(
					if label.starts_with("Camera") {
						Icon::Screen
					} else {
						Icon::Chat
					},
					"w-4 h-4 text-[#B7AEFF]",
				))
				.child(Text(label).class(kit::BODY)),
		);
	}
	view
}

const PAGE: usize = 6;

fn transcript(parts: Arc<Vec<String>>, selected: Option<usize>, review: Review) -> Element {
	let Review { query, page, .. } = review;
	View()
		.class("gap-4")
		.child(
			View()
				.class(kit::FIELD)
				.child(theme::icon(Icon::Search, "w-4 h-4 text-[#B4AEE0]"))
				.child(
					TextInput()
						.class(kit::INPUT)
						.bind_value(move || query.get())
						.placeholder("Find in transcript")
						.test_id("call-search")
						.accessibility_label("Find in transcript")
						.on_change(move |s: &str| {
							page.set(0);
							query.set(s.to_owned());
						}),
				),
		)
		.child(For(
			move || vec![(query.get(), page.get())],
			Clone::clone,
			move |(query, number)| {
				let query = query.trim().to_lowercase();
				let matches: Vec<_> = parts
					.iter()
					.enumerate()
					.filter(|(_, s)| query.is_empty() || s.to_lowercase().contains(&query))
					.collect();
				if matches.is_empty() {
					return Text("No matching passages.").class(kit::MUTED);
				}
				let pages = matches.len().div_ceil(PAGE);
				let number = number.min(pages - 1);
				let mut nav = View().class("flex-row items-center gap-3").child(
					Text(format!(
						"Page {} of {pages}  ·  {} {}",
						number + 1,
						matches.len(),
						if matches.len() == 1 {
							"passage"
						} else {
							"passages"
						}
					))
					.class(format!("flex-1 {}", kit::META)),
				);
				if number > 0 {
					nav = nav.child(
						Button("Previous")
							.class(kit::ROW_ACTION)
							.test_id("call-prev")
							.on_press(move || page.set(number - 1)),
					);
				}
				if number + 1 < pages {
					nav = nav.child(
						Button("Next")
							.class(kit::ROW_ACTION)
							.test_id("call-next")
							.on_press(move || page.set(number + 1)),
					);
				}
				let mut lines = View().class(kit::LIST);
				for (i, text) in matches.into_iter().skip(number * PAGE).take(PAGE) {
					let active = selected == Some(i);
					lines =
						lines.child(
							View()
								.class(if active {
									"flex-row gap-3 px-4 py-3 rounded-xl border border-[#9D90FF] \
									 bg-[#2A2466]"
								} else {
									"flex-row gap-3 px-4 py-3"
								})
								.test_id(format!("passage-{i}"))
								.child(Text(format!("§ {}", i + 1)).class(
									"w-10 text-xs leading-[22px] font-semibold text-[#B7AEFF]",
								))
								.child(Text(text).class(format!("flex-1 {}", kit::BODY))),
						);
				}
				View().class("gap-3").child(nav).child(lines)
			},
		))
}
