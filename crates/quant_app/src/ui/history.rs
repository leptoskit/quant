//! The History tab: everything Quant captured, a day at a time, and the
//! controls to delete any of it.
//!
//! Deleting is two taps everywhere: the first turns the row (or the span)
//! into a question, the second deletes. Nothing goes on one stray click, and
//! nothing asks through a modal dialog.
//!
//! Each part of the tab is its own region, keyed on what it shows, so a
//! reply rebuilds the list without taking the search field's focus.

use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Dimension;
use leptoskit::prelude::Element;
use leptoskit::prelude::Get;
use leptoskit::prelude::GetUntracked;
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

use super::BODY;
use super::CAPTION;
use super::CARD;
use super::CHIP;
use super::CHIP_ON;
use super::CONTROL;
use super::DANGER;
use super::HEADING;
use super::MUTED;
use super::PROBLEM;
use super::QUIET;
use super::State;
use super::TITLE;
use super::locked;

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
		.class("gap-3")
		.child(
			View()
				.class(CARD)
				.child(
					View()
						.class("gap-1")
						.child(Text("Your history").class(TITLE))
						.child(
							Text(
								"Everything Quant captured, kept only on this computer. Find any \
								 moment and delete it for good.",
							)
							.class(MUTED),
						),
				)
				.child(For(
					move || vec![panel.with(Top::of)],
					Clone::clone,
					move |part| controls(&top, &part),
				))
				.child(search(state)),
		)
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
		.class(super::INPUT)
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
	View().class(super::FIELD).child(input)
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

/// The day, the hour strip and the filters.
fn controls(state: &State, top: &Top) -> Element {
	let query = &top.query;
	let (older, newer) = (state.clone(), state.clone());
	let (older_query, newer_query) = (query.clone(), query.clone());
	let day = View()
		.class("flex-row items-center justify-between gap-2")
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(
					Button("‹")
						.class(CONTROL)
						.accessibility_label("The day before")
						.enabled(query.day < OLDEST_DAY)
						.test_id("history-older")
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
				.child(Text(&top.label).class(HEADING).test_id("history-day"))
				.child(
					Button("›")
						.class(CONTROL)
						.accessibility_label("The day after")
						.enabled(query.day > 0)
						.test_id("history-newer")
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
			.class(CAPTION)
			.test_id("history-total"),
		);
	let filters =
		View()
			.class("flex-row flex-wrap gap-1")
			.children(HistoryFilter::ALL.into_iter().map(|filter| {
				let state = state.clone();
				let query = query.clone();
				Button(filter.label())
					.class(if filter == query.filter {
						CHIP_ON
					} else {
						CHIP
					})
					.accessibility_label(format!("Show {}", filter.label().to_lowercase()))
					.test_id(format!("history-filter-{}", filter.label()))
					.on_press(move || {
						load(
							&state,
							HistoryQuery {
								filter,
								..query.clone()
							},
						);
					})
			}));
	View()
		.class("gap-3")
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
						"w-full rounded-sm bg-[#6B5BF5]"
					} else if count == 0 {
						"w-full rounded-sm bg-[#E9E6FB] dark:bg-[#231F4D]"
					} else {
						"w-full rounded-sm bg-[#B7AEFF] dark:bg-[#5B50C8]"
					})
					.with_style(move |style| style.height = Dimension::Points(height)),
			)
	});
	let labels = View().class("flex-row justify-between").children(
		["00", "06", "12", "18", "24"]
			.into_iter()
			.map(|label| Text(label).class(CAPTION)),
	);
	View()
		.class("gap-1")
		.child(View().class("flex-row items-end gap-[2px]").children(bars))
		.child(labels)
}

