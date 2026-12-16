//! The History tab: everything Quant captured, a day at a time, and the
//! controls to delete any of it.
//!
//! Deleting is two taps everywhere: the first turns the row (or the span)
//! into a question, the second deletes. Nothing goes on one stray click, and
//! nothing asks through a modal dialog.
//!
//! Each part of the tab is its own region, keyed on what it shows, so a
//! reply rebuilds the list without taking the search field's focus.

use leptoskit::native::Role;
use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Dimension;
use leptoskit::prelude::Element;
use leptoskit::prelude::Get;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::TextInput;
use leptoskit::prelude::View;
use leptoskit::prelude::With;
use quant_model::Command;
use quant_model::HistoryFilter;
use quant_model::HistoryKind;
use quant_model::HistoryQuery;
use quant_model::HistoryRow;
use quant_model::HistoryView;
use quant_model::Reply;
use quant_model::ReplyData;
use quant_model::Span;

use super::State;
use super::kit;
use super::kit::CARD;
use super::kit::DANGER;
use super::kit::EYEBROW;
use super::kit::LIST;
use super::kit::LIST_FIRST;
use super::kit::LIST_ROW;
use super::kit::META;
use super::kit::MUTED;
use super::kit::PROBLEM;
use super::kit::QUIET_DANGER;
use super::kit::ROW_TITLE;
use super::kit::SECONDARY;
use super::kit::SEGMENTS_FULL;
use super::locked;
use crate::theme;
use crate::theme::Icon;

/// How far back the day arrows go.
const OLDEST_DAY: u32 = 60;
/// The tallest bar in the hour strip, in points.
const BAR: f32 = 40.0;

/// What the History tab holds between replies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct HistoryPanel {
	/// What is shown, or being fetched.
	pub query: HistoryQuery,
	/// The last answer.
	pub view: Option<HistoryView>,
	/// Whether an answer is on its way.
	pub loading: bool,
	/// A delete waiting for its second tap.
	pub confirm: Option<Pending>,
	/// Why the last fetch failed.
	pub problem: Option<String>,
}

/// A delete the owner has asked for once.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pending {
	/// One row, by its first id.
	Row(String),
	/// A stretch of time.
	Span(Span),
}

/// Fetch the history for `query`, keeping what is shown until it arrives.
pub fn load(state: &State, query: HistoryQuery) {
	let view = state.history.get_untracked().view;
	state.history.set(HistoryPanel {
		query: query.clone(),
		view,
		loading: true,
		confirm: None,
		problem: None,
	});
	state.send(Command::History(query));
}

/// Take a history reply, unless the owner has since asked for another.
pub fn finish(panel: RwSignal<HistoryPanel>, reply: Reply) {
	let mut next = panel.get_untracked();
	match reply.data {
		Some(ReplyData::History(view)) if reply.ok => {
			if view.query != next.query {
				return;
			}
			next.view = Some(view);
			next.problem = None;
		}
		_ => {
			next.problem = Some(
				reply
					.error
					.unwrap_or_else(|| "whelmo didn't return your history. Try again.".to_owned()),
			);
		}
	}
	next.loading = false;
	panel.set(next);
}

/// The tab.
pub fn tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	For(
		move || vec![snapshot.with(|s| s.owner.is_some())],
		|unlocked| *unlocked,
		move |unlocked| {
			if !unlocked {
				// Locking hides the history and drops it from memory.
				if state.history.get_untracked() != HistoryPanel::default() {
					state.history.set(HistoryPanel::default());
				}
				return locked(
					&state,
					"History",
					"Your history is private, even from this window. Unlock to see what whelmo \
					 captured and delete any of it.",
				);
			}
			let panel = state.history.get_untracked();
			if panel.view.is_none() && !panel.loading {
				load(&state, panel.query);
			}
			unlocked_view(&state)
		},
	)
}

fn unlocked_view(state: &State) -> Element {
	let panel = state.history;
	let (top, spans, list) = (state.clone(), state.clone(), state.clone());
	View()
		.class("gap-5 max-md:gap-3")
		.child(kit::page(
			"History",
			"Everything whelmo captured, kept only on this computer. Find any moment, or delete \
			 it for good.",
			None,
		))
		.child(search(state))
		.child(View().class(format!("{CARD} max-md:p-4")).child(For(
			move || vec![panel.with(Top::of)],
			Clone::clone,
			move |part| controls(&top, &part),
		)))
		.child(For(
			move || vec![panel.with(|p| (p.query.clone(), p.confirm.clone()))],
			Clone::clone,
			move |(query, confirm)| spans_view(&spans, &query, confirm.as_ref()),
		))
		.child(For(
			move || vec![panel.get()],
			Clone::clone,
			move |panel| rows(&list, &panel),
		))
}

