//! The Capture tab: what this Mac records, in plain words, with a switch for
//! each part and the legal notes that go with recording people.
//!
//! Every change goes straight to the daemon and the tab redraws from what it
//! stored, so a switch never shows a setting Quant isn't using. The field for
//! adding an app is its own region, so a reply never takes its focus.

use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::EventOutcome;
use leptoskit::prelude::GetUntracked;
use leptoskit::prelude::NativeEvent;
use leptoskit::prelude::NativeEventSlot;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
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

use super::State;
use super::kit;
use super::kit::CARD;
use super::kit::LABEL;
use super::kit::META;
use super::kit::MUTED;
use super::kit::PROBLEM;
use super::kit::ROW_TITLE;
use super::kit::SEGMENTS;
use super::kit::Tone;
use super::locked;
use super::now::pause_row;
use crate::theme;
use crate::theme::Icon;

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
					.unwrap_or_else(|| "whelmo didn't save that. Try again.".to_owned()),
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
					&state,
					"Capture",
					"Unlock to choose what whelmo captures: the listener, calls, screenshots, and \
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
		.class("gap-5")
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

/// The page's title, with pause and resume.
fn top(state: &State, paused: bool, busy: bool, problem: Option<&str>) -> Element {
	View()
		.class("gap-5")
		.child(kit::page(
			"Capture",
			"What whelmo records on this computer. whelmo encrypts your local vault.",
			busy.then(|| kit::badge(Tone::Plain, "Saving…")),
		))
		.children(paused.then(|| View().class(CARD).child(pause_row(state, true, "capture-"))))
		.children(problem.map(|problem| Text(problem).class(PROBLEM)))
}

fn sections(state: &State, settings: &CaptureSettings) -> Element {
	View()
		.class("gap-5")
		.child(group("LISTENING", listening(state, settings)))
		.child(group("CALLS", calls(state, settings)))
		.child(group("SCREENSHOTS", screenshots(state, settings)))
		.child(group("NEVER CAPTURED", never(state, settings)))
}

/// A setting with a switch that sends one change.
fn setting(
	state: &State,
	title: &str,
	detail: &str,
	on: bool,
	test: &str,
	make: fn(bool) -> CaptureChange,
) -> Element {
	let state = state.clone();
	kit::setting(title, detail, on, test, move |on| change(&state, make(on)))
}

/// A card of settings under its heading.
fn group(title: &str, card: Element) -> Element {
	View()
		.class("gap-2")
		.child(kit::section(None, title, None))
		.child(card)
}

/// A choice that sends one change when picked.
fn option(state: &State, label: &str, on: bool, test: String, next: CaptureChange) -> Element {
	let state = state.clone();
	kit::option(label, on, test, move || change(&state, next.clone()))
}

/// A box that sends one change when ticked or cleared.
fn tick(state: &State, label: &str, on: bool, test: String, next: CaptureChange) -> Element {
	let state = state.clone();
	kit::check(label, on, test, move |_| change(&state, next.clone()))
}

/// A thin rule between settings in one card.
fn rule() -> Element {
	View().class("h-px bg-[#2A2560]")
}

