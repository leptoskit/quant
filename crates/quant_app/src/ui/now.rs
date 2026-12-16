//! The Now tab: a quiet recording instrument where time itself is the control.
//!
//! Rewind status, the four one-press save durations, and pause/resume share
//! one focal surface. Each save key carries a proportional 60-minute dial
//! rendered in native vector primitives (continuous violet sweep, sampled dial
//! dots, and a coral index tip at 12 o'clock marking now).

use std::f32::consts::FRAC_PI_2;
use std::f32::consts::TAU;

use leptoskit::native::Color;
use leptoskit::native::PathData;
use leptoskit::native::Stroke;
use leptoskit::native::StrokeScaling;
use leptoskit::native::VectorPath;
use leptoskit::native::ViewBox;
use leptoskit::native::reactive::For;
use leptoskit::prelude::Button;
use leptoskit::prelude::Element;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::Set;
use leptoskit::prelude::Text;
use leptoskit::prelude::Vector;
use leptoskit::prelude::View;
use leptoskit::prelude::With;
use leptoskit::prelude::WithUntracked;
use quant_model::Command;
use quant_model::Link;
use quant_model::Moment;
use quant_model::SourceRow;

use super::State;
use super::Tab;
use super::kit;
use super::kit::CARD;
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
pub(super) const CLIPS: [(u8, &str, &str); 4] = [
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

/// Where Now points when Rewind is paused or off: the daemon can still save
/// the audio it already recorded, from Clips.
const CLIPS_SAVE: &str = "Audio already recorded can still be saved from Clips.";

/// The focal instrument surface on Now.
const INSTRUMENT: &str = "gap-3 p-4 rounded-2xl border border-[#3E3785] bg-[#1D1947]";
/// One precision save key on Now: recessed dark well with a crisp violet
/// outline.
const SAVE_KEY: &str = "flex-1 min-w-[104px] items-center justify-center gap-1.5 px-2.5 py-2.5 \
                        rounded-xl border border-[#9688FA] bg-[#28215C] hover:bg-[#252059] \
                        hover:border-[#9D90FF] active:bg-[#2C266B]";
/// Compact save pill for the Clips tab's quiet save strip.
const SAVE_COMPACT: &str = "flex-row items-center justify-center gap-1.5 min-h-[30px] px-2.5 py-1 \
                            rounded-lg border border-[#756BC2] bg-[#17143A] hover:bg-[#252059] \
                            hover:border-[#9D90FF] active:bg-[#2C266B]";

/// Quiet inline pause button inside the focal instrument.
const PAUSE_KEY: &str = "min-h-[32px] px-3 py-1 rounded-lg border border-[#756BC2] bg-[#131033] \
                         text-[#F4F1FF] text-xs font-medium hover:bg-[#252059] \
                         hover:border-[#9D90FF] active:bg-[#2C266B]";
/// Prominent Resume action while capture is paused.
const RESUME_CTA: &str = "min-h-[36px] px-4 py-2 rounded-xl border border-[#A79BFF] bg-[#5B4BD6] \
                          text-white text-[13px] font-semibold hover:bg-[#6656E0] \
                          active:bg-[#4A3BB8]";
/// Distinct amber-edged button when a source is missing a system permission.
const PERMISSION_ACTION: &str = "min-h-[32px] px-3 py-1 rounded-lg border border-[#C89643] \
                                 bg-[#2D2236] text-[#FFD996] text-xs font-semibold \
                                 hover:bg-[#3A2B45] active:bg-[#3A2B45]";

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
	View().class("gap-4").child(For(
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
			.class("gap-4")
			.child(kit::page(
				"Now",
				"whelmo records once this window can reach it.",
				None,
			))
			.child(super::link_card(&part.link, part.daemon.as_deref()));
	}
	let recording = save_availability(&part.link, &part.sources, part.paused);
	View()
		.class("gap-4")
		.child(kit::page(
			"Now",
			"Reach back into recent audio on this computer, or pause capture.",
			None,
		))
		.child(instrument_card(
			state,
			&part.sources,
			part.paused,
			recording,
		))
		.child(sources(state, &part.sources, part.paused))
		.child(recent(state, &part.moments, part.open))
		.child(
			View()
				.class("flex-row items-center justify-center gap-2 pt-0.5")
				.child(theme::icon(Icon::Shield, "w-3.5 h-3.5 text-[#9A93D0]"))
				.child(
					Text(
						"Your vault is encrypted on this computer. Only agents you approve can \
						 read it.",
					)
					.class(META),
				),
		)
}

/// Whether Now can save live audio from Rewind, and if not, why.
/// Clips does not use this: it saves whatever the daemon already buffered,
/// even while Rewind is paused or off.
pub(super) fn save_availability(
	link: &Link,
	sources: &[SourceRow],
	paused: bool,
) -> Result<(), String> {
	if *link != Link::Ready {
		return Err("whelmo isn't connected right now.".to_owned());
	}
	rewind(sources, paused)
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

/// One value while Rewind is recording, another while it is off.
fn either<T>(live: bool, on: T, off: T) -> T {
	if live { on } else { off }
}

/// A path stroked as a vector drawing: round caps at the geometry's scale.
fn stroked(data: PathData, color: Color, width: f32) -> VectorPath {
	VectorPath::new(data).stroke(
		Stroke::new(color, width)
			.expect("a positive width")
			.round()
			.scaling(StrokeScaling::Drawing),
	)
}

/// A filled circle, the dial's unit of mark.
fn dot(cx: f32, cy: f32, radius: f32, color: Color) -> VectorPath {
	let circle = PathData::circle(cx, cy, radius).expect("a positive radius");
	VectorPath::new(circle).fill(color)
}

/// The counter-clockwise sweep from 12 o'clock, its sector fill, and its end.
fn sweep(minutes: u8) -> (String, String, f32, f32) {
	const CX: f32 = 24.0;
	const CY: f32 = 24.0;
	const R: f32 = 16.5;
	let fraction = f32::from(minutes.min(60)) / 60.0;
	let angle = -FRAC_PI_2 - fraction * TAU;
	let end_x = CX + R * angle.cos();
	let end_y = CY + R * angle.sin();
	let large = u8::from(minutes > 30);
	let arc = format!("M{CX} 7.5A{R} {R} 0 {large} 0 {end_x:.2} {end_y:.2}");
	let wedge = format!("M{CX} {CY}L{CX} 7.5A{R} {R} 0 {large} 0 {end_x:.2} {end_y:.2}Z");
	(arc, wedge, end_x, end_y)
}

/// A proportional 60-minute Rewind dial drawn in native vector primitives.
///
/// Twelve 5-minute graduation dots form the bezel; a continuous violet arc
/// sweeps counter-clockwise from 12 o'clock by the exact fraction of an hour;
/// a coral index tip at 12 o'clock marks live "now".
fn rewind_dial(minutes: u8, live: bool, size: &'static str) -> Element {
	const CX: f32 = 24.0;
	const CY: f32 = 24.0;
	const R: f32 = 16.5;

	let track = Color::rgba(0x81, 0x77, 0xC9, 0xFF);
	let dim = Color::rgba(0x5B, 0x53, 0xA8, 0xFF);
	let arc = theme::VIOLET;
	let wedge = Color::rgba(0x9D, 0x90, 0xFF, 0x2A);
	let lit = Color::rgba(0xDF, 0xDA, 0xFF, 0xFF);
	let tip = if live {
		theme::CORAL
	} else {
		Color::rgba(0x72, 0x6B, 0xAD, 0xFF)
	};

	let view_box = ViewBox::new(0.0, 0.0, 48.0, 48.0).expect("a positive size");
	let bezel = PathData::circle(CX, CY, R).expect("a positive radius");
	let mut drawing =
		Vector(view_box)
			.class(size)
			.aria_hidden(true)
			.path(stroked(bezel.clone(), track, 1.4));
	// Where a partial sweep ends. It sits right beside the coral tip at 12
	// o'clock, so it is drawn after the tip to stay visible.
	let mut endpoint = None;

	if minutes >= 60 {
		drawing = drawing
			.path(VectorPath::new(bezel.clone()).fill(wedge))
			.path(stroked(bezel, arc, 3.2));
		// Five subtle shrinking sampled dots echoing Quant's mark.
		for step in 0..5u8 {
			let angle = -FRAC_PI_2 + (f32::from(step) + 1.0) * (FRAC_PI_2 / 5.5);
			drawing = drawing.path(dot(
				CX + 11.4 * angle.cos(),
				CY + 11.4 * angle.sin(),
				1.65 - f32::from(step) * 0.18,
				arc,
			));
		}
	} else {
		let (arc_path, wedge_path, end_x, end_y) = sweep(minutes);
		endpoint = Some((end_x, end_y));
		drawing = drawing
			.path(
				VectorPath::new(PathData::parse(&wedge_path).expect("a valid wedge path"))
					.fill(wedge),
			)
			.path(stroked(
				PathData::parse(&arc_path).expect("a valid arc path"),
				arc,
				3.2,
			));
	}

	// Twelve 5-minute graduation dots around the dial (skipping 12 o'clock).
	for step in 1..12u8 {
		let angle = -FRAC_PI_2 - f32::from(step) * (TAU / 12.0);
		drawing = drawing.path(dot(
			CX + R * angle.cos(),
			CY + R * angle.sin(),
			if step % 3 == 0 { 1.45 } else { 1.0 },
			if step * 5 <= minutes { lit } else { dim },
		));
	}

	// Center pivot, and the coral live tip leaving the circle like Quant's
	// tail.
	drawing = drawing.path(dot(CX, CY, 1.5, dim)).path(stroked(
		PathData::parse("M24 2.6L24 8.2").expect("a valid index tip"),
		tip,
		2.8,
	));
	// The lit end of a short sweep sits beside the coral tip, so it is the
	// last mark drawn and a little larger than a graduation dot.
	if let Some((end_x, end_y)) = endpoint {
		drawing = drawing.path(dot(end_x, end_y, 2.2, lit));
	}
	drawing
}

/// Quiet directional time-mark in the instrument header: continuous violet
/// hairline -> sampled dots -> live coral tip.
fn rewind_rule(live: bool, paused: bool) -> Element {
	let line = either(
		live,
		Color::rgba(0x75, 0x6B, 0xC2, 0xFF),
		Color::rgba(0x46, 0x3F, 0x82, 0xFF),
	);
	let mark = either(live, theme::VIOLET, Color::rgba(0x5E, 0x56, 0x9C, 0xFF));
	let tip = if live {
		theme::CORAL
	} else if paused {
		Color::rgba(0xFF, 0xC4, 0x6B, 0xFF)
	} else {
		Color::rgba(0x6E, 0x67, 0xA8, 0xFF)
	};

	let view_box = ViewBox::new(0.0, 0.0, 84.0, 14.0).expect("a positive size");
	let base =
		PathData::parse("M2 7H50M10 4.5V9.5M22 5V9M34 4.5V9.5M46 5V9").expect("a valid rule path");
	let mut drawing = Vector(view_box)
		.class("w-[84px] h-[14px]")
		.aria_hidden(true)
		.path(stroked(base, line, 1.35));
	for (x, radius) in [(57.0, 1.2), (63.5, 1.55), (70.5, 1.9)] {
		drawing = drawing.path(dot(x, 7.0, radius, mark));
	}
	drawing.path(dot(79.0, 7.0, 2.7, tip))
}

/// The four save durations, as Now's precision keys or Clips' compact pills.
/// Both surfaces share the pressable, its labels, and the command it sends.
/// The off state is the same key faded, so it keeps one layout and palette.
fn save_keys(state: &State, live: bool, compact: bool) -> Element {
	let (key, label, amount, unit, dial) = if compact {
		(
			SAVE_COMPACT,
			"flex-row items-center gap-0.5",
			"text-[13px] font-bold text-[#F4F1FF]",
			"text-xs font-medium text-[#CFCBF2]",
			"w-[18px] h-[18px]",
		)
	} else {
		(
			SAVE_KEY,
			"flex-row items-center gap-1",
			"text-[16px] leading-5 font-bold text-[#F4F1FF]",
			"text-[12px] leading-5 font-medium text-[#CFCBF2]",
			"w-11 h-11",
		)
	};
	View()
		.class(if compact {
			"flex-row flex-wrap items-center gap-2"
		} else {
			"flex-row flex-wrap gap-2.5"
		})
		.children(CLIPS.into_iter().map(|(minutes, amount_text, unit_text)| {
			let state = state.clone();
			Pressable(format!("Save the last {amount_text} {unit_text}"))
				.class(key)
				.enabled(live)
				.opacity(if live { 1.0 } else { 0.6 })
				.test_id(format!("save-{minutes}"))
				.on_press(move || {
					state.send(Command::Save {
						minutes: u32::from(minutes),
					});
				})
				.child(rewind_dial(minutes, live, dial))
				.child(
					View()
						.class(label)
						.child(Text(amount_text).class(amount))
						.child(Text(unit_text).class(unit)),
				)
		}))
}

/// Compact inline save buttons for the Clips tab, sharing Now's dial marks
/// and enabled/disabled state without competing with the clips list.
pub(super) fn save_compact_tiles(state: &State, live: bool) -> Element {
	save_keys(state, live, true)
}

/// The single focal surface on Now: Rewind status, graduated save keys, and
/// inline pause/resume control.
fn instrument_card(
	state: &State,
	sources: &[SourceRow],
	paused: bool,
	saving: Result<(), String>,
) -> Element {
	let rewind = sources.iter().find(|source| source.name == "rewind");
	// Saving may fall back to the daemon when Rewind hasn't reported, but the
	// instrument only calls itself live while Rewind is actually recording.
	let live = !paused && rewind.is_some_and(|source| source.running);
	let waiting = rewind.is_some_and(|s| s.detail.as_deref() == Some("waiting for a call"));
	let (word, dot, ink, subtitle) = if paused {
		(
			"Paused",
			"w-2.5 h-2.5 rounded-full bg-[#FFC46B]",
			"text-xs font-semibold text-[#FFC46B]",
			"Capture paused across all sources",
		)
	} else if live {
		(
			"Live",
			"w-2.5 h-2.5 rounded-full bg-[#FF7A59] animate-pulse",
			"text-xs font-semibold text-[#FF957A]",
			"Saved clips are transcribed on this computer.",
		)
	} else if waiting {
		(
			"Waiting",
			"w-2.5 h-2.5 rounded-full border border-[#8E86D8]",
			"text-xs font-semibold text-[#B4AEE0]",
			"Rewind starts when a call is detected",
		)
	} else if rewind.is_some() {
		(
			"Off",
			"w-2.5 h-2.5 rounded-full border border-[#8E86D8]",
			"text-xs font-semibold text-[#B4AEE0]",
			"Rewind is turned off",
		)
	} else {
		(
			"Waiting",
			"w-2.5 h-2.5 rounded-full border border-[#8E86D8]",
			"text-xs font-semibold text-[#B4AEE0]",
			"Rewind hasn't reported yet",
		)
	};

	let header = View()
		.class("flex-row flex-wrap items-center justify-between gap-2")
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(View().class(dot))
				.child(
					Text("Save the last")
						.class("text-[15px] leading-5 font-semibold text-[#F4F1FF]"),
				)
				.child(Text("·").class("text-xs text-[#756BC2]"))
				.child(Text(word).class(ink)),
		)
		.child(rewind_rule(live, paused));

	let mut card = View()
		.class(INSTRUMENT)
		.test_id("save-card")
		.child(header)
		.child(save_keys(state, saving.is_ok(), false));

	if let Err(reason) = saving {
		card = if paused {
			card.child(paused_banner(state, &reason))
		} else if waiting {
			card.child(Text(subtitle).class(META))
		} else {
			card.child(View().test_id("save-blocked").child(kit::note(
				"Rewind is inactive",
				&format!("{reason} {CLIPS_SAVE}"),
			)))
		};
	} else {
		card = card.child(Text(subtitle).class(META));
	}

	if !paused {
		card = card.child(instrument_pause_bar(state));
	}
	card
}

/// Why nothing can be saved while paused, with Resume front and center.
fn paused_banner(state: &State, reason: &str) -> Element {
	View()
		.class(
			"flex-row flex-wrap items-center gap-3 p-3 rounded-xl border border-[#7A5D28] \
			 bg-[#261D36]",
		)
		.child(theme::icon(Icon::Clock, "w-5 h-5 text-[#FFC46B]"))
		.child(
			View()
				.class("flex-1 min-w-[180px] gap-0.5")
				.child(
					Text("Rewind is inactive")
						.class("text-[13px] leading-5 font-semibold text-[#FFC46B]"),
				)
				.child(Text(reason).class("text-xs leading-4 text-[#E4E0FA]"))
				.child(Text(CLIPS_SAVE).class(META)),
		)
		.child(resume_button(state, RESUME_CTA, "resume"))
}

/// Quiet inline pause control at the base of the focal instrument.
fn instrument_pause_bar(state: &State) -> Element {
	View()
		.class(
			"flex-row flex-wrap items-center justify-between gap-2 pt-3 border-t border-[#312B6B]",
		)
		.child(Text("Off the record").class("text-xs font-medium text-[#B4AEE0]"))
		.child(pause_actions(state, "", PAUSE_KEY))
}

/// A press that changes recording. A locked vault cannot pause or resume
/// capture, so the press opens the sidebar's unlock prompt and sends nothing:
/// the person chooses the action again once unlocked, and cancelling the
/// prompt never leaves a command waiting for a later unlock.
fn recording_action(state: &State, command: Command) -> impl Fn() + Send + Sync + 'static {
	let state = state.clone();
	move || {
		if state
			.snapshot
			.with_untracked(|snapshot| snapshot.owner.is_some())
		{
			state.send(command.clone());
		} else {
			state.unlocking.set(true);
		}
	}
}