/// The search field. It is built once per unlock, outside the regions a
/// reply rebuilds, so typing keeps its focus.
fn search(state: &State) -> Element {
	let state = state.clone();
	let typed = state.history.with(|panel| panel.query.search.clone());
	let input = TextInput()
		.class("flex-1 h-11 bg-transparent border-0 text-sm text-[#F4F1FF]")
		.value(typed)
		.placeholder("Search what was said, typed or on screen")
		.accessibility_label("Search your history")
		.test_id("history-search")
		.on_change(move |text: &str| {
			let query = state.history.get_untracked().query;
			if text == query.search {
				return;
			}
			load(
				&state,
				HistoryQuery {
					search: text.to_owned(),
					hour: None,
					..query
				},
			);
		});
	View()
		.class(
			"flex-row items-center gap-2 pl-3.5 pr-3 rounded-xl border border-[#756BC2] \
			 bg-[#0B0A1F]",
		)
		.child(theme::icon(
			Icon::Search,
			"w-[18px] h-[18px] text-[#9A93D0]",
		))
		.child(input)
}

/// What the controls show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Top {
	query: HistoryQuery,
	label: String,
	total: Option<u64>,
	loading: bool,
	hours: Vec<u32>,
}

impl Top {
	fn of(panel: &HistoryPanel) -> Self {
		let query = panel.query.clone();
		// What was shown for another day must not label this one.
		let current = panel
			.view
			.as_ref()
			.filter(|view| view.query.day == query.day);
		Self {
			label: current.map_or_else(|| day_name(query.day), |view| view.day_label.clone()),
			total: current.map(|view| view.total),
			loading: panel.loading,
			hours: current.map(|view| view.hours.clone()).unwrap_or_default(),
			query,
		}
	}
}

fn day_name(day: u32) -> String {
	match day {
		0 => "Today".to_owned(),
		1 => "Yesterday".to_owned(),
		n => format!("{n} days ago"),
	}
}

/// A round arrow button for stepping a day.
fn day_step(icon: Icon, label: &str, enabled: bool, test: &str) -> Element {
	Pressable(label.to_owned())
		.class(if enabled {
			"w-8 h-8 items-center justify-center rounded-lg border border-[#756BC2] bg-[#1E1A4A] \
			 hover:bg-[#2A2466] active:bg-[#2A2466]"
		} else {
			"w-8 h-8 items-center justify-center rounded-lg border border-[#3A3380] opacity-40"
		})
		.enabled(enabled)
		.test_id(test.to_owned())
		.child(theme::icon(icon, "w-4 h-4 text-[#F4F1FF]"))
}

/// The day, the hour strip and the filters.
fn controls(state: &State, top: &Top) -> Element {
	let query = &top.query;
	let (older, newer) = (state.clone(), state.clone());
	let (older_query, newer_query) = (query.clone(), query.clone());
	let day = View()
		.class("flex-row items-center justify-between gap-2")
		.child(
			View()
				.class("flex-row items-center gap-3")
				.child(
					day_step(
						Icon::Back,
						"The day before",
						query.day < OLDEST_DAY,
						"history-older",
					)
					.on_press(move || {
						load(
							&older,
							HistoryQuery {
								day: older_query.day + 1,
								hour: None,
								..older_query.clone()
							},
						);
					}),
				)
				.child(
					Text(&top.label)
						.class("min-w-[72px] text-center text-[15px] font-semibold text-[#F4F1FF]")
						.test_id("history-day"),
				)
				.child(
					day_step(
						Icon::Forward,
						"The day after",
						query.day > 0,
						"history-newer",
					)
					.on_press(move || {
						load(
							&newer,
							HistoryQuery {
								day: newer_query.day.saturating_sub(1),
								hour: None,
								..newer_query.clone()
							},
						);
					}),
				),
		)
		.child(
			Text(match (top.loading, top.total) {
				(true, _) | (false, None) => "Looking…".to_owned(),
				(false, Some(total)) => items(total),
			})
			.class(META)
			.test_id("history-total"),
		);
	// The shared segmented frame wraps, so every filter stays inside the
	// card at the window's narrowest width.
	let filters = View()
		.role(Role::RadioGroup)
		.aria_label("Filter what History shows")
		.class(SEGMENTS_FULL)
		.children(HistoryFilter::ALL.into_iter().map(|filter| {
			let state = state.clone();
			let query = query.clone();
			kit::option_fill(
				filter.label(),
				filter == query.filter,
				format!("history-filter-{}", filter.label()),
				move || {
					load(
						&state,
						HistoryQuery {
							filter,
							..query.clone()
						},
					);
				},
			)
		}));
	View()
		.class("gap-4 max-md:gap-3")
		.child(day)
		.children(
			(top.hours.iter().any(|count| *count > 0) || query.hour.is_some())
				.then(|| hours(state, query, &top.hours)),
		)
		.child(filters)
}