fn listening(state: &State, settings: &CaptureSettings) -> Element {
	let mut card = View().class(CARD).child(setting(
		state,
		"Rewind",
		&format!(
			"Buffers selected audio for {} hours. Saved clips and call recordings stay until you \
			 delete them.",
			settings.rewind_hours
		),
		settings.rewind,
		"capture-rewind",
		|on| CaptureChange::Rewind { on },
	));
	card = card.child(setting(
		state,
		"Rewind only during calls",
		"Start buffering when a calling app uses the microphone. Requires Notice calls and Keep \
		 call audio. Turning this off allows continuous buffering.",
		settings.calls_only,
		"capture-calls-only",
		|on| CaptureChange::CallsOnly { on },
	));
	if settings.rewind {
		card = card.child(
			View()
				.class("ml-1 pl-4 border-l-2 border-[#2A2560]")
				.child(Text("Records from").class(LABEL))
				.child(tick(
					state,
					"Your microphone",
					settings.rewind_mic,
					"capture-rewind-mic".to_owned(),
					CaptureChange::RewindMic {
						on: !settings.rewind_mic,
					},
				))
				.child(tick(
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
	card.child(rule())
		.child(setting(
			state,
			"Listener",
			"Transcribes nearby speech on this computer, even outside calls. This runs \
			 independently of Rewind.",
			settings.listener,
			"capture-listener",
			|on| CaptureChange::Listener { on },
		))
		.children((settings.rewind || settings.listener).then(|| {
			kit::note(
				"Other people are recorded too",
				"whelmo hears everyone near your computer. Let people know they're being \
				 recorded, and check the rules where you are: some places need everyone's consent.",
			)
		}))
}

fn calls(state: &State, settings: &CaptureSettings) -> Element {
	let mut card = View().class(CARD).child(setting(
		state,
		"Notice calls",
		"whelmo sees which app is using the microphone (Zoom, FaceTime, Teams, Slack, WhatsApp, \
		 Discord and more), never what is said, and adds each call to your history.",
		settings.calls,
		"capture-calls",
		|on| CaptureChange::Calls { on },
	));
	if settings.calls {
		card = card
			.child(rule())
			.child(setting(
				state,
				"Keep call audio and a transcript",
				if settings.rewind {
					"Saves the selected Rewind inputs and transcribes locally. Open Calls to \
					 review notes and the transcript."
				} else {
					"Turn on Rewind above first: call audio comes from it."
				},
				settings.keep_calls,
				"capture-keep-calls",
				|on| CaptureChange::KeepCalls { on },
			))
			.child(rule())
			.child(setting(
				state,
				"Calls in a browser",
				"Includes Meet, Zoom and Teams in a tab. Other browser microphone use, including \
				 dictation, can also start a recording.",
				settings.call_browsers,
				"capture-call-browsers",
				|on| CaptureChange::CallBrowsers { on },
			));
	}
	card.child(kit::note(
		"Before you record a call",
		"Recording laws differ from place to place. In many, such as California, Illinois and \
		 Germany, everyone on the call must agree first. Say you're recording at the start of \
		 each call. whelmo keeps call audio only on this computer.",
	))
}

fn screenshots(state: &State, settings: &CaptureSettings) -> Element {
	let mut card = View().class(CARD).child(setting(
		state,
		"Take screenshots",
		"A picture of the screen when it changes, read for text on this computer, so you can find \
		 what you saw. Never while the screen is locked or you're away.",
		settings.screen,
		"capture-screen",
		|on| CaptureChange::Screen { on },
	));
	if !settings.screen {
		return card;
	}
	card = card
		.child(
			View()
				.class("gap-2")
				.child(Text("How often").class(LABEL))
				.child(
					View()
						.class(SEGMENTS)
						.children(EVERY.into_iter().map(|(secs, label)| {
							option(
								state,
								label,
								settings.screen_every_secs == secs,
								format!("capture-every-{secs}"),
								CaptureChange::ScreenEvery { secs },
							)
						})),
				),
		)
		.child(
			View()
				.class("gap-2")
				.child(Text("When").class(LABEL))
				.child(
					View()
						.class(SEGMENTS)
						.child(option(
							state,
							"Any time",
							settings.screen_hours.is_none(),
							"capture-hours-any".to_owned(),
							CaptureChange::ScreenHours { hours: None },
						))
						.child(option(
							state,
							"Set hours",
							settings.screen_hours.is_some(),
							"capture-hours-set".to_owned(),
							CaptureChange::ScreenHours {
								hours: Some(settings.screen_hours.unwrap_or_default()),
							},
						)),
				),
		);
	if let Some(hours) = settings.screen_hours {
		card = card.child(hours_picker(state, hours));
	}
	card
}

/// From and until, an hour at a time, and weekdays only.
fn hours_picker(state: &State, hours: ScreenHours) -> Element {
	let step = |glyph: &'static str, name: &'static str, test: &'static str, next: ScreenHours| {
		let state = state.clone();
		Button(glyph)
			.class(
				"w-9 h-9 items-center justify-center rounded-lg border border-[#756BC2] \
				 bg-[#1E1A4A] text-base font-semibold text-[#F4F1FF] hover:bg-[#2A2466] \
				 active:bg-[#2A2466]",
			)
			.accessibility_label(name)
			.test_id(test)
			.on_press(move || {
				change(&state, CaptureChange::ScreenHours { hours: Some(next) });
			})
	};
	let clock = |hour: u8| {
		Text(format!("{hour:02}:00"))
			.class("w-14 text-center text-base font-semibold font-mono text-[#F4F1FF]")
	};
	let earlier = |hour: u8| (hour + 23) % 24;
	let later = |hour: u8| (hour + 1) % 24;
	let to = |hour: u8| if hour == 0 { 24 } else { hour };
	let stepper = |name: &'static str, minus: Element, hour: u8, plus: Element| {
		View()
			.class("flex-row items-center gap-2")
			.child(Text(name).class("w-12 text-[13px] text-[#B4AEE0]"))
			.child(minus)
			.child(clock(hour))
			.child(plus)
	};
	View()
		.class("gap-3 p-4 rounded-xl bg-[#120F2E]")
		.child(stepper(
			"From",
			step(
				"−",
				"Start hour earlier",
				"capture-from-earlier",
				ScreenHours {
					from: earlier(hours.from),
					..hours
				},
			),
			hours.from,
			step(
				"+",
				"Start hour later",
				"capture-from-later",
				ScreenHours {
					from: later(hours.from),
					..hours
				},
			),
		))
		.child(stepper(
			"Until",
			step(
				"−",
				"End hour earlier",
				"capture-to-earlier",
				ScreenHours {
					to: to(earlier(hours.to % 24)),
					..hours
				},
			),
			hours.to % 24,
			step(
				"+",
				"End hour later",
				"capture-to-later",
				ScreenHours {
					to: to(later(hours.to % 24)),
					..hours
				},
			),
		))
		.child(tick(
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
		))
		.child(
			Text(if hours.from > hours.to % 24 && hours.to != 24 {
				"Runs overnight, into the next morning."
			} else {
				"Outside these hours whelmo takes no screenshots."
			})
			.class(META),
		)
}

fn never(state: &State, settings: &CaptureSettings) -> Element {
	let mut card = View()
		.class(CARD)
		.child(setting(
			state,
			"Skip private browsing",
			"Private and incognito windows are skipped, and so are their titles.",
			settings.skip_private,
			"capture-private",
			|on| CaptureChange::SkipPrivate { on },
		))
		.child(rule())
		.child(
			View()
				.class("gap-1")
				.child(Text("Apps whelmo never captures").class(ROW_TITLE))
				.child(
					Text(
						"No screenshots or window titles while they're in front. Password \
						 managers are here from the start.",
					)
					.class(MUTED),
				),
		);
	if !settings.excluded.is_empty() {
		let mut list = View().class("rounded-xl border border-[#2A2560] bg-[#120F2E]");
		for (index, app) in settings.excluded.iter().enumerate() {
			list = list.child(excluded_row(state, app, index == 0));
		}
		card = card.child(list);
	}
	if !settings.recent.is_empty() {
		card = card.child(
			View()
				.class("gap-2")
				.child(Text("Used lately. Click one to add it.").class(META))
				.child(View().class("flex-row flex-wrap gap-2").children(
					settings.recent.iter().map(|app| {
						let state = state.clone();
						let id = app.id.clone();
						Button(format!("+ {}", app.name))
							.class(kit::ROW_ACTION)
							.accessibility_label(format!("Never capture {}", app.name))
							.test_id(format!("capture-exclude-{}", app.id))
							.on_press(move || {
								change(&state, CaptureChange::Exclude { app: id.clone() });
							})
					}),
				)),
		);
	}
	card
}

fn excluded_row(state: &State, app: &AppChoice, first: bool) -> Element {
	let state = state.clone();
	let id = app.id.clone();
	let text = Text(&app.name).class(format!("flex-1 {ROW_TITLE}"));
	View()
		.class(if first {
			"flex-row items-center gap-3 pl-4 pr-2 py-1.5"
		} else {
			"flex-row items-center gap-3 pl-4 pr-2 py-1.5 border-t border-[#2A2560]"
		})
		.child(theme::icon(Icon::Shield, "w-4 h-4 text-[#5BE0B3]"))
		.child(text)
		.child(kit::icon_action(
			Icon::Close,
			format!("Capture {} again", app.name),
			false,
			format!("capture-include-{}", app.id),
			move || change(&state, CaptureChange::Include { app: id.clone() }),
		))
}

/// The field and its button are one 42 pt row, so they line up exactly.
const ADD_FIELD: &str =
	"flex-1 flex-row items-center px-3 h-[42px] rounded-lg border border-[#756BC2] bg-[#0E0C24]";
/// The action beside the field, at the same height and edge weight.
const ADD_BUTTON: &str = "h-[42px] px-4 rounded-lg border border-[#756BC2] bg-[#1E1A4A] \
                          text-[#F4F1FF] text-[13px] font-medium hover:bg-[#2A2466] \
                          active:bg-[#2A2466]";

/// Exclude an app by its id. The field keeps its native view across the
/// redraws above, so typing keeps its focus while replies arrive.
fn add_app(state: &State) -> Element {
	let (typing, adding, submitting) = (state.clone(), state.clone(), state.clone());
	// The native field shows the committed value, so the field binds the
	// draft: a reply that redraws the cards keeps what was typed, and
	// clearing the draft empties the field on screen.
	let typed = state.capture.with(|panel| panel.typed.clone());
	View()
		.class(CARD)
		.child(
			View()
				.class("gap-1")
				.child(Text("Exclude another app").class(ROW_TITLE))
				.child(Text("Not listed above? Type it here.").class(MUTED)),
		)
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(
					View()
						.class(ADD_FIELD)
						.test_id("capture-add-app-field")
						.child(
							TextInput()
								.class(kit::INPUT)
								.placeholder(APP_HINT)
								.accessibility_label("App to exclude")
								.test_id("capture-add-app")
								.value(typed)
								.on_change(move |text: &str| {
									let mut panel = typing.capture.get_untracked();
									text.clone_into(&mut panel.typed);
									typing.capture.set(panel);
								})
								.on(NativeEventSlot::Submit, move |event| {
									if let NativeEvent::Submit { value } = event {
										exclude(&submitting, value);
									}
									EventOutcome::Handled
								}),
						),
				)
				.child(
					Button("Exclude")
						.class(ADD_BUTTON)
						.test_id("capture-add-app-go")
						.on_press(move || {
							let typed = adding.capture.get_untracked().typed;
							exclude(&adding, &typed);
						}),
				),
		)
}

/// Exclude what was typed, once: the button and the field's Return key both
/// come here, and an empty field sends nothing.
fn exclude(state: &State, typed: &str) {
	let app = typed.trim().to_owned();
	if app.is_empty() {
		return;
	}
	let mut panel = state.capture.get_untracked();
	panel.typed.clear();
	panel.added += 1;
	state.capture.set(panel);
	change(state, CaptureChange::Exclude { app });
}

/// An example app id, in this platform's own form.
#[cfg(feature = "linux")]
const APP_HINT: &str = "App id, like org.gnome.TextEditor";
#[cfg(feature = "windows")]
const APP_HINT: &str = "App name, like notepad.exe";
#[cfg(not(any(feature = "linux", feature = "windows")))]
const APP_HINT: &str = "Bundle id, like com.apple.Notes";

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::Mutex;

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

	/// The text the app field shows, which is the value a backend sends with
	/// the next Submit after the person typed.
	fn shown(tester: &WidgetTester) -> String {
		tester
			.get_by_test_id("capture-add-app")
			.unwrap()
			.props
			.value
			.clone()
			.unwrap_or_default()
	}

	/// Sends the submit event a backend sends when Enter is pressed, carrying
	/// what the field shows, then renders the result.
	fn press_enter(tester: &mut WidgetTester) {
		let value = shown(tester);
		let mut pending = tester.surface().root().into_iter().collect::<Vec<_>>();
		let field = loop {
			let id = pending.pop().expect("the submitted field");
			if tester.surface().props(id).test_id() == Some("capture-add-app") {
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

	#[test]
	fn time_steps_say_which_end_and_which_way_they_move() {
		let (state, _) = state();
		let tester = WidgetTester::new(
			move || hours_picker(&state, ScreenHours::default()),
			520.0,
			260.0,
		)
		.unwrap();
		for (id, label) in [
			("capture-from-earlier", "Start hour earlier"),
			("capture-from-later", "Start hour later"),
			("capture-to-earlier", "End hour earlier"),
			("capture-to-later", "End hour later"),
		] {
			let step = tester.get_by_test_id(id).unwrap();
			assert_eq!(
				step.props.accessibility_label.as_deref(),
				Some(label),
				"{id} is named for what it does, not for its test id"
			);
		}
	}

	#[test]
	fn the_app_field_and_its_button_line_up() {
		let (state, _) = state();
		let tester = WidgetTester::new(move || add_app(&state), 640.0, 260.0).unwrap();
		let field = tester.get_by_test_id("capture-add-app-field").unwrap();
		let button = tester.get_by_test_id("capture-add-app-go").unwrap();
		assert!(
			(field.frame.height - button.frame.height).abs() < 0.01,
			"the field and its button share one height"
		);
		assert!((field.frame.height - 42.0).abs() < 0.01);
	}

	#[test]
	fn excluding_an_app_sends_once_and_never_an_empty_id() {
		let (state, sent) = state();
		let (view, keeper) = (state.clone(), Arc::clone(&sent));
		let mut tester = WidgetTester::new(move || add_app(&view), 640.0, 260.0).unwrap();
		// An empty field never sends, from the button or from Enter.
		tester.tap(&Finder::test_id("capture-add-app-go")).unwrap();
		press_enter(&mut tester);
		assert!(keeper.lock().unwrap().is_empty());

		tester
			.enter_text(
				&Finder::test_id("capture-add-app"),
				"  org.gnome.TextEditor  ",
			)
			.unwrap();
		assert_eq!(
			shown(&tester),
			"  org.gnome.TextEditor  ",
			"the field commits the draft so a redraw restores it"
		);
		// A reply that redraws the settings keeps the draft on screen.
		let mut panel = state.capture.get_untracked();
		panel.busy = true;
		state.capture.set(panel);
		tester.pump();
		assert_eq!(shown(&tester), "  org.gnome.TextEditor  ");

		tester.tap(&Finder::test_id("capture-add-app-go")).unwrap();
		assert_eq!(
			keeper.lock().unwrap().as_slice(),
			[Command::ChangeCapture(CaptureChange::Exclude {
				app: "org.gnome.TextEditor".into()
			})]
		);
		assert_eq!(state.capture.get_untracked().typed, "");
		assert_eq!(state.capture.get_untracked().added, 1);
		assert_eq!(shown(&tester), "", "the submitted field is visibly empty");

		// The same path with Return, then a second Enter with nothing shown.
		tester
			.enter_text(&Finder::test_id("capture-add-app"), "com.apple.Notes")
			.unwrap();
		press_enter(&mut tester);
		assert_eq!(
			keeper.lock().unwrap().as_slice(),
			[
				Command::ChangeCapture(CaptureChange::Exclude {
					app: "org.gnome.TextEditor".into()
				}),
				Command::ChangeCapture(CaptureChange::Exclude {
					app: "com.apple.Notes".into()
				}),
			]
		);
		assert_eq!(shown(&tester), "");
		press_enter(&mut tester);
		assert_eq!(keeper.lock().unwrap().len(), 2, "an empty field is safe");
	}
}
