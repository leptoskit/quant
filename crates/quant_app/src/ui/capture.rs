//! The Capture tab: what this Mac records, in plain words, with a switch for
//! each part and the legal notes that go with recording people.
//!
//! Every change goes straight to the daemon and the tab redraws from what it
//! stored, so a switch never shows a setting Quant isn't using. The field for
//! adding an app is its own region, so a reply never takes its focus.

use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::Switch;
use leptoskit::prelude::Text;
use leptoskit::prelude::TextInput;
use leptoskit::prelude::View;
use leptoskit::prelude::With;
use quant_model::AppChoice;
use quant_model::CaptureChange;
use quant_model::CaptureSettings;
use quant_model::Command;
use quant_model::Reply;
use quant_model::ReplyData;
use quant_model::ScreenHours;

use super::BODY;
use super::CAPTION;
use super::CARD;
use super::CHIP;
use super::CHIP_ON;
use super::CONTROL;
use super::EYEBROW;
use super::HEADING;
use super::MUTED;
use super::PRIMARY;
use super::PROBLEM;
use super::QUIET;
use super::State;
use super::TITLE;
use super::locked;

/// A note about recording other people: amber, so it reads as a caution
/// without alarm.
const NOTE: &str = "gap-1 p-3 rounded-xl border border-[#F3D9A4] bg-[#FFF8EA] \
                    dark:border-[#5C4520] dark:bg-[#2B2212]";
const NOTE_TEXT: &str = "text-xs leading-relaxed text-[#7A5418] dark:text-[#F5D49A]";
const NOTE_HEAD: &str = "text-xs font-semibold text-[#7A5418] dark:text-[#F5D49A]";

/// How often screenshots may be taken, in seconds, and what to call it.
const EVERY: [(u64, &str); 4] = [
	(5, "Every 5 s"),
	(10, "Every 10 s"),
	(30, "Every 30 s"),
	(60, "Every minute"),
];

/// What the Capture tab holds between replies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CapturePanel {
	/// What the daemon last said it stores.
	pub settings: Option<CaptureSettings>,
	/// Whether a read or a change is on its way.
	pub busy: bool,
	/// Why the last read or change failed.
	pub problem: Option<String>,
	/// The app id being typed.
	pub typed: String,
	/// Bumped after an app is added, to clear the field.
	pub added: u32,
}

/// Read the settings.
pub fn load(state: &State) {
	let mut panel = state.capture.get_untracked();
	panel.busy = true;
	panel.problem = None;
	state.capture.set(panel);
	state.send(Command::CaptureSettings);
}

/// Change one setting.
fn change(state: &State, change: CaptureChange) {
	let mut panel = state.capture.get_untracked();
	panel.busy = true;
	panel.problem = None;
	state.capture.set(panel);
	state.send(Command::ChangeCapture(change));
}

/// Take the service's answer to a read or a change.
pub fn finish(panel: RwSignal<CapturePanel>, reply: Reply) {
	let mut next = panel.get_untracked();
	match reply.data {
		Some(ReplyData::Capture(settings)) if reply.ok => {
			next.settings = Some(settings);
			next.problem = None;
		}
		_ => {
			next.problem = Some(
				reply
					.error
					.unwrap_or_else(|| "Quant didn't save that. Try again.".to_owned()),
			);
		}
	}
	next.busy = false;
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
				if state.capture.get_untracked() != CapturePanel::default() {
					state.capture.set(CapturePanel::default());
				}
				return locked(
					"Unlock to choose what Quant captures: the listener, calls, screenshots, and \
					 the apps it never records.",
				);
			}
			let panel = state.capture.get_untracked();
			if panel.settings.is_none() && !panel.busy {
				load(&state);
			}
			unlocked_view(&state)
		},
	)
}

/// What the settings regions draw from, leaving out the field being typed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Part {
	settings: Option<CaptureSettings>,
	problem: Option<String>,
}

fn unlocked_view(state: &State) -> Element {
	let panel = state.capture;
	let snapshot = state.snapshot;
	let (hero, cards, field) = (state.clone(), state.clone(), state.clone());
	View()
		.class("gap-3")
		.child(For(
			move || {
				vec![(
					snapshot.with(|s| s.paused),
					panel.with(|p| (p.busy, p.problem.clone())),
				)]
			},
			Clone::clone,
			move |(paused, (busy, problem))| top(&hero, paused, busy, problem.as_deref()),
		))
		.child(For(
			move || {
				vec![panel.with(|p| {
					Part {
						settings: p.settings.clone(),
						problem: p.problem.clone(),
					}
				})]
			},
			Clone::clone,
			move |part| {
				match &part.settings {
					Some(settings) => sections(&cards, settings),
					None => {
						View()
							.class(CARD)
							.child(Text("Reading your settings…").class(MUTED))
					}
				}
			},
		))
		.child(For(
			move || vec![panel.with(|p| (p.added, p.settings.is_some()))],
			Clone::clone,
			move |(_, ready)| {
				if ready { add_app(&field) } else { View() }
			},
		))
}