/// The three pause lengths as buttons. `prefix` keeps each surface's test ids
/// apart, and `class` lets the instrument and Capture tune the same control.
fn pause_actions(state: &State, prefix: &str, class: &'static str) -> Element {
	View()
		.class("flex-row flex-wrap items-center gap-2")
		.children(PAUSES.into_iter().map(|(minutes, label)| {
			let action = Button(label)
				.class(class)
				.test_id(match minutes {
					Some(minutes) => format!("{prefix}pause-{minutes}"),
					None => format!("{prefix}pause-off"),
				})
				.on_press(recording_action(state, Command::Pause { minutes }));
			if minutes.is_none() {
				action.accessibility_label("Pause until I resume")
			} else {
				action
			}
		}))
}

/// Resume, the same action wherever capture is paused.
fn resume_button(state: &State, class: &'static str, test: impl Into<String>) -> Element {
	Button("Resume recording")
		.class(class)
		.test_id(test.into())
		.on_press(recording_action(state, Command::Resume))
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
				Text("Nothing saved yet. Pick a duration above to keep what just happened.")
					.class(MUTED),
			),
		);
	}
	let list = View().class(LIST).children(
		moments
			.iter()
			.enumerate()
			.map(|(index, moment)| clip_row(state, moment, index == 0, open, None, None)),
	);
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
		None => Text(moment.title.as_str()).class(ROW_TITLE),
	};
	let actions = (!editing).then(|| {
		View()
			.class("flex-row items-center gap-2")
			.child(
				Pressable(format!("Play {}", moment.title))
					.class(if moment.playable {
						"flex-row items-center gap-1.5 min-h-[32px] px-3 rounded-lg border \
						 border-[#756BC2] bg-[#1E1A4A] hover:bg-[#2A2466] active:bg-[#2A2466]"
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
	let needs_permission = source.settings.is_some();
	let running = source.running && !paused;
	let state = state.clone();
	// One word for what this source is doing, shared by the status pill and
	// the tile's accessible name.
	let status = if needs_permission {
		"Permission"
	} else if paused {
		"Paused"
	} else if running {
		"On"
	} else if source.detail.as_deref() == Some("waiting for a call") {
		"Waiting"
	} else {
		"Off"
	};
	let detail = source.detail.clone().unwrap_or_else(|| {
		if paused {
			"Paused".to_owned()
		} else if running {
			"Recording".to_owned()
		} else {
			"Off".to_owned()
		}
	});
	let frame = if needs_permission {
		"flex-1 min-w-[210px] gap-1.5 px-3.5 py-2.5 rounded-xl border border-[#7A5D28] bg-[#1E1838]"
	} else if running {
		"flex-1 min-w-[210px] gap-1.5 px-3.5 py-2.5 rounded-xl border border-[#2F2A6B] bg-[#17143A]"
	} else {
		"flex-1 min-w-[210px] gap-1.5 px-3.5 py-2.5 rounded-xl border border-[#2A2560] bg-[#120F2E]"
	};
	// A tile opens its settings in Capture, unless it needs a system
	// permission.
	let mut tile = if needs_permission {
		View().class(frame)
	} else {
		let open = state.clone();
		Pressable(format!("{name} settings, {status}"))
			.class(format!("{frame} hover:border-[#756BC2]"))
			.test_id(format!("source-open-{}", source.name))
			.on_press(move || open.tab.set(Tab::Capture))
	};
	let head = View()
		.class("flex-row items-center gap-2")
		.child(theme::icon(
			icon,
			if needs_permission {
				"w-4 h-4 text-[#FFC46B]"
			} else if running {
				"w-4 h-4 text-[#B7AEFF]"
			} else {
				"w-4 h-4 text-[#9A93D0]"
			},
		))
		.child(Text(name).class("flex-1 text-[13px] font-semibold text-[#F4F1FF]"))
		.child(if needs_permission {
			View()
				.class("flex-row items-center gap-1")
				.child(theme::icon(Icon::Warn, "w-3.5 h-3.5 text-[#FFC46B]"))
				.child(Text("Permission").class("text-xs font-semibold text-[#FFC46B]"))
		} else {
			kit::status(running, status)
		})
		.children(
			(!needs_permission).then(|| theme::icon(Icon::Forward, "w-3.5 h-3.5 text-[#9A93D0]")),
		);

	tile = tile.child(head).child(
		Text(detail)
			.class(if needs_permission {
				"text-xs leading-4 text-[#E4D7C5]"
			} else {
				META
			})
			.test_id(format!("source-{}", source.name)),
	);
	if let Some(pane) = source.settings {
		tile = tile.child(
			View().class("flex-row pt-0.5").child(
				Button("Open Settings")
					.class(PERMISSION_ACTION)
					.test_id(format!("settings-{}", source.name))
					.on_press(move || state.send(Command::OpenSettings { pane })),
			),
		);
	}
	tile
}

fn sources(state: &State, sources: &[SourceRow], paused: bool) -> Element {
	let active = sources.iter().filter(|s| s.running && !paused).count();
	let blocked = sources.iter().filter(|s| s.settings.is_some()).count();
	let summary = match (sources.is_empty(), paused, blocked) {
		(true, ..) => None,
		(_, true, _) => Some(Text("All paused").class("text-xs font-medium text-[#FFC46B]")),
		(_, _, 1) => {
			Some(
				Text(format!("{active} on · 1 needs permission"))
					.class("text-xs font-medium text-[#FFC46B]"),
			)
		}
		(_, _, blocked) if blocked > 1 => {
			Some(
				Text(format!("{active} on · {blocked} need permission"))
					.class("text-xs font-medium text-[#FFC46B]"),
			)
		}
		_ => Some(Text(format!("{active} of {} on", sources.len())).class(META)),
	};

	let rows = sources.chunks(2).map(|pair| {
		View()
			.class("flex-row flex-wrap gap-2.5")
			.children(pair.iter().map(|source| source_tile(state, source, paused)))
	});
	View()
		.class("gap-2")
		.child(kit::section(None, "What whelmo records", summary))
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
		return View()
			.class("flex-row flex-wrap items-center gap-3")
			.child(theme::icon(Icon::Clock, "w-5 h-5 text-[#FFC46B]"))
			.child(
				View()
					.class("flex-1 gap-0.5")
					.child(Text("Recording is paused").class(ROW_TITLE))
					.child(Text("Nothing is captured while paused.").class(MUTED)),
			)
			.child(resume_button(state, PRIMARY, format!("{prefix}resume")));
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
		.child(pause_actions(state, prefix, SECONDARY))
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::Mutex;

	use leptoskit::native::PathData;
	use leptoskit::prelude::Get;
	use leptoskit::prelude::Set;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;
	use quant_model::Command;
	use quant_model::Link;
	use quant_model::Moment;
	use quant_model::OwnerView;
	use quant_model::Settings;
	use quant_model::Snapshot;
	use quant_model::SourceRow;

	use super::CLIPS;
	use super::State;
	use super::Tab;
	use super::pause_row;
	use super::rewind_dial;
	use super::save_availability;
	use super::sweep;
	use crate::ui::Screen;

	fn harness(
		snapshot: Snapshot,
		width: f32,
		height: f32,
	) -> (WidgetTester, State, Arc<Mutex<Vec<Command>>>) {
		let sent = Arc::new(Mutex::new(Vec::new()));
		let log = Arc::clone(&sent);
		let state = State::new(Arc::new(move |c| log.lock().unwrap().push(c)));
		state.snapshot.set(snapshot);
		let view = state.clone();
		let tester = WidgetTester::new(move || Screen(view.clone()), width, height).unwrap();
		(tester, state, sent)
	}

	/// One source row with nothing else to say.
	fn source(name: &str, running: bool) -> SourceRow {
		SourceRow {
			name: name.into(),
			running,
			detail: None,
			settings: None,
		}
	}

	/// The smallest ready snapshot that still shows every Now concern: a live
	/// Rewind buffer, a source waiting on permission, and one kept clip.
	fn ready() -> Snapshot {
		Snapshot {
			link: Link::Ready,
			sources: vec![
				source("rewind", true),
				SourceRow {
					settings: Some(Settings::ScreenRecording),
					..source("screen", false)
				},
			],
			moments: vec![Moment {
				id: "m0".into(),
				title: "Design review".into(),
				when: "Today, 11:30".into(),
				duration: "15 min".into(),
				snippet: None,
				playable: true,
			}],
			..Snapshot::default()
		}
	}

	/// A ready snapshot with the vault open, so capture controls act instead
	/// of opening the unlock prompt.
	fn unlocked() -> Snapshot {
		Snapshot {
			owner: Some(OwnerView {
				until: "15:42".into(),
				pending: Vec::new(),
				grants: Vec::new(),
				audit: Vec::new(),
				chain_ok: None,
				devices: Vec::new(),
				passphrase_session: false,
				questions: Vec::new(),
			}),
			..ready()
		}
	}

	fn assert_keys_disabled(tester: &WidgetTester, context: &str) {
		for (minutes, ..) in CLIPS {
			let key = tester.get_by_test_id(&format!("save-{minutes}")).unwrap();
			assert_eq!(key.props.enabled, Some(false), "{context} save-{minutes}");
		}
	}

	#[test]
	fn save_availability_needs_a_ready_link_and_a_running_rewind() {
		let live = [source("rewind", true)];
		let stopped = [SourceRow {
			detail: Some("Microphone access is off.".into()),
			..source("rewind", false)
		}];
		let silent = [source("rewind", false)];
		let missing = [source("apps", true)];
		let unreachable = Link::Unreachable {
			reason: "daemon stopped".into(),
		};
		let reason = |link: &Link, sources: &[SourceRow], paused: bool| {
			save_availability(link, sources, paused).unwrap_err()
		};
		assert_eq!(
			reason(&unreachable, &live, false),
			"whelmo isn't connected right now."
		);
		assert_eq!(
			reason(&Link::Ready, &live, true),
			"Capture is paused. Resume to keep recording."
		);
		assert_eq!(
			reason(&Link::Ready, &stopped, false),
			"Microphone access is off."
		);
		assert_eq!(
			reason(&Link::Ready, &silent, false),
			"Rewind is off. Turn it on in Capture."
		);
		assert!(save_availability(&Link::Ready, &live, false).is_ok());
		// Not reported yet: saving stays possible so the daemon decides.
		assert!(save_availability(&Link::Ready, &missing, false).is_ok());
	}

	#[test]
	fn dials_parse_for_every_clip_duration_and_sweep_the_right_sector() {
		assert_eq!(CLIPS.map(|(minutes, ..)| minutes), [1, 5, 15, 60]);
		for (minutes, ..) in CLIPS {
			let _ = rewind_dial(minutes, true, "w-9 h-9");
			let _ = rewind_dial(minutes, false, "w-9 h-9");
			if minutes < 60 {
				let (arc, wedge, x, y) = sweep(minutes);
				assert!(PathData::parse(&arc).is_ok(), "arc for {minutes}m");
				assert!(PathData::parse(&wedge).is_ok(), "wedge for {minutes}m");
				assert!(x.is_finite() && y.is_finite(), "end for {minutes}m");
			}
		}
		// 15 minutes is a quarter turn counter-clockwise: 9 o'clock.
		let (_, _, x, y) = sweep(15);
		assert!((x - 7.5).abs() < 0.01, "15 min x={x}");
		assert!((y - 24.0).abs() < 0.01, "15 min y={y}");
		// Each shorter sector stops before the next.
		assert!(sweep(1).2 > sweep(5).2);
		assert!(sweep(5).2 > sweep(15).2);
	}

	#[test]
	fn paused_or_off_disables_now_but_clips_saves_recorded_audio() {
		let mut paused = ready();
		paused.paused = true;
		let (mut tester, _, sent) = harness(paused, 900.0, 1200.0);
		assert_keys_disabled(&tester, "paused");
		tester
			.get_by_text("Capture is paused. Resume to keep recording.")
			.unwrap();
		tester.tap(&Finder::test_id("tab-Clips")).unwrap();
		tester
			.get_by_text("Only audio already recorded can be saved.")
			.unwrap();
		for (minutes, ..) in CLIPS {
			let key = tester.get_by_test_id(&format!("save-{minutes}")).unwrap();
			assert_eq!(key.props.enabled, Some(true), "clips paused save-{minutes}");
			tester
				.tap(&Finder::test_id(format!("save-{minutes}")))
				.unwrap();
		}
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[
				Command::Save { minutes: 1 },
				Command::Save { minutes: 5 },
				Command::Save { minutes: 15 },
				Command::Save { minutes: 60 },
			]
		);

		let mut off = ready();
		off.sources[0].running = false;
		off.sources[0].detail = Some("Rewind is paused in Capture.".into());
		let (mut tester, _, sent) = harness(off, 900.0, 1200.0);
		tester.get_by_test_id("save-blocked").unwrap();
		tester.get_by_text("Rewind is inactive").unwrap();
		assert_keys_disabled(&tester, "off");
		tester.tap(&Finder::test_id("tab-Clips")).unwrap();
		tester
			.get_by_text("Only audio already recorded can be saved.")
			.unwrap();
		tester.tap(&Finder::test_id("save-5")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Save { minutes: 5 }]
		);

		let mut unreachable = ready();
		unreachable.link = Link::Unreachable {
			reason: "daemon stopped".into(),
		};
		let (mut tester, _, sent) = harness(unreachable, 900.0, 1200.0);
		assert!(tester.query_by_test_id("save-5").unwrap().is_none());
		tester.tap(&Finder::test_id("tab-Clips")).unwrap();
		assert_keys_disabled(&tester, "clips unreachable");
		assert!(tester.tap(&Finder::test_id("save-5")).is_err());
		assert!(sent.lock().unwrap().is_empty());

		// Missing Rewind must not claim Live, but saving still reaches the
		// daemon so it can decide.
		let mut missing = ready();
		missing.sources.retain(|source| source.name != "rewind");
		let (mut tester, _, sent) = harness(missing, 900.0, 1200.0);
		tester.get_by_text("Waiting").unwrap();
		assert!(tester.query_by_text("Live").unwrap().is_none());
		let key = tester.get_by_test_id("save-5").unwrap();
		assert_eq!(key.props.enabled, Some(true));
		tester.tap(&Finder::test_id("save-5")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Save { minutes: 5 }]
		);
	}

	#[test]
	fn pause_resume_and_source_actions_send_commands() {
		let (mut tester, state, sent) = harness(unlocked(), 860.0, 900.0);
		for id in ["pause-15", "pause-60", "pause-off"] {
			tester.tap(&Finder::test_id(id)).unwrap();
		}
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[
				Command::Pause { minutes: Some(15) },
				Command::Pause { minutes: Some(60) },
				Command::Pause { minutes: None },
			]
		);

		// A permission opens its pane; any other source tile opens Capture.
		tester.get_by_text("Permission").unwrap();
		tester.tap(&Finder::test_id("settings-screen")).unwrap();
		assert_eq!(
			sent.lock().unwrap().last(),
			Some(&Command::OpenSettings {
				pane: Settings::ScreenRecording
			})
		);
		tester.tap(&Finder::test_id("source-open-rewind")).unwrap();
		assert_eq!(state.tab.get(), Tab::Capture);

		let mut paused = unlocked();
		paused.paused = true;
		let (mut tester, state, sent) = harness(paused, 860.0, 900.0);
		tester.tap(&Finder::test_id("resume")).unwrap();
		// Capture's pane needs an unlocked owner, so mount the shared pause row
		// it renders and prove the second tab's control sends the same command.
		let capture = state.clone();
		let mut tester =
			WidgetTester::new(move || pause_row(&capture, true, "capture-"), 860.0, 200.0).unwrap();
		tester.tap(&Finder::test_id("capture-resume")).unwrap();
		assert_eq!(
			sent.lock().unwrap().as_slice(),
			[Command::Resume, Command::Resume]
		);
	}

	#[test]
	fn a_locked_pause_or_resume_opens_unlock_and_sends_nothing() {
		let (mut tester, state, sent) = harness(ready(), 860.0, 900.0);
		for id in ["pause-15", "pause-60", "pause-off"] {
			tester.tap(&Finder::test_id(id)).unwrap();
			tester.get_by_text("whelmo is locked").unwrap();
			assert!(state.unlocking.get(), "{id} opens the unlock prompt");
			assert!(sent.lock().unwrap().is_empty(), "{id} sends nothing");
			// Cancelling the prompt must not leave a command waiting for a
			// later unlock.
			tester.tap(&Finder::test_id("unlock-cancel")).unwrap();
			assert!(!state.unlocking.get(), "{id} prompt cancels");
			assert!(
				tester.query_by_text("whelmo is locked").unwrap().is_none(),
				"{id} prompt closes"
			);
			assert!(
				sent.lock().unwrap().is_empty(),
				"{id} stays silent after cancel"
			);
		}

		let mut paused = ready();
		paused.paused = true;
		let (mut tester, state, sent) = harness(paused, 860.0, 900.0);
		tester.tap(&Finder::test_id("resume")).unwrap();
		tester.get_by_text("whelmo is locked").unwrap();
		assert!(state.unlocking.get(), "resume opens the unlock prompt");
		assert!(sent.lock().unwrap().is_empty(), "resume sends nothing");
		tester.tap(&Finder::test_id("unlock-cancel")).unwrap();
		assert!(!state.unlocking.get(), "resume prompt cancels");
		assert!(
			sent.lock().unwrap().is_empty(),
			"resume stays silent after cancel"
		);
	}

	#[test]
	fn now_fits_at_860_and_survives_620_and_420() {
		let (mut tester, ..) = harness(ready(), 860.0, 780.0);
		let card = tester.get_by_test_id("save-card").unwrap();
		let tile = tester.get_by_test_id("source-rewind").unwrap();
		let clip = tester.get_by_test_id("play-m0").unwrap();
		assert!(card.frame.y < tile.frame.y);
		assert!(tile.frame.y < clip.frame.y);
		assert!(
			clip.frame.y + clip.frame.height <= 780.0,
			"expected first clip above the fold at 860x780, got y={} h={}",
			clip.frame.y,
			clip.frame.height
		);

		for width in [620.0_f32, 420.0_f32] {
			tester.resize(width, 780.0).unwrap();
			for (minutes, ..) in CLIPS {
				let key = tester.get_by_test_id(&format!("save-{minutes}")).unwrap();
				assert!(key.frame.width > 0.0 && key.frame.height > 0.0);
				assert!(
					key.frame.x + key.frame.width <= width + 1.0,
					"save-{minutes} overflowed width {width}: {:?}",
					key.frame
				);
			}
			let pause = tester.get_by_test_id("pause-off").unwrap();
			assert!(
				pause.frame.x + pause.frame.width <= width + 1.0,
				"pause-off overflowed width {width}: {:?}",
				pause.frame
			);
		}
	}
}