/// One bar per hour of the day: pressing one narrows the list to that hour,
/// and pressing the chosen one shows the whole day again. The chosen hour
/// keeps its outline and tint even when it holds nothing, so the shown hour
/// never rests on a bar's height or its colour alone.
fn hours(state: &State, query: &HistoryQuery, counts: &[u32]) -> Element {
	let busiest = counts.iter().copied().max().unwrap_or(1).max(1);
	let bars = (0..24u8).map(|hour| hour_bar(state, query, counts, hour, busiest));
	let labels = View().class("flex-row justify-between").children(
		["00:00", "06:00", "12:00", "18:00", "24:00"]
			.into_iter()
			.map(|label| Text(label).class(META)),
	);
	View()
		.class("gap-1.5")
		.child(
			View()
				.class("gap-0")
				.child(
					View()
						.class("flex-row items-end gap-[3px]")
						.role(Role::Group)
						.aria_label("Captures by hour")
						.children(bars),
				)
				.child(View().class("h-px bg-[#6E6AA8]")),
		)
		.child(labels)
}

/// An hour's bar: its height is the count, and its frame, fill and pressed
/// state say whether it is the hour being shown.
fn hour_bar(
	state: &State,
	query: &HistoryQuery,
	counts: &[u32],
	hour: u8,
	busiest: u32,
) -> Element {
	let count = counts.get(usize::from(hour)).copied().unwrap_or(0);
	let selected = query.hour == Some(hour);
	let state = state.clone();
	let query = query.clone();
	Pressable(format!("{hour:02}:00, {}", items(u64::from(count))))
		.aria_pressed(selected)
		.class(if selected {
			"flex-1 items-center justify-end rounded-[3px] border border-[#FF7A59] bg-[#221E4F]"
		} else {
			"flex-1 items-center justify-end rounded-[3px]"
		})
		.with_style(|style| style.height = Dimension::Points(BAR))
		.test_id(format!("history-hour-{hour}"))
		.on_press(move || {
			load(
				&state,
				HistoryQuery {
					hour: (!selected).then_some(hour),
					..query.clone()
				},
			);
		})
		.child(
			View()
				.class(if selected {
					"w-full rounded-sm bg-[#FF7A59]"
				} else if count == 0 {
					"w-full"
				} else {
					"w-full rounded-sm bg-[#8B7CFF]"
				})
				.with_style(move |style| {
					style.height = Dimension::Points(bar_height(count, busiest));
				}),
		)
}

/// A bar's height: a square-root scale keeps a quiet hour visible next to a
/// busy one, and an empty hour leaves only the baseline.
fn bar_height(count: u32, busiest: u32) -> f32 {
	if count == 0 {
		return 0.0;
	}
	let share = f64::from(count) / f64::from(busiest.max(1));
	#[expect(clippy::cast_possible_truncation, reason = "a share of 40 points")]
	let height = (f64::from(BAR) * share.sqrt()) as f32;
	height.max(4.0)
}

/// The selected hour's banner, or the day's quick deletes. A chosen hour
/// replaces the recent-delete card; its banner still offers the way back to
/// the whole day, and each row keeps its own delete button.
fn spans_view(state: &State, query: &HistoryQuery, confirm: Option<&Pending>) -> Element {
	query.hour.map_or_else(
		|| forget_recent(state, confirm),
		|hour| hour_banner(state, query, confirm, hour),
	)
}

/// Quick deletes for the moments people most often regret.
fn forget_recent(state: &State, confirm: Option<&Pending>) -> Element {
	if let Some(Pending::Span(span @ Span::Recent { .. })) = confirm {
		return confirm_span(state, *span, "history-recent");
	}
	View()
		.class("flex-row flex-wrap items-center gap-2 px-4 py-3 rounded-xl border border-[#2A2560]")
		.child(theme::icon(Icon::Trash, "w-4 h-4 text-[#FF8FA3]"))
		.child(Text("Delete the last").class("pr-1 text-[13px] font-medium text-[#FF8FA3]"))
		.children(
			[(15, "15 min"), (60, "1 hour"), (24 * 60, "24 hours")]
				.into_iter()
				.map(|(minutes, label)| {
					let state = state.clone();
					Button(label)
						.class(QUIET_DANGER)
						.accessibility_label(format!("Delete the last {label}"))
						.test_id(format!("forget-recent-{minutes}"))
						.on_press(move || ask(&state, Pending::Span(Span::Recent { minutes })))
				}),
		)
		.child(Text("You confirm before anything goes.").class(META))
}