/// The heading card, with pause and resume.
fn top(state: &State, paused: bool, busy: bool, problem: Option<&str>) -> Element {
	let mut card = View().class(CARD).child(
		View()
			.class("gap-1")
			.child(
				View()
					.class("flex-row items-center justify-between gap-2")
					.child(Text("What Quant captures").class(TITLE))
					.children(busy.then(|| Text("Saving…").class(CAPTION))),
			)
			.child(
				Text(
					"Everything stays on this computer, sealed in your vault. Change any of it \
					 whenever you like; capture picks it up within a few seconds.",
				)
				.class(MUTED),
			),
	);
	let row = View().class("flex-row flex-wrap items-center gap-2");
	let row = if paused {
		let state = state.clone();
		row.child(Text("Capture is paused.").class(BODY)).child(
			Button("Resume")
				.class(PRIMARY)
				.test_id("capture-resume")
				.on_press(move || state.send(Command::Resume)),
		)
	} else {
		row.child(Text("Pause").class(CAPTION)).children(
			[
				("15 minutes", Some(15)),
				("1 hour", Some(60)),
				("Until I resume", None),
			]
			.into_iter()
			.map(|(label, minutes)| {
				let state = state.clone();
				Button(label)
					.class(CHIP)
					.test_id(format!(
						"capture-pause-{}",
						minutes.map_or_else(|| "off".to_owned(), |m| m.to_string())
					))
					.on_press(move || state.send(Command::Pause { minutes }))
			}),
		)
	};
	card = card.child(row);
	if let Some(problem) = problem {
		card = card.child(Text(problem).class(PROBLEM));
	}
	card
}

fn sections(state: &State, settings: &CaptureSettings) -> Element {
	View()
		.class("gap-3")
		.child(listening(state, settings))
		.child(calls(state, settings))
		.child(screenshots(state, settings))
		.child(never(state, settings))
}

/// A setting with a switch: what it is, what it means, and the switch.
fn setting(
	state: &State,
	title: &str,
	detail: &str,
	on: bool,
	test: &str,
	make: fn(bool) -> CaptureChange,
) -> Element {
	let state = state.clone();
	View()
		.class("flex-row items-start gap-3")
		.child(
			View()
				.class("flex-1 gap-1")
				.child(Text(title).class(HEADING))
				.child(Text(detail).class(MUTED)),
		)
		.child(
			Switch(on)
				.accessibility_label(title)
				.test_id(test)
				.on_toggle(move |on| change(&state, make(on))),
		)
}

/// A chip that is on or off.
fn chip(state: &State, label: &str, on: bool, test: String, next: CaptureChange) -> Element {
	let state = state.clone();
	Button(if on {
		format!("✓ {label}")
	} else {
		label.to_owned()
	})
	.class(if on { CHIP_ON } else { CHIP })
	.test_id(test)
	.on_press(move || change(&state, next.clone()))
}

fn note(head: &str, text: &str) -> Element {
	View()
		.class(NOTE)
		.child(Text(head).class(NOTE_HEAD))
		.child(Text(text).class(NOTE_TEXT))
}

fn listening(state: &State, settings: &CaptureSettings) -> Element {
	let mut card = View()
		.class(CARD)
		.child(Text("LISTENING").class(EYEBROW))
		.child(setting(
			state,
			"Rewind",
			&format!(
				"Keeps the last {} hours of sound so you can save a moment after it happened. \
				 Nothing is written down until you save it.",
				settings.rewind_hours
			),
			settings.rewind,
			"capture-rewind",
			|on| CaptureChange::Rewind { on },
		));
	if settings.rewind {
		card = card.child(
			View()
				.class("flex-row flex-wrap gap-2")
				.child(chip(
					state,
					"Microphone",
					settings.rewind_mic,
					"capture-rewind-mic".to_owned(),
					CaptureChange::RewindMic {
						on: !settings.rewind_mic,
					},
				))
				.child(chip(
					state,
					"What this computer plays",
					settings.rewind_system,
					"capture-rewind-system".to_owned(),
					CaptureChange::RewindSystem {
						on: !settings.rewind_system,
					},
				)),
		);
	}
	card.child(setting(
		state,
		"Listener",
		"Writes down speech near your computer as it happens, so you can search what was said. It \
		 runs on this computer; no audio or text leaves it.",
		settings.listener,
		"capture-listener",
		|on| CaptureChange::Listener { on },
	))
	.child(note(
		"Other people are recorded too",
		"Rewind and the listener hear everyone near your computer. Let people know they're being \
		 recorded, and check the rules where you are: some places need everyone's consent.",
	))
}

