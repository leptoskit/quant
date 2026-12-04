//! The Now tab: what Quant is recording, and the one thing people come to
//! the window for — getting a stretch of the last day back as a clip.
//!
//! The clip buttons send [`Command::Save`]; the service saves that much of
//! the Rewind buffer, the daemon transcribes it, and it lands in Clips.

use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Checkbox;
use leptoskit::prelude::Element;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;
use leptoskit::prelude::With;
use quant_model::Command;
use quant_model::Link;
use quant_model::Moment;
use quant_model::SourceRow;

use super::BODY;
use super::CAPTION;
use super::CARD;
use super::CONTROL;
use super::HEADING;
use super::MUTED;
use super::PRIMARY;
use super::QUIET;
use super::State;
use super::Tab;
use crate::theme;
use crate::theme::Icon;

/// How far back each clip button reaches, in minutes, and how it reads.
pub(super) const CLIPS: [(u32, &str, &str); 4] = [
	(1, "1", "minute"),
	(5, "5", "minutes"),
	(15, "15", "minutes"),
	(60, "1", "hour"),
];

/// The raised card that holds the clip buttons.
const HERO: &str = "gap-5 p-6 rounded-3xl border border-[#3A3380] bg-[#1E1A4A]";
/// One clip button.
const CLIP: &str = "flex-1 items-center gap-1 py-4 rounded-2xl border border-[#4A42A0] \
                    bg-[#2A2466] active:bg-[#3A3380]";
/// The clip button most people want.
const CLIP_MAIN: &str = "flex-1 items-center gap-1 py-4 rounded-2xl border border-[#8B7CFF] \
                         bg-[#6B5BF5] active:bg-[#5A4AE6]";
/// A clip button while there is nothing to clip.
const CLIP_OFF: &str =
	"flex-1 items-center gap-1 py-4 rounded-2xl border border-[#2A2560] bg-[#17143A] opacity-50";

/// What the Now tab shows, as a region key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NowPart {
	link: Link,
	daemon: Option<String>,
	paused: bool,
	sources: Vec<SourceRow>,
	moments: Vec<Moment>,
	opens_at_login: Option<bool>,
}

/// The tab.
pub(super) fn tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	View().class("gap-4").child(For(
		move || {
			vec![snapshot.with(|s| {
				NowPart {
					link: s.link.clone(),
					daemon: s.daemon.clone(),
					paused: s.paused,
					sources: s.sources.clone(),
					moments: s.moments.iter().take(3).cloned().collect(),
					opens_at_login: s.opens_at_login,
				}
			})]
		},
		Clone::clone,
		move |part| view(&state, &part),
	))
}

fn view(state: &State, part: &NowPart) -> Element {
	if part.link != Link::Ready {
		return View()
			.class("gap-4")
			.child(super::link_card(&part.link, part.daemon.as_deref()));
	}
	let mut view = View()
		.class("gap-4")
		.child(clip_card(state, part))
		.child(recent(state, &part.moments))
		.child(sources(state, &part.sources, part.paused))
		.child(pause(state, part.paused));
	if let Some(enabled) = part.opens_at_login {
		let state = state.clone();
		view = view.child(
			View()
				.class("flex-row items-center gap-3 px-1")
				.child(
					Checkbox(enabled)
						.accessibility_label("Open Quant at login")
						.test_id("open-at-login")
						.on_toggle(move |enabled| state.send(Command::OpenAtLogin { enabled })),
				)
				.child(Text("Open Quant at login").class(BODY)),
		);
	}
	view.child(
		Text(format!(
			"Your private vault{} · everything stays on this computer",
			part.daemon
				.as_deref()
				.map(|version| format!(" {version}"))
				.unwrap_or_default()
		))
		.class("px-1 text-xs text-[#6A64A8]"),
	)
}