/// The selected hour: show the day again, or delete the whole hour.
fn hour_banner(
	state: &State,
	query: &HistoryQuery,
	confirm: Option<&Pending>,
	hour: u8,
) -> Element {
	let span = Span::Day {
		day: query.day,
		hour: Some(hour),
	};
	if confirm == Some(&Pending::Span(span)) {
		return confirm_span(state, span, "history-hour");
	}
	let (all_day, delete) = (state.clone(), state.clone());
	let query = query.clone();
	View()
		.class(
			"flex-row flex-wrap items-center justify-between gap-2 px-4 py-3 rounded-xl border \
			 border-[#3A3380] bg-[#1E1A4A]",
		)
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(theme::icon(Icon::Clock, "w-4 h-4 text-[#B7AEFF]"))
				.child(Text(hour_range(hour)).class(ROW_TITLE)),
		)
		.child(
			View()
				.class("flex-row gap-2")
				.child(
					Button("Whole day")
						.class(SECONDARY)
						.test_id("history-whole-day")
						.on_press(move || {
							load(
								&all_day,
								HistoryQuery {
									hour: None,
									..query.clone()
								},
							);
						}),
				)
				.child(
					Button("Delete this hour")
						.class(QUIET_DANGER)
						.test_id("history-delete-hour")
						.on_press(move || ask(&delete, Pending::Span(span))),
				),
		)
}

fn hour_range(hour: u8) -> String {
	format!("{hour:02}:00 – {:02}:00", (u16::from(hour) + 1) % 24)
}

fn confirm_span(state: &State, span: Span, id: &str) -> Element {
	let question = match span {
		Span::Recent { minutes } if minutes >= 24 * 60 => {
			"Delete everything from the last 24 hours, on every device?".to_owned()
		}
		Span::Recent { minutes: 60 } => {
			"Delete everything from the last hour, on every device?".to_owned()
		}
		Span::Recent { minutes } => {
			format!("Delete everything from the last {minutes} minutes, on every device?")
		}
		Span::Day {
			hour: Some(hour), ..
		} => {
			format!(
				"Delete everything from {}, on every device?",
				hour_range(hour)
			)
		}
		Span::Day { hour: None, .. } => "Delete this whole day, on every device?".to_owned(),
	};
	let (yes, no) = (state.clone(), state.clone());
	View()
		.class("gap-3 p-4 rounded-xl border border-[#7A2E45] bg-[#2A1220]")
		.test_id(format!("{id}-question"))
		.child(Text(question).class(ROW_TITLE).role(Role::Alert))
		.child(
			Text(
				"Recordings, transcripts, screenshots and readings from then go for good, along \
				 with summaries made from them. This can't be undone.",
			)
			.class(MUTED),
		)
		.child(
			View()
				.class("flex-row flex-wrap justify-end gap-2")
				.child(
					Button("Keep")
						.class(SECONDARY)
						.test_id(format!("{id}-keep"))
						.on_press(move || cancel(&no)),
				)
				.child(
					Button("Delete for good")
						.class(DANGER)
						.test_id(format!("{id}-confirm"))
						.on_press(move || forget(&yes, Command::ForgetSpan(span))),
				),
		)
}

fn rows(state: &State, panel: &HistoryPanel) -> Element {
	if let Some(problem) = &panel.problem {
		return View()
			.class(CARD)
			.child(Text(problem).class(PROBLEM).test_id("history-problem"));
	}
	let Some(view) = &panel.view else {
		return Text("Looking through your history…").class(MUTED);
	};
	if view.rows.is_empty() {
		return kit::empty(Icon::Clock, "Nothing here", &empty(&view.query))
			.test_id("history-empty");
	}
	let mut list = View().class("gap-5 max-md:gap-3");
	let mut group: Option<(u8, Element)> = None;
	for row in &view.rows {
		let asked = matches!(&panel.confirm, Some(Pending::Row(id)) if row.ids.first() == Some(id));
		let first = group.as_ref().is_none_or(|(hour, _)| *hour != row.hour);
		if first {
			if let Some((hour, card)) = group.take() {
				list = list.child(hour_group(hour, card));
			}
			group = Some((row.hour, View().class(LIST)));
		}
		if let Some((hour, card)) = group.take() {
			group = Some((hour, card.child(row_card(state, row, asked, first))));
		}
	}
	if let Some((hour, card)) = group {
		list = list.child(hour_group(hour, card));
	}
	if view.truncated {
		list = list.child(
			Text("Showing the newest items. Pick an hour above to see the rest of it.")
				.class(MUTED),
		);
	}
	list
}

