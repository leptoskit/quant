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
					.unwrap_or_else(|| "Quant didn't return your history. Try again.".to_owned()),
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
					"Your history is private, even from this window. Unlock to see what Quant \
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
		.class("gap-5")
		.child(kit::page(
			"History",
			"Everything Quant captured, kept only on this computer. Find any moment, or delete it \
			 for good.",
			None,
		))
		.child(search(state))
		.child(View().class(CARD).child(For(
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
	let typed = state.history.get_untracked().query.search;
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
			"flex-row items-center gap-2 pl-3.5 pr-3 rounded-xl border border-[#8E86D8] \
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
			"w-8 h-8 items-center justify-center rounded-lg border border-[#8E86D8] bg-[#1E1A4A] \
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
	let filters = View()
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
		.class("gap-4")
		.child(day)
		.children(
			top.hours
				.iter()
				.any(|count| *count > 0)
				.then(|| hours(state, query, &top.hours)),
		)
		.child(filters)
}

/// One bar per hour; tapping one narrows the list to that hour.
fn hours(state: &State, query: &HistoryQuery, counts: &[u32]) -> Element {
	let busiest = counts.iter().copied().max().unwrap_or(1).max(1);
	let bars = (0..24u8).map(|hour| {
		let count = counts.get(usize::from(hour)).copied().unwrap_or(0);
		let height = bar_height(count, busiest);
		let selected = query.hour == Some(hour);
		let state = state.clone();
		let query = query.clone();
		View()
			.class("flex-1 items-center justify-end")
			.with_style(|style| style.height = Dimension::Points(BAR))
			.accessibility_label(format!("{hour:02}:00, {}", items(u64::from(count))))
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
						"w-full rounded-sm bg-[#FFFFFF]"
					} else if count == 0 {
						"w-full"
					} else {
						"w-full rounded-sm bg-[#8B7CFF]"
					})
					.with_style(move |style| style.height = Dimension::Points(height)),
			)
	});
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
				.child(View().class("flex-row items-end gap-[3px]").children(bars))
				.child(View().class("h-px bg-[#6E6AA8]")),
		)
		.child(labels)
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

/// Quick deletes, and the selected hour's banner.
fn spans_view(state: &State, query: &HistoryQuery, confirm: Option<&Pending>) -> Element {
	View()
		.class("gap-3")
		.children(
			query
				.hour
				.map(|hour| hour_banner(state, query, confirm, hour)),
		)
		.child(forget_recent(state, confirm))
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
		.role(Role::AlertDialog)
		.test_id(format!("{id}-question"))
		.child(Text(question).class(ROW_TITLE))
		.child(
			Text(
				"Recordings, transcripts, screenshots and readings from then go for good, along \
				 with summaries made from them. This can't be undone.",
			)
			.class(MUTED),
		)
		.child(
			View()
				.class("flex-row gap-2")
				.child(
					Button("Delete for good")
						.class(DANGER)
						.test_id(format!("{id}-confirm"))
						.on_press(move || forget(&yes, Command::ForgetSpan(span))),
				)
				.child(
					Button("Keep")
						.class(SECONDARY)
						.test_id(format!("{id}-keep"))
						.on_press(move || cancel(&no)),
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
	let mut list = View().class("gap-5");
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
		let mut actions = View().class("flex-row items-center gap-2");
		if let Some(clip) = row.play.clone() {
			let state = state.clone();
			actions = actions.child(
				Pressable(format!("Play {}", row.title))
					.class(
						"flex-row items-center gap-1.5 min-h-[32px] px-3 rounded-lg border \
						 border-[#8E86D8] bg-[#1E1A4A] hover:bg-[#2A2466] active:bg-[#2A2466]",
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
				.class("flex-row flex-wrap items-center gap-2 pt-2")
				.child(Text(what).class("pr-2 text-[13px] font-semibold text-[#FF8FA3]"))
				.child(
					Button("Delete")
						.class(DANGER)
						.test_id(format!("forget-confirm-{id_first}"))
						.on_press(move || forget(&yes, Command::Forget { ids: ids.clone() })),
				)
				.child(
					Button("Keep")
						.class(SECONDARY)
						.test_id(format!("forget-keep-{id_first}"))
						.on_press(move || cancel(&no)),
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
	use super::*;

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
