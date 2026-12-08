//! The Now tab: what Quant is recording, and the one thing people come to
//! the window for — getting a stretch of the last day back as a clip.
//!
//! The clip buttons send [`Command::Save`]; the service saves that much of
//! the Rewind buffer, the daemon transcribes it, and it lands in Clips.

use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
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

use super::State;
use super::Tab;
use super::kit;
use super::kit::CARD;
use super::kit::EYEBROW;
use super::kit::HERO;
use super::kit::LINK;
use super::kit::LIST;
use super::kit::LIST_FIRST;
use super::kit::LIST_ROW;
use super::kit::META;
use super::kit::MUTED;
use super::kit::PRIMARY;
use super::kit::ROW_TITLE;
use super::kit::SECONDARY;
use crate::theme;
use crate::theme::Icon;

/// How far back each clip button reaches, in minutes, and how it reads.
pub(super) const CLIPS: [(u32, &str, &str); 4] = [
	(1, "1", "min"),
	(5, "5", "min"),
	(15, "15", "min"),
	(60, "1", "hour"),
];

/// How long a pause lasts, and what to call it. `None` waits for Resume.
pub(super) const PAUSES: [(Option<u32>, &str); 3] = [
	(Some(15), "Pause 15 min"),
	(Some(60), "Pause 1 hour"),
	(None, "Until I resume"),
];

/// One clip button. Every length looks the same: pressing one saves.
const CLIP: &str =
	"flex-1 items-center gap-0.5 rounded-xl bg-[#5B4BD6] hover:bg-[#6656E0] active:bg-[#4A3BB8]";
/// A clip button while there is nothing to clip.
const CLIP_OFF: &str =
	"flex-1 items-center gap-0.5 rounded-xl border border-[#3A3380] bg-[#17143A] opacity-60";

/// What the Now tab shows, as a region key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NowPart {
	link: Link,
	daemon: Option<String>,
	paused: bool,
	sources: Vec<SourceRow>,
	moments: Vec<Moment>,
	open: bool,
}