/// Whether the Rewind buffer is recording, and if not, why.
fn rewind(sources: &[SourceRow], paused: bool) -> Result<(), String> {
	if paused {
		return Err("Capture is paused. Resume to keep recording.".to_owned());
	}
	match sources.iter().find(|source| source.name == "rewind") {
		Some(source) if source.running => Ok(()),
		Some(source) => {
			Err(source
				.detail
				.clone()
				.unwrap_or_else(|| "Rewind is off. Turn it on in Capture.".to_owned()))
		}
		// Not reported yet: let the daemon say what it has.
		None => Ok(()),
	}
}

fn clip_card(state: &State, part: &NowPart) -> Element {
	let recording = rewind(&part.sources, part.paused);
	let live = recording.is_ok();
	let status = View()
		.class("flex-row items-center gap-2")
		.child(View().class(if live {
			"w-2.5 h-2.5 rounded-full bg-[#FF7A59] animate-pulse"
		} else {
			"w-2.5 h-2.5 rounded-full bg-[#6A64A8]"
		}))
		.child(
			Text(if live {
				"RECORDING · THE LAST 24 HOURS ARE KEPT"
			} else {
				"NOT RECORDING"
			})
			.class(if live {
				"text-xs font-semibold text-[#FF9C80]"
			} else {
				"text-xs font-semibold text-[#A9A3D6]"
			})
			.test_id("recording"),
		);
	let buttons = View()
		.class("flex-row gap-3")
		.children(CLIPS.into_iter().map(|(minutes, amount, unit)| {
			let state = state.clone();
			let class = match (live, minutes) {
				(false, _) => CLIP_OFF,
				(true, 5) => CLIP_MAIN,
				(true, _) => CLIP,
			};
			Pressable(format!("Clip the last {amount} {unit}"))
				.class(class)
				.enabled(live)
				.test_id(format!("save-{minutes}"))
				.on_press(move || state.send(Command::Save { minutes }))
				.child(Text(amount).class("text-3xl font-bold text-white"))
				.child(Text(unit).class("text-xs font-medium text-[#E4E0FA]"))
		}));
	let mut card = View()
		.class(HERO)
		.child(status)
		.child(
			View()
				.class("gap-2")
				.child(Text("Get that bit back.").class("text-3xl font-bold text-[#F4F1FF]"))
				.child(
					Text(
						"Quant keeps a private, rolling recording of your microphone and \
						 everything this computer plays. Clip the stretch you need before it \
						 rolls away.",
					)
					.class("text-sm leading-relaxed text-[#CFC8FF]"),
				),
		)
		.child(Text("CLIP THE LAST").class("text-[11px] font-semibold text-[#9D90FF]"))
		.child(buttons);
	card = match recording {
		Ok(()) => {
			card.child(
				Text(
					"Clips are transcribed on this computer and appear under Clips. Calls are \
					 kept on their own.",
				)
				.class(CAPTION),
			)
		}
		Err(reason) => card.child(Text(reason).class("text-sm text-[#FFC46B]")),
	};
	card
}

fn recent(state: &State, moments: &[Moment]) -> Element {
	let all = state.clone();
	let header = View()
		.class("flex-row items-center justify-between")
		.child(Text("Recently kept").class(HEADING))
		.child(
			Button("All clips")
				.class(QUIET)
				.test_id("all-clips")
				.on_press(move || all.tab.set(Tab::Moments)),
		);
	let mut card = View().class(CARD).child(header);
	if moments.is_empty() {
		card = card.child(
			Text("Nothing kept yet. Clip the last few minutes above, or finish a call.")
				.class(MUTED),
		);
	}
	card.children(moments.iter().map(|moment| clip_row(state, moment)))
}