fn calls(state: &State, settings: &CaptureSettings) -> Element {
	let mut card = View()
		.class(CARD)
		.child(Text("CALLS").class(EYEBROW))
		.child(setting(
			state,
			"Notice calls",
			"Quant sees which app is using the microphone (Zoom, FaceTime, Teams, Slack, \
			 WhatsApp, Discord and more), never what is said, and adds each call to your history.",
			settings.calls,
			"capture-calls",
			|on| CaptureChange::Calls { on },
		));
	if settings.calls {
		card = card
			.child(setting(
				state,
				"Keep call audio and a transcript",
				if settings.rewind {
					"Saves both sides of each call from Rewind and transcribes it on this \
					 computer. Play it or read it in History."
				} else {
					"Turn on Rewind above first: call audio comes from it."
				},
				settings.keep_calls,
				"capture-keep-calls",
				|on| CaptureChange::KeepCalls { on },
			))
			.child(setting(
				state,
				"Calls in a browser",
				"Counts the microphone in Safari, Chrome, Arc, Edge or Firefox as a call, for \
				 Meet, Zoom or Teams in a tab.",
				settings.call_browsers,
				"capture-call-browsers",
				|on| CaptureChange::CallBrowsers { on },
			));
	}
	card.child(note(
		"Before you record a call",
		"Recording laws differ from place to place. In many, such as California, Illinois and \
		 Germany, everyone on the call must agree first. Say you're recording at the start of \
		 each call. Quant keeps call audio only on this computer.",
	))
}

fn screenshots(state: &State, settings: &CaptureSettings) -> Element {
	let mut card = View()
		.class(CARD)
		.child(Text("SCREENSHOTS").class(EYEBROW))
		.child(setting(
			state,
			"Take screenshots",
			"A picture of the screen when it changes, read for text on this computer, so you can \
			 find what you saw. Never while the screen is locked or you're away.",
			settings.screen,
			"capture-screen",
			|on| CaptureChange::Screen { on },
		));
	if !settings.screen {
		return card;
	}
	card = card
		.child(Text("How often").class(HEADING))
		.child(
			View()
				.class("flex-row flex-wrap gap-2")
				.children(EVERY.into_iter().map(|(secs, label)| {
					chip(
						state,
						label,
						settings.screen_every_secs == secs,
						format!("capture-every-{secs}"),
						CaptureChange::ScreenEvery { secs },
					)
				})),
		)
		.child(Text("When").class(HEADING))
		.child(
			View()
				.class("flex-row flex-wrap gap-2")
				.child(chip(
					state,
					"Any time",
					settings.screen_hours.is_none(),
					"capture-hours-any".to_owned(),
					CaptureChange::ScreenHours { hours: None },
				))
				.child(chip(
					state,
					"Set hours",
					settings.screen_hours.is_some(),
					"capture-hours-set".to_owned(),
					CaptureChange::ScreenHours {
						hours: Some(settings.screen_hours.unwrap_or_default()),
					},
				)),
		);
	if let Some(hours) = settings.screen_hours {
		card = card.child(hours_picker(state, hours));
	}
	card
}