/// The tab.
pub(super) fn tab(state: &State) -> Element {
	let snapshot = state.snapshot;
	let state = state.clone();
	View().class("gap-5").child(For(
		move || {
			vec![snapshot.with(|s| {
				NowPart {
					link: s.link.clone(),
					daemon: s.daemon.clone(),
					paused: s.paused,
					sources: s.sources.clone(),
					moments: s.moments.iter().take(3).cloned().collect(),
					open: s.owner.is_some(),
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
			.class("gap-5")
			.child(kit::page(
				"Now",
				"Quant records once this window can reach it.",
				None,
			))
			.child(super::link_card(&part.link, part.daemon.as_deref()));
	}
	let recording = rewind(&part.sources, part.paused);
	View()
		.class("gap-5")
		.child(kit::page(
			"Now",
			"Quant keeps the last 24 hours of sound on this computer, ready to save.",
			None,
		))
		.child(clip_card(state, recording))
		.child(View().class(CARD).child(pause_row(state, part.paused, "")))
		.child(recent(state, &part.moments, part.open))
		.child(sources(state, &part.sources, part.paused))
		.child(
			View()
				.class("flex-row items-center justify-center gap-2 pt-1")
				.child(theme::icon(Icon::Shield, "w-3.5 h-3.5 text-[#9A93D0]"))
				.child(
					Text(
						"Everything Quant keeps is encrypted and stays on this computer. Only \
						 agents you approve can read it.",
					)
					.class(META),
				),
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

/// The four "save the last" lengths, the same control on Now and Clips.
pub(super) fn save_tiles(state: &State, live: bool) -> Element {
	View()
		.class("flex-row gap-3")
		.children(CLIPS.into_iter().map(|(minutes, amount, unit)| {
			let state = state.clone();
			Pressable(format!("Save the last {amount} {unit}"))
				.class(format!(
					"{} h-11 flex-row justify-center gap-1",
					if live { CLIP } else { CLIP_OFF }
				))
				.enabled(live)
				.test_id(format!("save-{minutes}"))
				.on_press(move || state.send(Command::Save { minutes }))
				.child(Text(amount).class("text-[15px] font-bold text-white"))
				.child(Text(unit).class("text-[15px] font-medium text-white"))
		}))
}

fn clip_card(state: &State, recording: Result<(), String>) -> Element {
	let card = View()
		.class(HERO)
		.test_id("save-card")
		.child(Text("SAVE THE LAST").class(EYEBROW))
		.child(save_tiles(state, recording.is_ok()));
	match recording {
		Ok(()) => {
			card.child(
				Text("Clips are transcribed here and appear in Clips. Calls save themselves.")
					.class(META),
			)
		}
		Err(reason) => card.child(kit::note("Nothing to save right now", &reason)),
	}
}

fn recent(state: &State, moments: &[Moment], open: bool) -> Element {
	let all = state.clone();
	let header = kit::section(
		None,
		"RECENT CLIPS",
		Some(
			Button("All clips")
				.class(LINK)
				.test_id("all-clips")
				.on_press(move || all.tab.set(Tab::Moments)),
		),
	);
	if moments.is_empty() {
		return View().class("gap-2").child(header).child(
			View().class(CARD).child(
				Text("Nothing saved yet. Save the last few minutes above, or finish a call.")
					.class(MUTED),
			),
		);
	}
	let mut list = View().class(LIST);
	for (index, moment) in moments.iter().enumerate() {
		list = list.child(clip_row(state, moment, index == 0, open, None, None));
	}
	View().class("gap-2").child(header).child(list)
}

/// One kept clip, drawn the same on Now and Clips: a tile, the title with
/// its actions at the end of the line, when and how long, and what was said.
/// `more` adds actions after Play; `editor` stands in for the title while it
/// is being renamed.
pub(super) fn clip_row(
	state: &State,
	moment: &Moment,
	first: bool,
	open: bool,
	more: Option<Element>,
	editor: Option<Element>,
) -> Element {
	let call = moment.title.starts_with("Call on ");
	let play = state.clone();
	let id = moment.id.clone();
	let editing = editor.is_some();
	let head = match editor {
		Some(editor) => editor,
		None => Text(&moment.title).class(ROW_TITLE),
	};
	let actions = (!editing).then(|| {
		View()
			.class("flex-row items-center gap-2")
			.child(
				Pressable(format!("Play {}", moment.title))
					.class(if moment.playable {
						"flex-row items-center gap-1.5 min-h-[32px] px-3 rounded-lg border \
						 border-[#8E86D8] bg-[#1E1A4A] hover:bg-[#2A2466] active:bg-[#2A2466]"
					} else {
						"flex-row items-center gap-1.5 min-h-[32px] px-3 rounded-lg border \
						 border-[#3A3380] opacity-50"
					})
					.enabled(moment.playable)
					.test_id(format!("play-{id}"))
					.on_press(move || play.send(Command::Play { id: id.clone() }))
					.child(theme::icon(Icon::Play, "w-3.5 h-3.5 text-[#F4F1FF]"))
					.child(Text("Play").class("text-[13px] font-medium text-[#F4F1FF]")),
			)
			.children(more)
	});
	View()
		.class(if first { LIST_FIRST } else { LIST_ROW })
		.child(if call {
			theme::tile(Icon::Call)
		} else {
			theme::tile(Icon::Clip)
		})
		.child(
			View()
				.class("flex-1 gap-1")
				.child(
					View()
						.class("flex-row items-start gap-3")
						.child(View().class("flex-1 gap-0.5 pt-1").child(head).child(
							Text(format!("{} · {}", moment.when, moment.duration)).class(META),
						))
						.children(actions),
				)
				.children(
					moment
						.snippet
						.as_ref()
						.filter(|_| open)
						.map(|snippet| View().class("pt-1").child(kit::excerpt(snippet))),
				),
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

fn source_tile(state: &State, source: &SourceRow, paused: bool) -> Element {
	let (name, icon) = describe(&source.name);
	let running = source.running && !paused;
	let state = state.clone();
	let detail = source.detail.clone().unwrap_or_else(|| {
		if running {
			"Recording".to_owned()
		} else {
			"Off".to_owned()
		}
	});
	let frame = if running {
		"flex-1 gap-2 p-4 rounded-xl border border-[#2A2560] bg-[#17143A]"
	} else {
		"flex-1 gap-2 p-4 rounded-xl border border-[#2A2560] bg-[#120F2E]"
	};
	// A tile opens its settings in Capture, unless it carries its own button.
	let mut tile = if source.settings.is_some() {
		View().class(frame)
	} else {
		let open = state.clone();
		Pressable(format!("{name} settings"))
			.class(format!("{frame} hover:border-[#4A4390]"))
			.test_id(format!("source-open-{}", source.name))
			.on_press(move || open.tab.set(Tab::Capture))
	};
	tile = tile
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(if running {
					theme::icon(icon, "w-[18px] h-[18px] text-[#B7AEFF]")
				} else {
					theme::icon(icon, "w-[18px] h-[18px] text-[#9A93D0]")
				})
				.child(Text(name).class("flex-1 text-sm font-semibold text-[#F4F1FF]"))
				.child(kit::status(
					running,
					if paused {
						"Paused"
					} else if running {
						"On"
					} else {
						"Off"
					},
				)),
		)
		.child(
			Text(detail)
				.class(META)
				.test_id(format!("source-{}", source.name)),
		);
	if let Some(pane) = source.settings {
		tile = tile.child(
			View().class("flex-row").child(
				Button("Open Settings")
					.class(SECONDARY)
					.test_id(format!("settings-{}", source.name))
					.on_press(move || state.send(Command::OpenSettings { pane })),
			),
		);
	}
	tile
}

fn sources(state: &State, sources: &[SourceRow], paused: bool) -> Element {
	let rows = sources.chunks(2).map(|pair| {
		let mut row = View()
			.class("flex-row gap-3")
			.children(pair.iter().map(|source| source_tile(state, source, paused)));
		if pair.len() == 1 {
			row = row.child(View().class("flex-1"));
		}
		row
	});
	View()
		.class("gap-3")
		.child(kit::section(None, "WHAT QUANT RECORDS", None))
		.children(rows)
		.children(
			sources
				.is_empty()
				.then(|| Text("No sources have reported yet.").class(MUTED)),
		)
}

/// Pause for a while, or resume: the same control on Now and Capture.
/// `prefix` keeps each tab's test ids apart.
pub(super) fn pause_row(state: &State, paused: bool, prefix: &str) -> Element {
	if paused {
		let state = state.clone();
		return View()
			.class("flex-row flex-wrap items-center gap-3")
			.child(theme::icon(Icon::Clock, "w-5 h-5 text-[#FFC46B]"))
			.child(
				View()
					.class("flex-1 gap-0.5")
					.child(Text("Recording is paused").class(ROW_TITLE))
					.child(Text("Nothing is captured until you resume.").class(MUTED)),
			)
			.child(
				Button("Resume recording")
					.class(PRIMARY)
					.test_id(format!("{prefix}resume"))
					.on_press(move || state.send(Command::Resume)),
			);
	}
	View()
		.class("gap-3")
		.child(
			View()
				.class("gap-0.5")
				.child(Text("Need a moment off the record?").class(ROW_TITLE))
				.child(
					Text("Pausing stops every source until the time is up or you resume.")
						.class(MUTED),
				),
		)
		.child(
			View()
				.class("flex-row flex-wrap items-center gap-2")
				.children(PAUSES.into_iter().map(|(minutes, label)| {
					let state = state.clone();
					Button(label)
						.class(SECONDARY)
						.accessibility_label(match minutes {
							Some(_) => label.to_owned(),
							None => "Pause until I resume".to_owned(),
						})
						.test_id(format!(
							"{prefix}pause-{}",
							minutes.map_or_else(|| "off".to_owned(), |m| m.to_string())
						))
						.on_press(move || state.send(Command::Pause { minutes }))
				})),
		)
}