/// One kept clip, compact: what it is, when, and a way to hear it.
pub(super) fn clip_row(state: &State, moment: &Moment) -> Element {
	let call = moment.title.starts_with("Call on ");
	let play = state.clone();
	let id = moment.id.clone();
	View()
		.class("flex-row items-center gap-3 pt-3 border-t border-[#2A2560]")
		.child(if call {
			theme::tile(Icon::Call)
		} else {
			theme::tile(Icon::Clip)
		})
		.child(
			View()
				.class("flex-1 gap-1")
				.child(Text(&moment.title).class("text-sm font-semibold text-[#F4F1FF]"))
				.child(Text(format!("{} · {}", moment.when, moment.duration)).class(CAPTION))
				.children(
					moment
						.snippet
						.as_ref()
						.map(|snippet| Text(snippet).class(MUTED)),
				),
		)
		.child(
			Button("Play")
				.class(CONTROL)
				.enabled(moment.playable)
				.test_id(format!("play-{id}"))
				.on_press(move || play.send(Command::Play { id: id.clone() })),
		)
}

/// A source's name and icon, as a person would put it.
fn describe(name: &str) -> (&'static str, Icon) {
	match name {
		"rewind" => ("Rewind", Icon::Clock),
		"calls" => ("Calls", Icon::Call),
		"audio" => ("Listener", Icon::Mic),
		"screen" => ("Screen", Icon::Screen),
		"apps" => ("Apps", Icon::Apps),
		"input" => ("Typing", Icon::Keys),
		_ => ("Other", Icon::Pulse),
	}
}

fn sources(state: &State, sources: &[SourceRow], paused: bool) -> Element {
	let tiles = sources.iter().map(|source| {
		let (name, icon) = describe(&source.name);
		let running = source.running && !paused;
		let state = state.clone();
		let detail = if paused {
			"Paused".to_owned()
		} else {
			source
				.detail
				.clone()
				.unwrap_or_else(|| if running { "On" } else { "Off" }.to_owned())
		};
		let mut tile = View()
			.class(if running {
				"w-[48%] gap-2 p-4 rounded-2xl border border-[#2A2560] bg-[#141134]"
			} else {
				"w-[48%] gap-2 p-4 rounded-2xl border border-[#2A2560] bg-[#100E2A] opacity-80"
			})
			.child(
				View()
					.class("flex-row items-center gap-2")
					.child(if running {
						theme::icon(icon, theme::ICON_OK)
					} else {
						theme::icon(icon, "w-5 h-5 text-[#6A64A8]")
					})
					.child(Text(name).class("flex-1 text-sm font-semibold text-[#F4F1FF]"))
					.child(View().class(if running {
						"w-2 h-2 rounded-full bg-[#5BE0B3]"
					} else {
						"w-2 h-2 rounded-full bg-[#4A4478]"
					})),
			)
			.child(
				Text(detail)
					.class(CAPTION)
					.test_id(format!("source-{}", source.name)),
			);
		if let Some(pane) = source.settings {
			tile = tile.child(
				Button("Open Settings")
					.class(CONTROL)
					.test_id(format!("settings-{}", source.name))
					.on_press(move || state.send(Command::OpenSettings { pane })),
			);
		}
		tile
	});
	View()
		.class("gap-3")
		.child(Text("What Quant records").class("px-1 text-sm font-semibold text-[#F4F1FF]"))
		.child(View().class("flex-row flex-wrap gap-3").children(tiles))
		.children(
			sources
				.is_empty()
				.then(|| Text("No sources have reported yet.").class(MUTED)),
		)
}

fn pause(state: &State, paused: bool) -> Element {
	let row = View().class("flex-row flex-wrap items-center gap-2");
	let row = if paused {
		let state = state.clone();
		row.child(Text("Capture is paused.").class("flex-1 text-sm text-[#FFC46B]"))
			.child(
				Button("Resume recording")
					.class(PRIMARY)
					.test_id("resume")
					.on_press(move || state.send(Command::Resume)),
			)
	} else {
		row.child(Text("Need a moment off the record?").class("flex-1 text-sm text-[#CFC8FF]"))
			.children(
				[
					("30 min", Some(30)),
					("1 hour", Some(60)),
					("Until I resume", None),
				]
				.into_iter()
				.map(|(label, minutes)| {
					let state = state.clone();
					Button(format!("Pause {label}"))
						.class(CONTROL)
						.on_press(move || state.send(Command::Pause { minutes }))
				}),
			)
	};
	View().class(CARD).child(row)
}