/// An hour's heading and its card of rows.
fn hour_group(hour: u8, card: Element) -> Element {
	View()
		.class("gap-2")
		.child(Text(format!("{hour:02}:00")).class(EYEBROW))
		.child(card)
}

fn empty(query: &HistoryQuery) -> String {
	let when = match (query.day, query.hour) {
		(_, Some(hour)) => format!("between {}", hour_range(hour).replace(" – ", " and ")),
		(0, None) => "today".to_owned(),
		(1, None) => "yesterday".to_owned(),
		(_, None) => "that day".to_owned(),
	};
	if !query.search.trim().is_empty() {
		format!("Nothing {when} matches “{}”.", query.search.trim())
	} else if query.filter == HistoryFilter::All {
		format!("Nothing was captured {when}.")
	} else {
		format!("No {} {when}.", query.filter.label().to_lowercase())
	}
}

fn row_card(state: &State, row: &HistoryRow, asked: bool, first: bool) -> Element {
	let id_first = row.ids.first().cloned().unwrap_or_default();
	let mut meta = row.time.clone();
	if let Some(duration) = &row.duration {
		meta.push_str(" · ");
		meta.push_str(duration);
	}
	if let Some(source) = &row.source {
		meta.push_str(" · ");
		meta.push_str(source);
	}
	if let Some(badge) = &row.badge {
		meta.push_str(" · ");
		meta.push_str(&badge_words(badge));
	}
	// The same anatomy as a clip: title and when beside the actions, then
	// what was said across the whole row.
	let head = View()
		.class("flex-1 gap-0.5 pt-1")
		.child(Text(&row.title).class(ROW_TITLE))
		.child(Text(meta).class(META));
	let actions = (!asked).then(|| {
		let mut actions = View().class("flex-row flex-wrap items-center gap-2");
		if row.kind == HistoryKind::Call {
			let state = state.clone();
			let id = id_first.clone();
			actions = actions.child(
				Button("Notes")
					.class(kit::ROW_ACTION)
					.test_id(format!("history-notes-{id}"))
					.on_press(move || super::calls::open(&state, id.clone())),
			);
		}
		if let Some(clip) = row.play.clone() {
			let state = state.clone();
			actions = actions.child(
				Pressable(format!("Play {}", row.title))
					.class(
						"flex-row items-center gap-1.5 min-h-[32px] px-3 rounded-lg border \
						 border-[#756BC2] bg-[#1E1A4A] hover:bg-[#2A2466] active:bg-[#2A2466]",
					)
					.test_id(format!("history-play-{id_first}"))
					.on_press(move || state.send(Command::Play { id: clip.clone() }))
					.child(theme::icon(Icon::Play, "w-3.5 h-3.5 text-[#F4F1FF]"))
					.child(Text("Play").class("text-[13px] font-medium text-[#F4F1FF]")),
			);
		}
		let state = state.clone();
		let id = id_first.clone();
		actions.child(kit::icon_action(
			Icon::Trash,
			format!("Delete {}", row.title),
			true,
			format!("forget-{id_first}"),
			move || ask(&state, Pending::Row(id.clone())),
		))
	});
	let mut body = View()
		.class("flex-1 gap-1")
		.child(
			View()
				.class("flex-row items-start gap-3")
				.child(head)
				.children(actions),
		)
		.children(
			row.text
				.as_ref()
				.map(|text| View().class("pt-1").child(kit::excerpt(text))),
		);
	if asked {
		let (yes, no) = (state.clone(), state.clone());
		let ids = row.ids.clone();
		let what = if row.ids.len() > 1 {
			format!("Delete all {} for good?", row.ids.len())
		} else {
			"Delete this for good?".to_owned()
		};
		body = body.child(
			View()
				.class("gap-2 pt-2")
				.child(
					Text(what)
						.class("text-[13px] font-semibold text-[#FF8FA3]")
						.role(Role::Alert),
				)
				.child(
					View()
						.class("flex-row flex-wrap justify-end gap-2")
						.child(
							Button("Keep")
								.class(SECONDARY)
								.test_id(format!("forget-keep-{id_first}"))
								.on_press(move || cancel(&no)),
						)
						.child(
							Button("Delete")
								.class(DANGER)
								.test_id(format!("forget-confirm-{id_first}"))
								.on_press(move || {
									forget(&yes, Command::Forget { ids: ids.clone() });
								}),
						),
				),
		);
	}
	let frame = match (asked, first) {
		(true, true) => "flex-row items-start gap-3 px-5 py-4 bg-[#2A1220]",
		(true, false) => {
			"flex-row items-start gap-3 px-5 py-4 border-t border-[#2A2560] bg-[#2A1220]"
		}
		(false, true) => LIST_FIRST,
		(false, false) => LIST_ROW,
	};
	View()
		.class(frame)
		.test_id(format!("history-row-{id_first}"))
		.child(mark(row.kind))
		.child(body)
}