/// A bar's height: a square-root scale keeps a quiet hour visible next to a
/// busy one, and an empty hour stays a hairline.
fn bar_height(count: u32, busiest: u32) -> f32 {
	if count == 0 {
		return 2.0;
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
		.child(forget_recent(state, confirm))
		.children(
			query
				.hour
				.map(|hour| hour_banner(state, query, confirm, hour)),
		)
}

/// Quick deletes for the moments people most often regret.
fn forget_recent(state: &State, confirm: Option<&Pending>) -> Element {
	if let Some(Pending::Span(span @ Span::Recent { .. })) = confirm {
		return confirm_span(state, *span, "history-recent");
	}
	View()
		.class("flex-row flex-wrap items-center gap-2")
		.child(Text("Forget the last").class(MUTED))
		.children(
			[(15, "15 minutes"), (60, "1 hour"), (24 * 60, "24 hours")]
				.into_iter()
				.map(|(minutes, label)| {
					let state = state.clone();
					Button(label)
						.class(CONTROL)
						.test_id(format!("forget-recent-{minutes}"))
						.on_press(move || ask(&state, Pending::Span(Span::Recent { minutes })))
				}),
		)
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
			"flex-row flex-wrap items-center justify-between gap-2 p-3 rounded-xl bg-[#EEEBFF] \
			 dark:bg-[#1E1A4A]",
		)
		.child(Text(hour_range(hour)).class(HEADING))
		.child(
			View()
				.class("flex-row gap-2")
				.child(
					Button("Whole day")
						.class(CONTROL)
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
						.class(DANGER)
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
		.class(
			"gap-2 p-4 rounded-xl border border-[#FFB4C2] bg-[#FFF1F3] dark:border-[#7A2E45] \
			 dark:bg-[#3D1626]",
		)
		.test_id(format!("{id}-question"))
		.child(Text(question).class(HEADING))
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
						.class(CONTROL)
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
		return View().class(CARD).child(
			Text(empty(&view.query))
				.class(MUTED)
				.test_id("history-empty"),
		);
	}
	let mut list = View().class("gap-2");
	let mut hour = None;
	for row in &view.rows {
		if hour != Some(row.hour) {
			hour = Some(row.hour);
			list = list.child(Text(format!("{:02}:00", row.hour)).class(super::EYEBROW));
		}
		let asked = matches!(&panel.confirm, Some(Pending::Row(id)) if row.ids.first() == Some(id));
		list = list.child(row_card(state, row, asked));
	}
	if view.truncated {
		list = list.child(
			Text("Showing the newest items. Pick an hour above to see the rest of it.")
				.class(MUTED),
		);
	}
	list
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

fn row_card(state: &State, row: &HistoryRow, asked: bool) -> Element {
	let first = row.ids.first().cloned().unwrap_or_default();
	let mut meta = row.time.clone();
	if let Some(duration) = &row.duration {
		meta.push_str(" · ");
		meta.push_str(duration);
	}
	if let Some(source) = &row.source {
		meta.push_str(" · ");
		meta.push_str(source);
	}
	let mut heading = View()
		.class("flex-row items-center gap-2")
		.child(Text(&row.title).class("text-sm font-semibold text-[#1B1840] dark:text-[#F4F1FF]"));
	if let Some(badge) = &row.badge {
		heading = heading.child(badge_pill(badge));
	}
	let mut text = View().class("flex-1 gap-1").child(
		View()
			.class("flex-row items-center justify-between gap-2")
			.child(heading.class("flex-1"))
			.child(Text(meta).class(CAPTION)),
	);
	if let Some(body) = &row.text {
		text = text.child(Text(body).class(BODY));
	}
	let action = if asked {
		let (yes, no) = (state.clone(), state.clone());
		let ids = row.ids.clone();
		let what = if row.ids.len() > 1 {
			format!("Delete all {} for good?", row.ids.len())
		} else {
			"Delete this for good?".to_owned()
		};
		View()
			.class("flex-row flex-wrap items-center gap-2 pt-1")
			.child(Text(what).class(BODY))
			.child(
				Button("Delete")
					.class(DANGER)
					.test_id(format!("forget-confirm-{first}"))
					.on_press(move || forget(&yes, Command::Forget { ids: ids.clone() })),
			)
			.child(
				Button("Keep")
					.class(CONTROL)
					.test_id(format!("forget-keep-{first}"))
					.on_press(move || cancel(&no)),
			)
	} else {
		let mut actions = View().class("flex-row justify-end gap-2");
		if let Some(clip) = row.play.clone() {
			let state = state.clone();
			actions = actions.child(
				Button("▶ Play")
					.class(CONTROL)
					.accessibility_label(format!("Play {}", row.title))
					.test_id(format!("history-play-{first}"))
					.on_press(move || state.send(Command::Play { id: clip.clone() })),
			);
		}
		let state = state.clone();
		let id = first.clone();
		actions.child(
			Button("Delete")
				.class(QUIET)
				.accessibility_label(format!("Delete {}", row.title))
				.test_id(format!("forget-{first}"))
				.on_press(move || ask(&state, Pending::Row(id.clone()))),
		)
	};
	View()
		.class(if asked {
			"flex-row items-start gap-3 p-3 rounded-xl border border-[#FFB4C2] bg-[#FFF8F9] \
			 dark:border-[#7A2E45] dark:bg-[#2A1530]"
		} else {
			"flex-row items-start gap-3 p-3 rounded-xl border border-[#E9E6FB] bg-white \
			 dark:border-[#2A2560] dark:bg-[#17143A]"
		})
		.test_id(format!("history-row-{first}"))
		.child(mark(row.kind))
		.child(text.child(action))
}

/// A small pill beside a row's title: whether a call was recorded.
fn badge_pill(badge: &str) -> Element {
	let (frame, text) = match badge {
		"Recorded" => {
			(
				"px-2 py-0.5 rounded-full bg-[#123A30]",
				"text-[10px] font-semibold text-[#5BE0B3]",
			)
		}
		"Not recorded" => {
			(
				"px-2 py-0.5 rounded-full bg-[#1E1A4A]",
				"text-[10px] font-semibold text-[#A9A3D6]",
			)
		}
		_ => {
			(
				"px-2 py-0.5 rounded-full bg-[#251F5C]",
				"text-[10px] font-semibold text-[#B7AEFF]",
			)
		}
	};
	View().class(frame).child(Text(badge).class(text))
}

/// The round mark beside a row, tinted by kind.
fn mark(kind: HistoryKind) -> Element {
	let (back, fore) = match kind {
		HistoryKind::Speech | HistoryKind::Moment => {
			(
				"bg-[#EEEBFF] dark:bg-[#251F5C]",
				"text-[#6B5BF5] dark:text-[#B7AEFF]",
			)
		}
		HistoryKind::Call => {
			(
				"bg-[#FFEDE7] dark:bg-[#3D2018]",
				"text-[#E0532F] dark:text-[#FF9C80]",
			)
		}
		HistoryKind::Screen | HistoryKind::App => {
			(
				"bg-[#E6F6F1] dark:bg-[#123A30]",
				"text-[#1E8F6A] dark:text-[#5BE0B3]",
			)
		}
		HistoryKind::Place => {
			(
				"bg-[#FFF4DF] dark:bg-[#3D2E14]",
				"text-[#B7791F] dark:text-[#FFC46B]",
			)
		}
		HistoryKind::Note | HistoryKind::Reading => {
			(
				"bg-[#F1F0F7] dark:bg-[#221E4F]",
				"text-[#5F5A86] dark:text-[#A9A3D6]",
			)
		}
	};
	View()
		.class(format!(
			"w-8 h-8 rounded-full items-center justify-center {back}"
		))
		.aria_hidden(true)
		.child(Text(kind.mark()).class(format!("text-sm font-semibold {fore}")))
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
		assert!((bar_height(0, 100) - 2.0).abs() < f32::EPSILON);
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