/// From and until, an hour at a time, and weekdays only.
fn hours_picker(state: &State, hours: ScreenHours) -> Element {
	let step = |label: &'static str, test: String, next: ScreenHours| {
		let state = state.clone();
		Button(label)
			.class(CONTROL)
			.accessibility_label(test.replace('-', " "))
			.test_id(test)
			.on_press(move || {
				change(&state, CaptureChange::ScreenHours { hours: Some(next) });
			})
	};
	let clock = |hour: u8| Text(format!("{hour:02}:00")).class(HEADING);
	let earlier = |hour: u8| (hour + 23) % 24;
	let later = |hour: u8| (hour + 1) % 24;
	let to = |hour: u8| if hour == 0 { 24 } else { hour };
	View()
		.class("gap-2")
		.child(
			View()
				.class("flex-row flex-wrap items-center gap-2")
				.child(Text("From").class(BODY))
				.child(step(
					"−",
					"capture-from-earlier".to_owned(),
					ScreenHours {
						from: earlier(hours.from),
						..hours
					},
				))
				.child(clock(hours.from))
				.child(step(
					"+",
					"capture-from-later".to_owned(),
					ScreenHours {
						from: later(hours.from),
						..hours
					},
				))
				.child(Text("until").class(BODY))
				.child(step(
					"−",
					"capture-to-earlier".to_owned(),
					ScreenHours {
						to: to(earlier(hours.to % 24)),
						..hours
					},
				))
				.child(clock(hours.to % 24))
				.child(step(
					"+",
					"capture-to-later".to_owned(),
					ScreenHours {
						to: to(later(hours.to % 24)),
						..hours
					},
				)),
		)
		.child(View().class("flex-row flex-wrap gap-2").child(chip(
			state,
			"Weekdays only",
			hours.weekdays,
			"capture-weekdays".to_owned(),
			CaptureChange::ScreenHours {
				hours: Some(ScreenHours {
					weekdays: !hours.weekdays,
					..hours
				}),
			},
		)))
		.child(
			Text(if hours.from > hours.to % 24 && hours.to != 24 {
				"Runs overnight, into the next morning."
			} else {
				"Outside these hours Quant takes no screenshots."
			})
			.class(CAPTION),
		)
}

fn never(state: &State, settings: &CaptureSettings) -> Element {
	let mut card = View()
		.class(CARD)
		.child(Text("NEVER CAPTURED").class(EYEBROW))
		.child(setting(
			state,
			"Private browsing",
			"Private and incognito windows are skipped, and so are their titles.",
			settings.skip_private,
			"capture-private",
			|on| CaptureChange::SkipPrivate { on },
		))
		.child(Text("Apps Quant never captures").class(HEADING))
		.child(
			Text(
				"No screenshots or window titles while they're in front. Password managers are \
				 here from the start.",
			)
			.class(MUTED),
		);
	card = card.children(settings.excluded.iter().map(|app| excluded_row(state, app)));
	if !settings.recent.is_empty() {
		card =
			card.child(Text("Used lately: tap to exclude").class(CAPTION))
				.child(View().class("flex-row flex-wrap gap-2").children(
					settings.recent.iter().map(|app| {
						let state = state.clone();
						let id = app.id.clone();
						Button(format!("+ {}", app.name))
							.class(CHIP)
							.accessibility_label(format!("Never capture {}", app.name))
							.test_id(format!("capture-exclude-{}", app.id))
							.on_press(move || {
								change(&state, CaptureChange::Exclude { app: id.clone() });
							})
					}),
				));
	}
	card
}

fn excluded_row(state: &State, app: &AppChoice) -> Element {
	let state = state.clone();
	let id = app.id.clone();
	let mut text = View()
		.class("flex-1 gap-1")
		.child(Text(&app.name).class(BODY));
	if app.name != app.id {
		text = text.child(Text(&app.id).class(CAPTION));
	}
	View()
		.class("flex-row items-center gap-2 px-3 py-2 rounded-xl bg-[#F7F6FD] dark:bg-[#1E1A4A]")
		.child(text)
		.child(
			Button("Capture again")
				.class(QUIET)
				.accessibility_label(format!("Capture {} again", app.name))
				.test_id(format!("capture-include-{}", app.id))
				.on_press(move || change(&state, CaptureChange::Include { app: id.clone() })),
		)
}

/// Exclude an app by its bundle id. Built once per add, so typing keeps
/// its focus while replies redraw the cards above.
fn add_app(state: &State) -> Element {
	let (typing, adding) = (state.clone(), state.clone());
	View()
		.class(CARD)
		.child(Text("Exclude another app").class(HEADING))
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(
					View().class(super::FIELD_GROW).child(
						TextInput()
							.class(super::INPUT)
							.placeholder("Bundle id, like com.apple.Notes")
							.accessibility_label("App to exclude")
							.test_id("capture-add-app")
							.on_change(move |text: &str| {
								let mut panel = typing.capture.get_untracked();
								text.clone_into(&mut panel.typed);
								typing.capture.set(panel);
							}),
					),
				)
				.child(
					Button("Exclude")
						.class(CONTROL)
						.test_id("capture-add-app-go")
						.on_press(move || {
							let mut panel = adding.capture.get_untracked();
							let app = panel.typed.trim().to_owned();
							if app.is_empty() {
								return;
							}
							panel.typed.clear();
							panel.added += 1;
							adding.capture.set(panel);
							change(&adding, CaptureChange::Exclude { app });
						}),
				),
		)
}