/// What a row's note means, as a few words after its time: a recorded call
/// keeps its audio.
fn badge_words(badge: &str) -> String {
	match badge {
		"Recorded" => "audio kept".to_owned(),
		"Not recorded" => "no audio kept".to_owned(),
		other => other.to_lowercase(),
	}
}

/// The icon tile beside a row: what kind of thing it is.
fn mark(kind: HistoryKind) -> Element {
	let icon = match kind {
		HistoryKind::Speech => Icon::Mic,
		HistoryKind::Moment => Icon::Clip,
		HistoryKind::Call => Icon::Call,
		HistoryKind::Screen => Icon::Screen,
		HistoryKind::App => Icon::Apps,
		HistoryKind::Place => Icon::Pin,
		HistoryKind::Note => Icon::Note,
		HistoryKind::Reading => Icon::Pulse,
	};
	theme::tile(icon)
}

fn ask(state: &State, pending: Pending) {
	let mut panel = state.history.get_untracked();
	panel.confirm = Some(pending);
	state.history.set(panel);
}

fn cancel(state: &State) {
	let mut panel = state.history.get_untracked();
	panel.confirm = None;
	state.history.set(panel);
}

fn forget(state: &State, command: Command) {
	let mut panel = state.history.get_untracked();
	panel.confirm = None;
	panel.loading = true;
	state.history.set(panel);
	// The guest fetches the history again once the delete is done (see
	// `crate::entry`), so what remains shows straight away.
	state.send(command);
}

/// "No items", "1 item", "1,204 items".
pub fn items(count: u64) -> String {
	match count {
		0 => "No items".to_owned(),
		1 => "1 item".to_owned(),
		n => format!("{} items", thousands(n)),
	}
}

fn thousands(n: u64) -> String {
	let digits = n.to_string();
	let mut out = String::with_capacity(digits.len() + digits.len() / 3);
	for (index, digit) in digits.chars().enumerate() {
		if index > 0 && (digits.len() - index) % 3 == 0 {
			out.push(',');
		}
		out.push(digit);
	}
	out
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::Mutex;

	use leptoskit::native::NativeKind;
	use leptoskit::native::Tristate;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	/// The window's state and the commands it sends.
	fn state() -> (State, Arc<Mutex<Vec<Command>>>) {
		let sent = Arc::new(Mutex::new(Vec::new()));
		let log = Arc::clone(&sent);
		let state = State::new(Arc::new(move |command| log.lock().unwrap().push(command)));
		(state, sent)
	}

	/// A day where only the afternoon holds anything.
	fn afternoon() -> [u32; 24] {
		let mut counts = [0; 24];
		counts[13] = 4;
		counts[14] = 2;
		counts
	}

	fn captured(query: HistoryQuery, hours: Vec<u32>) -> HistoryPanel {
		HistoryPanel {
			view: Some(HistoryView {
				query: query.clone(),
				day_label: "Today".into(),
				rows: Vec::new(),
				hours,
				truncated: false,
				total: 6,
			}),
			query,
			..HistoryPanel::default()
		}
	}

	/// The controls as they lay out at `width`, driven by `state`.
	fn controls_tester(state: &State, part: &Top, width: f32) -> WidgetTester {
		let (shown, part) = (state.clone(), part.clone());
		WidgetTester::new(move || controls(&shown, &part), width, 900.0).unwrap()
	}

	#[test]
	fn hour_bars_are_labelled_toggles_that_say_which_hour_is_shown() {
		let (state, sent) = state();
		let (shown, log) = (state.clone(), Arc::clone(&sent));
		let query = HistoryQuery::default();
		let counts = afternoon();
		let mut tester =
			WidgetTester::new(move || hours(&shown, &query, &counts), 520.0, 240.0).unwrap();
		// The strip is one named group of toggle buttons, not a tab list.
		tester.get_by_role(Role::Group, "Captures by hour").unwrap();
		let busy = tester.get_by_test_id("history-hour-13").unwrap();
		assert_eq!(busy.kind, NativeKind::Pressable);
		assert_eq!(
			busy.props.accessibility_label.as_deref(),
			Some("13:00, 4 items")
		);
		assert_eq!(
			busy.props.aria().role,
			None,
			"the bar is a plain button, not a tab"
		);
		assert_eq!(
			busy.props.aria().effective_role(busy.kind),
			Some(Role::Button)
		);
		assert_eq!(busy.props.aria().pressed, Some(Tristate::False));
		let quiet = tester.get_by_test_id("history-hour-2").unwrap();
		assert_eq!(quiet.kind, NativeKind::Pressable);
		assert_eq!(
			quiet.props.accessibility_label.as_deref(),
			Some("02:00, No items")
		);

		tester.tap(&Finder::test_id("history-hour-13")).unwrap();
		assert_eq!(
			log.lock().unwrap().as_slice(),
			[Command::History(HistoryQuery {
				hour: Some(13),
				..HistoryQuery::default()
			})]
		);
	}

	#[test]
	fn pressing_the_shown_hour_shows_the_whole_day_again() {
		let (state, sent) = state();
		let (shown, log) = (state.clone(), Arc::clone(&sent));
		let query = HistoryQuery {
			hour: Some(13),
			..HistoryQuery::default()
		};
		let counts = afternoon();
		let mut tester =
			WidgetTester::new(move || hours(&shown, &query, &counts), 520.0, 240.0).unwrap();
		let chosen = tester.get_by_test_id("history-hour-13").unwrap();
		assert_eq!(chosen.props.aria().pressed, Some(Tristate::True));
		let other = tester.get_by_test_id("history-hour-14").unwrap();
		assert_eq!(other.props.aria().pressed, Some(Tristate::False));

		tester.tap(&Finder::test_id("history-hour-13")).unwrap();
		assert_eq!(
			log.lock().unwrap().as_slice(),
			[Command::History(HistoryQuery {
				hour: None,
				..HistoryQuery::default()
			})],
			"pressing the shown hour clears the filter"
		);
	}

	#[test]
	fn the_shown_hour_stays_on_screen_when_it_holds_nothing() {
		let (narrowed, _) = state();
		let query = HistoryQuery {
			hour: Some(3),
			..HistoryQuery::default()
		};
		narrowed.history.set(captured(query.clone(), vec![0; 24]));
		let top = Top::of(&narrowed.history.get_untracked());
		assert!(top.hours.iter().all(|count| *count == 0));
		let tester = controls_tester(&narrowed, &top, 312.0);
		let chosen = tester.get_by_test_id("history-hour-3").unwrap();
		assert_eq!(chosen.props.aria().pressed, Some(Tristate::True));
		assert!(
			chosen.frame.height > 0.0,
			"the chosen hour keeps an outlined column even with an empty bar"
		);

		// A quiet day nobody has narrowed keeps the strip out of the way.
		let (quiet, _) = state();
		quiet
			.history
			.set(captured(HistoryQuery::default(), vec![0; 24]));
		let top = Top::of(&quiet.history.get_untracked());
		let tester = controls_tester(&quiet, &top, 312.0);
		assert!(
			tester.query_by_test_id("history-hour-3").unwrap().is_none(),
			"an untouched empty day has no chart"
		);
	}

	#[test]
	fn the_chart_and_filters_fit_a_narrow_window() {
		let (state, _) = state();
		let query = HistoryQuery::default();
		let top = Top {
			query: query.clone(),
			label: "Today".into(),
			total: Some(6),
			loading: false,
			hours: afternoon().to_vec(),
		};
		// 312 points is the card at a 420 point window; 512 at 620.
		for width in [312.0_f32, 512.0] {
			let tester = controls_tester(&state, &top, width);
			let last = tester.get_by_test_id("history-hour-23").unwrap();
			assert!(
				last.frame.x + last.frame.width <= width + 0.5,
				"every hour bar stays inside the card"
			);
			assert!(
				last.frame.width > 2.0,
				"every hour keeps a bar worth pressing"
			);
			for filter in HistoryFilter::ALL {
				let label = filter.label();
				let widget = tester
					.get_by_test_id(&format!("history-filter-{label}"))
					.unwrap();
				assert!(
					widget.frame.x + widget.frame.width <= width + 0.5,
					"{label} wraps instead of leaving the card"
				);
			}
		}
	}

	#[test]
	fn a_chosen_hour_replaces_the_quick_deletes_with_its_banner() {
		let (state, sent) = state();
		let (shown, day) = (state.clone(), HistoryQuery::default());
		let tester =
			WidgetTester::new(move || spans_view(&shown, &day, None), 312.0, 320.0).unwrap();
		assert!(
			tester
				.query_by_test_id("history-whole-day")
				.unwrap()
				.is_none(),
			"a whole day has no hour banner"
		);
		tester.get_by_test_id("forget-recent-15").unwrap();

		// The chosen hour owns the space: its banner, and nothing else.
		let (shown, chosen) = (
			state.clone(),
			HistoryQuery {
				hour: Some(13),
				..HistoryQuery::default()
			},
		);
		let mut narrow =
			WidgetTester::new(move || spans_view(&shown, &chosen, None), 312.0, 320.0).unwrap();
		assert!(
			narrow
				.query_by_test_id("forget-recent-15")
				.unwrap()
				.is_none(),
			"the recent-delete card stays out of the way while an hour is shown"
		);
		narrow.get_by_test_id("history-whole-day").unwrap();
		narrow.get_by_test_id("history-delete-hour").unwrap();
		narrow.tap(&Finder::test_id("history-whole-day")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::History(HistoryQuery {
				hour: None,
				..HistoryQuery::default()
			})],
			"Whole day goes back to the day without losing the hour's place"
		);

		// A delete asked for while the hour is shown still asks, and the
		// recent span still asks on the whole day.
		let pending = Pending::Span(Span::Day {
			day: 0,
			hour: Some(13),
		});
		let (shown, chosen) = (state.clone(), pending.clone());
		let asking = WidgetTester::new(
			move || {
				spans_view(
					&shown,
					&HistoryQuery {
						hour: Some(13),
						..HistoryQuery::default()
					},
					Some(&chosen),
				)
			},
			312.0,
			320.0,
		)
		.unwrap();
		asking.get_by_test_id("history-hour-confirm").unwrap();
		let recent = Pending::Span(Span::Recent { minutes: 15 });
		let asking = WidgetTester::new(
			move || spans_view(&state, &HistoryQuery::default(), Some(&recent)),
			312.0,
			320.0,
		)
		.unwrap();
		asking.get_by_test_id("history-recent-confirm").unwrap();
	}

	#[test]
	fn a_span_confirmation_keeps_before_it_deletes() {
		let (state, sent) = state();
		let keeper = state.clone();
		let mut tester = WidgetTester::new(
			move || confirm_span(&keeper, Span::Recent { minutes: 15 }, "history-recent"),
			520.0,
			320.0,
		)
		.unwrap();
		let question = tester.get_by_test_id("history-recent-question").unwrap();
		assert_eq!(
			question.props.aria().role,
			None,
			"the box does not claim a dialog around its buttons"
		);
		tester
			.get_by_role(
				Role::Alert,
				"Delete everything from the last 15 minutes, on every device?",
			)
			.unwrap();
		let keep = tester.get_by_test_id("history-recent-keep").unwrap();
		let delete = tester.get_by_test_id("history-recent-confirm").unwrap();
		assert!(
			keep.frame.x < delete.frame.x,
			"Keep sits to the left of Delete"
		);
		tester.tap(&Finder::test_id("history-recent-keep")).unwrap();
		assert!(sent.lock().unwrap().is_empty(), "Keep deletes nothing");
	}

	#[test]
	fn a_row_confirmation_keeps_before_it_deletes() {
		let (state, _) = state();
		let row = HistoryRow {
			ids: vec!["rec-1".into()],
			kind: HistoryKind::Call,
			title: "Call on Zoom".into(),
			time: "14:05".into(),
			duration: None,
			text: None,
			source: None,
			hour: 14,
			play: None,
			badge: None,
		};
		let tester =
			WidgetTester::new(move || row_card(&state, &row, true, true), 700.0, 320.0).unwrap();
		let keep = tester.get_by_test_id("forget-keep-rec-1").unwrap();
		let delete = tester.get_by_test_id("forget-confirm-rec-1").unwrap();
		assert!(
			keep.frame.x < delete.frame.x,
			"Keep sits to the left of Delete"
		);
	}

	#[test]
	fn counts_read_naturally() {
		assert_eq!(items(0), "No items");
		assert_eq!(items(1), "1 item");
		assert_eq!(items(1204), "1,204 items");
		assert_eq!(items(1_000_000), "1,000,000 items");
	}

	#[test]
	fn bars_keep_quiet_hours_visible() {
		assert!(bar_height(0, 100).abs() < f32::EPSILON);
		assert!(bar_height(1, 400) >= 4.0);
		assert!((bar_height(100, 100) - BAR).abs() < 0.01);
		assert!(bar_height(25, 100) > BAR / 4.0);
	}

	#[test]
	fn empty_states_say_what_was_looked_for() {
		let mut query = HistoryQuery::default();
		assert_eq!(empty(&query), "Nothing was captured today.");
		query.filter = HistoryFilter::Calls;
		query.day = 1;
		assert_eq!(empty(&query), "No calls yesterday.");
		query.search = " budget ".into();
		query.hour = Some(9);
		assert_eq!(
			empty(&query),
			"Nothing between 09:00 and 10:00 matches “budget”."
		);
	}
}
