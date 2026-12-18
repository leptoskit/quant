//! "Better decisions, from your own life": the agent's suggestion, and
//! tomorrow, drawn by the same line in the same hand as the day before it
//! and changed by what the visitor shares.
//!
//! The suggestion follows the switches. There is one piece of advice for
//! each choice of streams, so every flip changes it: the stylesheet picks
//! the one whose streams are exactly those shared, so it works before
//! hydration, and the hydrator reads it out in a polite live region. With
//! nothing shared, the agent has nothing to go on and says so.
//!
//! Tomorrow is a strip of one day: morning at home, the office, a call, the
//! laptop, and night. Each stream changes one stretch of it, the way the
//! advice says: places add a walk at lunch, calls bring the late call
//! earlier, screen puts the laptop down at eleven, and sleep makes the
//! night longer and calmer. Each stretch is drawn both ways, and the line's
//! waypoints for each way hold only while its stream is, or is not, shared
//! (see [`When`]), so the stylesheet picks the drawing and the hydrator the
//! line. With nothing shared, tomorrow goes the way today went.

use leptoskit::native::Live;
use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Tone;
use leptoskit_skribble::colorway::Rgba;

use crate::components::cast;
use crate::components::drawing::Canvas;
use crate::components::drawing::scrawl;
use crate::components::landscape::Panel;
use crate::components::landscape::Prop;
use crate::components::landscape::Step;
use crate::components::landscape::at;
use crate::components::landscape::go;
use crate::components::landscape::marked;
use crate::components::landscape::turn;
use crate::spine;
use crate::spine::Mark;
use crate::spine::Way;
use crate::spine::When;
use crate::theme;

/// The advice, one for every choice of streams (by number: places, calls,
/// screen, sleep), the most streams first, and what the agent suggests from
/// them. The last needs nothing, so something always holds, and every flip
/// of a switch changes what it says. Each agrees with tomorrow as drawn for
/// the same streams.
pub const ADVICE: [(&[usize], &str); 16] = [
	(
		&[0, 1, 2, 3],
		"A walk, calls before four, screens off by 11.",
	),
	(
		&[0, 1, 3],
		"A walk and an earlier call win back your sleep.",
	),
	(
		&[1, 2, 3],
		"Late calls and screens cost you an hour of sleep.",
	),
	(&[0, 2, 3], "Walk more, screen less: you sleep deeper."),
	(&[0, 1, 2], "Your calls run shorter on days you walk."),
	(&[1, 3], "Late calls cost you 40 min of sleep."),
	(&[2, 3], "Screens after 11 cost you sleep."),
	(&[0, 3], "You sleep deeper on days you walk."),
	(&[1, 2], "Late calls keep you on screens past 11."),
	(&[0, 2], "A walk at lunch cuts your screen time."),
	(&[0, 1], "Your best calls come after a walk."),
	(&[3], "Lights out by 11 suits you."),
	(&[1], "Your calls run long after four."),
	(&[2], "Your screen stays on long past 11."),
	(&[0], "You walk least on office days."),
	(&[], "Nothing shared. Nothing seen."),
];

/// What the agent says: one piece of advice, in a speech bubble under it.
/// The strands it was given braid into the bubble from above, and the line
/// leaves from its side for tomorrow.
#[component]
pub fn Suggestion() -> Element {
	let advice = ADVICE
		.iter()
		.enumerate()
		.map(|(index, (_, said))| Text(*said).id(format!("say-{index}")))
		.collect::<Vec<_>>();

	View()
		.id("say-bubble")
		.data(
			"tail",
			spine::write_tails(
				&(0..4u8)
					.map(|stream| (stream, vec![Way::at(760, 0).by(0, -2)]))
					.collect::<Vec<_>>(),
			),
		)
		// The line comes down from the notebook and touches the bubble's
		// side, where the strands meet it, and leaves from there.
		.data(
			"spine",
			spine::write(&[
				Way::at(0, 150).by(-34, 0),
				Way::at(0, 600).by(-14, 0).mark(Mark::Arrive),
			]),
		)
		.data(
			"spine-narrow",
			spine::write(&[Way::at(0, 500).by(-26, 0).mark(Mark::Arrive)]),
		)
		.child(View().id("say").role(Role::Paragraph).children(advice))
		.child(Text("").id("say-live").aria_live(Live::Polite))
}

/// The section: the heading, written in tomorrow's open sky on wide
/// screens and above it on phones, then tomorrow.
#[component]
pub fn Payoff() -> Element {
	View()
		.id("payoff")
		.role(Role::Region)
		.aria_label("Better decisions, from your own life.")
		.child(
			View()
				.id("payoff-head")
				// On wide screens the line runs down tomorrow's own edge.
				.data("spine", "")
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, 0), Way::at(0, 1000).by(-26, 0)]),
				)
				.child(Text("tomorrow, illustrated").id("payoff-note"))
				.child(Heading(2, "Better decisions, from your own life.").id("payoff-title")),
		)
		.child(Tomorrow())
}

/// Tomorrow's strip: as wide as the first day's landscape on wide screens,
/// three rows down a phone.
const PANEL: Panel = Panel {
	desk: (1200.0, 360.0),
	phone: (390.0, 600.0),
};

/// The violet the line takes at night, light enough for the dark sky.
const NIGHT_VIOLET: Tone = Tone::fixed(Rgba::new(0xa7, 0x9e, 0xff, 0xff));

/// One stretch of tomorrow's route on one layout: the way it goes as today,
/// and, for a stretch a stream changes, the way it goes once it is shared.
/// Neighbouring stretches share their end points.
struct Stretch {
	plain: Vec<Step>,
	better: Vec<Step>,
}

/// A stretch the same whatever is shared.
fn same(steps: Vec<Step>) -> Stretch {
	Stretch {
		plain: steps,
		better: Vec::new(),
	}
}

/// A stretch a stream changes, from `plain` to `better`.
fn changes(plain: Vec<Step>, better: Vec<Step>) -> Stretch {
	Stretch { plain, better }
}

/// The waypoints of the whole route on a panel `size`: each shared end
/// point once and always, and each changed stretch's own points twice,
/// held while its stream is not shared and while it is. A stretch the
/// stream changes is, by number, the stream.
fn route(size: (f64, f64), stretches: &[(Option<u8>, Stretch)]) -> String {
	let way = |step: &Step, when: When| {
		Way::on(size.0, size.1, step.x, step.y)
			.mark(step.mark)
			.when(when)
	};
	let mut ways = Vec::new();
	for (index, (stream, stretch)) in stretches.iter().enumerate() {
		let skip = usize::from(index > 0);
		match stream {
			None => {
				ways.extend(
					stretch
						.plain
						.iter()
						.skip(skip)
						.map(|s| way(s, When::Always)),
				)
			}
			Some(stream) => {
				let inner = |steps: &[Step]| steps.len().saturating_sub(1);
				for (steps, when) in [
					(&stretch.plain, When::Unshared(*stream)),
					(&stretch.better, When::Shared(*stream)),
				] {
					ways.extend(steps[1..inner(steps)].iter().map(|s| way(s, when)));
				}
				if let Some(last) = stretch.plain.last() {
					ways.push(way(last, When::Always));
				}
			}
		}
	}
	spine::write(&ways)
}

/// The sound of a call along `base` from `from` to `to`, loudest in the
/// middle, `peak` high.
fn voice(from: f64, to: f64, base: f64, peak: f64) -> Vec<Step> {
	let rhythm = [1.0, 0.55, 0.85, 0.4, 0.95, 0.7, 0.5, 0.9];
	// A call is a few hundred units long at most.
	#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
	let count = 2 * (((to - from).abs() / 14.0).ceil() as usize).max(2);
	(0..=count)
		.map(|step| {
			#[allow(clippy::cast_precision_loss)]
			let along = step as f64 / count as f64;
			let swell = (std::f64::consts::PI * along).sin().max(0.15);
			let sign = if step % 2 == 0 { -1.0 } else { 1.0 };
			turn(
				from + (to - from) * along,
				base + sign * peak * swell * rhythm[step % rhythm.len()],
			)
		})
		.collect()
}

/// Writing on a screen, quickly, along `y` from `from` to `to`.
fn writing(from: f64, to: f64, y: f64) -> Vec<Step> {
	let mut steps = Vec::new();
	let mut x = from;
	let mut up = false;
	let mut letters = 0;
	let ahead = to > from;
	while (ahead && x <= to) || (!ahead && x >= to) {
		steps.push(turn(x, if up { y - 9.0 } else { y + 2.0 }));
		up = !up;
		letters += 1;
		let gap = if letters % 7 == 0 { 14.0 } else { 6.0 };
		x += if ahead { gap } else { -gap };
	}
	steps
}

/// The route on wide screens: one row, morning to night, left to right.
fn desk() -> Vec<(Option<u8>, Stretch)> {
	let mut call_late = vec![go(440.0, 290.0), go(520.0, 291.0), go(566.0, 290.0)];
	call_late.extend(voice(576.0, 736.0, 290.0, 30.0));
	call_late.extend([go(748.0, 290.0), go(760.0, 290.0)]);
	let mut call_early = vec![go(440.0, 290.0), go(452.0, 290.0)];
	call_early.extend(voice(460.0, 540.0, 290.0, 20.0));
	call_early.extend([go(600.0, 291.0), go(680.0, 290.0), go(760.0, 290.0)]);
	let mut screen_late = vec![go(760.0, 290.0), go(776.0, 262.0), go(794.0, 232.0)];
	screen_late.extend(writing(802.0, 896.0, 224.0));
	screen_late.push(go(904.0, 236.0));
	screen_late.extend(writing(896.0, 808.0, 248.0));
	screen_late.extend([
		go(800.0, 274.0),
		go(850.0, 292.0),
		marked(930.0, 290.0, Mark::Night),
	]);
	vec![
		(
			None,
			same(vec![
				go(24.0, 0.0),
				go(24.0, 196.0),
				go(40.0, 258.0),
				go(84.0, 286.0),
				go(150.0, 290.0),
			]),
		),
		(
			Some(0),
			changes(
				vec![go(150.0, 290.0), go(300.0, 292.0), go(440.0, 290.0)],
				vec![
					go(150.0, 290.0),
					go(250.0, 292.0),
					go(300.0, 282.0),
					go(330.0, 238.0),
					go(356.0, 190.0),
					go(394.0, 174.0),
					go(430.0, 190.0),
					go(448.0, 236.0),
					go(440.0, 290.0),
				],
			),
		),
		(Some(1), changes(call_late, call_early)),
		(
			Some(2),
			changes(
				screen_late,
				vec![
					go(760.0, 290.0),
					go(845.0, 292.0),
					marked(930.0, 290.0, Mark::Night),
				],
			),
		),
		(
			Some(3),
			changes(
				vec![
					marked(930.0, 290.0, Mark::Night),
					go(990.0, 288.0),
					go(1010.0, 292.0),
					turn(1024.0, 306.0),
					turn(1038.0, 318.0),
					turn(1050.0, 300.0),
					turn(1060.0, 246.0),
					turn(1068.0, 304.0),
					turn(1082.0, 320.0),
					turn(1098.0, 306.0),
					turn(1112.0, 318.0),
					go(1130.0, 300.0),
					go(1150.0, 290.0),
					marked(1170.0, 282.0, Mark::Wake),
				],
				vec![
					marked(930.0, 290.0, Mark::Night),
					go(950.0, 306.0),
					go(985.0, 328.0),
					go(1030.0, 338.0),
					go(1075.0, 332.0),
					go(1115.0, 338.0),
					go(1146.0, 320.0),
					marked(1170.0, 282.0, Mark::Wake),
				],
			),
		),
		(
			None,
			same(vec![
				marked(1170.0, 282.0, Mark::Wake),
				go(1184.0, 318.0),
				go(1186.0, 360.0),
			]),
		),
	]
}

/// The route on phones: along the top row, back along the middle, and out
/// along the bottom into the night, then home along the foot.
fn phone() -> Vec<(Option<u8>, Stretch)> {
	let mut call_late = vec![go(330.0, 286.0), go(250.0, 287.0), go(176.0, 286.0)];
	call_late.extend(voice(166.0, 56.0, 286.0, 22.0));
	call_late.push(go(44.0, 286.0));
	let mut call_early = vec![go(330.0, 286.0)];
	call_early.extend(voice(318.0, 248.0, 286.0, 16.0));
	call_early.extend([go(190.0, 287.0), go(110.0, 286.0), go(44.0, 286.0)]);
	let mut screen_late = vec![go(56.0, 420.0), go(66.0, 396.0)];
	screen_late.extend(writing(76.0, 176.0, 380.0));
	screen_late.extend([go(186.0, 400.0), marked(196.0, 420.0, Mark::Night)]);
	vec![
		(
			None,
			same(vec![
				go(14.0, 0.0),
				go(14.0, 104.0),
				go(26.0, 146.0),
				go(60.0, 168.0),
				go(108.0, 172.0),
			]),
		),
		(
			Some(0),
			changes(
				vec![go(108.0, 172.0), go(240.0, 174.0), go(366.0, 172.0)],
				vec![
					go(108.0, 172.0),
					go(176.0, 174.0),
					go(214.0, 162.0),
					go(236.0, 120.0),
					go(264.0, 84.0),
					go(302.0, 72.0),
					go(340.0, 86.0),
					go(362.0, 126.0),
					go(366.0, 172.0),
				],
			),
		),
		(
			None,
			same(vec![
				go(366.0, 172.0),
				go(380.0, 204.0),
				go(378.0, 252.0),
				go(352.0, 282.0),
				go(330.0, 286.0),
			]),
		),
		(Some(1), changes(call_late, call_early)),
		(
			None,
			same(vec![
				go(44.0, 286.0),
				go(18.0, 312.0),
				go(16.0, 362.0),
				go(30.0, 400.0),
				go(56.0, 420.0),
			]),
		),
		(
			Some(2),
			changes(
				screen_late,
				vec![
					go(56.0, 420.0),
					go(126.0, 424.0),
					marked(196.0, 420.0, Mark::Night),
				],
			),
		),
		(
			Some(3),
			changes(
				vec![
					marked(196.0, 420.0, Mark::Night),
					go(232.0, 418.0),
					go(244.0, 424.0),
					turn(254.0, 436.0),
					turn(264.0, 448.0),
					turn(274.0, 432.0),
					turn(282.0, 390.0),
					turn(290.0, 438.0),
					turn(302.0, 450.0),
					turn(314.0, 438.0),
					go(330.0, 428.0),
					go(350.0, 418.0),
					marked(372.0, 410.0, Mark::Wake),
				],
				vec![
					marked(196.0, 420.0, Mark::Night),
					go(212.0, 436.0),
					go(238.0, 456.0),
					go(270.0, 466.0),
					go(304.0, 460.0),
					go(336.0, 466.0),
					go(358.0, 446.0),
					marked(372.0, 410.0, Mark::Wake),
				],
			),
		),
		(
			None,
			same(vec![
				marked(372.0, 410.0, Mark::Wake),
				go(384.0, 452.0),
				go(378.0, 520.0),
				go(348.0, 552.0),
				go(300.0, 560.0),
				go(60.0, 564.0),
				go(22.0, 578.0),
				go(14.0, 600.0),
			]),
		),
	]
}

// ------------------------------------------------------------------ props

/// A prop drawn as `layers` of (tone, solid, shapes) on one sheet.
fn art(w: f64, h: f64, seed: i64, layers: Vec<(Tone, bool, Vec<Shape>)>) -> Prop {
	#[allow(clippy::cast_possible_truncation)]
	let canvas = Canvas::new(w as f32, h as f32);
	let layers = layers
		.into_iter()
		.zip(0..)
		.map(|((tone, solid, shapes), n)| {
			if solid {
				canvas.solid(seed + n, tone, shapes)
			} else {
				canvas.ink(seed + n, tone, shapes)
			}
		})
		.collect();
	Prop::new(w, h, layers)
}

/// The page's paper, for fills that should read as the page.
fn paper() -> Tone {
	theme::ink().skribble.paper()
}

/// Home, as the day before had it: a roof, a chimney, a door, two windows.
fn house() -> Prop {
	let ink = theme::ink();
	art(
		200.0,
		200.0,
		700,
		vec![
			(
				paper(),
				true,
				vec![Shape::rectangle(30.0, 92.0, 140.0, 108.0)],
			),
			(
				ink.wash,
				true,
				vec![Shape::polygon([(14.0, 98.0), (100.0, 24.0), (186.0, 98.0)])],
			),
			(
				ink.skribble.ink(),
				false,
				vec![
					Shape::rectangle(30.0, 92.0, 140.0, 108.0),
					Shape::linear_path([(10.0, 100.0), (100.0, 22.0), (190.0, 100.0)]),
					Shape::linear_path([
						(132.0, 58.0),
						(132.0, 30.0),
						(154.0, 30.0),
						(154.0, 78.0),
					]),
					Shape::rectangle(84.0, 140.0, 32.0, 60.0),
					Shape::rectangle(44.0, 114.0, 28.0, 24.0),
					Shape::rectangle(128.0, 114.0, 28.0, 24.0),
				],
			),
		],
	)
}

/// A sun on the horizon, in the highlighter's yellow.
fn sun(seed: i64) -> Prop {
	let ink = theme::ink();
	art(
		240.0,
		120.0,
		seed,
		vec![
			(
				ink.skribble.marker(),
				true,
				vec![Shape::arc(
					120.0,
					120.0,
					120.0,
					120.0,
					std::f64::consts::PI,
					std::f64::consts::TAU,
				)],
			),
			(
				ink.skribble.marker(),
				false,
				vec![
					Shape::line((120.0, 40.0), (120.0, 14.0)),
					Shape::line((60.0, 66.0), (40.0, 46.0)),
					Shape::line((180.0, 66.0), (200.0, 46.0)),
					Shape::line((30.0, 112.0), (6.0, 108.0)),
					Shape::line((210.0, 112.0), (234.0, 108.0)),
				],
			),
		],
	)
}

/// The office: tall, with rows of windows.
fn office() -> Prop {
	let ink = theme::ink();
	let mut outline = vec![
		Shape::rectangle(14.0, 32.0, 132.0, 268.0),
		Shape::rectangle(52.0, 10.0, 56.0, 22.0),
		Shape::rectangle(64.0, 256.0, 32.0, 44.0),
	];
	let mut lit = Vec::new();
	for (row, y) in [56.0, 104.0, 152.0, 200.0].into_iter().enumerate() {
		for (column, x) in [32.0, 68.0, 104.0].into_iter().enumerate() {
			let pane = Shape::rectangle(x, y, 22.0, 28.0);
			if (row + column) % 3 == 0 {
				lit.push(pane);
			} else {
				outline.push(pane);
			}
		}
	}
	art(
		160.0,
		300.0,
		710,
		vec![
			(
				paper(),
				true,
				vec![Shape::rectangle(14.0, 32.0, 132.0, 268.0)],
			),
			(ink.violet, true, lit.clone()),
			(ink.skribble.ink(), false, outline),
			(ink.skribble.ink(), false, lit),
		],
	)
}

/// The park the walk goes round: two trees and a bench.
fn park() -> Prop {
	let ink = theme::ink();
	art(
		260.0,
		200.0,
		720,
		vec![
			(
				ink.wash,
				true,
				vec![
					Shape::circle(70.0, 92.0, 104.0),
					Shape::circle(184.0, 118.0, 76.0),
				],
			),
			(
				ink.skribble.ink(),
				false,
				vec![
					Shape::line((70.0, 198.0), (70.0, 140.0)),
					Shape::line((184.0, 198.0), (184.0, 154.0)),
					Shape::circle(70.0, 92.0, 104.0),
					Shape::circle(184.0, 118.0, 76.0),
					Shape::line((104.0, 170.0), (152.0, 170.0)),
					Shape::line((110.0, 170.0), (110.0, 196.0)),
					Shape::line((146.0, 170.0), (146.0, 196.0)),
				],
			),
		],
	)
}

/// Footsteps, walking right.
fn footsteps() -> Prop {
	let ink = theme::ink();
	let steps = (0..4)
		.map(|n| {
			let x = 10.0 + 30.0 * f64::from(n);
			let y = if n % 2 == 0 { 30.0 } else { 14.0 };
			Shape::ellipse(x, y, 14.0, 9.0)
		})
		.collect();
	art(120.0, 44.0, 730, vec![(ink.coral, true, steps)])
}

/// A speech bubble with scribbled words, its tail at `tail`.
fn bubble(tail: [(f64, f64); 3], tone: Tone, seed: i64) -> Prop {
	let (w, h) = (240.0, 150.0);
	let mut words = scrawl(28.0, 24.0, w - 56.0, h - 70.0, 2);
	words.truncate(2);
	art(
		w,
		h,
		seed,
		vec![
			(
				paper(),
				true,
				vec![Shape::rounded_rectangle(8.0, 8.0, w - 16.0, h - 48.0, 22.0)],
			),
			(
				tone,
				false,
				vec![
					Shape::rounded_rectangle(8.0, 8.0, w - 16.0, h - 48.0, 22.0),
					Shape::linear_path(tail),
				],
			),
			(tone, false, words),
		],
	)
}

/// The laptop, open and lit late.
fn laptop_open() -> Prop {
	let ink = theme::ink();
	art(
		480.0,
		280.0,
		740,
		vec![
			(
				paper(),
				true,
				vec![Shape::rounded_rectangle(40.0, 6.0, 400.0, 236.0, 10.0)],
			),
			(
				ink.skribble.ink(),
				false,
				vec![
					Shape::rounded_rectangle(40.0, 6.0, 400.0, 236.0, 10.0),
					Shape::polygon([(14.0, 244.0), (466.0, 244.0), (478.0, 272.0), (2.0, 272.0)]),
				],
			),
			(
				ink.coral,
				true,
				vec![
					Shape::circle(70.0, 26.0, 12.0),
					Shape::circle(92.0, 26.0, 12.0),
				],
			),
		],
	)
}

/// The laptop, shut for the night.
fn laptop_shut() -> Prop {
	let ink = theme::ink();
	art(
		480.0,
		80.0,
		750,
		vec![
			(
				paper(),
				true,
				vec![Shape::rounded_rectangle(30.0, 24.0, 420.0, 22.0, 8.0)],
			),
			(
				ink.skribble.ink(),
				false,
				vec![
					Shape::rounded_rectangle(30.0, 24.0, 420.0, 22.0, 8.0),
					Shape::polygon([(14.0, 46.0), (466.0, 46.0), (478.0, 74.0), (2.0, 74.0)]),
				],
			),
		],
	)
}

/// A clock at eleven.
fn clock() -> Prop {
	let ink = theme::ink();
	art(
		80.0,
		80.0,
		760,
		vec![
			(paper(), true, vec![Shape::circle(40.0, 40.0, 68.0)]),
			(
				ink.skribble.ink(),
				false,
				vec![
					Shape::circle(40.0, 40.0, 68.0),
					Shape::line((40.0, 40.0), (31.0, 24.0)),
					Shape::line((40.0, 40.0), (40.0, 14.0)),
					Shape::line((40.0, 9.0), (40.0, 13.0)),
					Shape::line((71.0, 40.0), (67.0, 40.0)),
					Shape::line((40.0, 71.0), (40.0, 67.0)),
					Shape::line((9.0, 40.0), (13.0, 40.0)),
				],
			),
			(ink.coral, true, vec![Shape::circle(40.0, 40.0, 7.0)]),
		],
	)
}

/// A crescent moon around (`x`, `y`), `radius` across, lit on the left.
fn crescent(x: f64, y: f64, radius: f64) -> Shape {
	let steps = 18;
	let mut outline = Vec::new();
	for step in 0..=steps {
		let turn = 0.35 + 2.3 * f64::from(step) / f64::from(steps);
		let angle = std::f64::consts::FRAC_PI_2 + turn;
		outline.push((x + radius * angle.cos(), y - radius * angle.sin()));
	}
	for step in (0..=steps).rev() {
		let turn = 0.35 + 2.3 * f64::from(step) / f64::from(steps);
		let angle = std::f64::consts::FRAC_PI_2 + turn;
		outline.push((
			x + radius * 0.45 + radius * 0.8 * angle.cos(),
			y - radius * 0.1 - radius * 0.8 * angle.sin(),
		));
	}
	Shape::polygon(outline)
}

/// The moon.
fn moon() -> Prop {
	art(
		140.0,
		140.0,
		770,
		vec![(
			theme::ink().skribble.marker(),
			true,
			vec![crescent(70.0, 70.0, 56.0)],
		)],
	)
}

/// Stars: small crosses at `points` on a sheet `w` by `h`.
fn stars(w: f64, h: f64, points: &[(f64, f64)], seed: i64) -> Prop {
	let shapes = points
		.iter()
		.flat_map(|&(x, y)| {
			[
				Shape::line((x - 5.0, y), (x + 5.0, y)),
				Shape::line((x, y - 5.0), (x, y + 5.0)),
			]
		})
		.collect();
	art(w, h, seed, vec![(cast::white(), false, shapes)])
}

/// Sleep, drawn as three Zs, each smaller and higher.
fn sleeping() -> Prop {
	let z = |x: f64, y: f64, s: f64| {
		Shape::linear_path([(x, y), (x + s, y), (x, y + s), (x + s, y + s)])
	};
	art(
		90.0,
		70.0,
		780,
		vec![(
			cast::white(),
			false,
			vec![z(6.0, 42.0, 22.0), z(40.0, 22.0, 16.0), z(66.0, 6.0, 11.0)],
		)],
	)
}

/// A jolt, where a restless night wakes.
fn jolt() -> Prop {
	art(
		60.0,
		40.0,
		790,
		vec![(
			theme::ink().coral,
			false,
			vec![
				Shape::line((30.0, 22.0), (30.0, 4.0)),
				Shape::line((18.0, 26.0), (6.0, 14.0)),
				Shape::line((42.0, 26.0), (54.0, 14.0)),
			],
		)],
	)
}

/// What the agent sends into tomorrow when a stream is shared: a spark in
/// the highlighter's yellow.
pub fn spark(index: usize) -> Element {
	let ink = theme::ink();
	let canvas = Canvas::new(40.0, 40.0);
	let star = vec![Shape::polygon([
		(20.0, 1.0),
		(25.0, 15.0),
		(39.0, 20.0),
		(25.0, 25.0),
		(20.0, 39.0),
		(15.0, 25.0),
		(1.0, 20.0),
		(15.0, 15.0),
	])];
	View()
		.id(format!("share-{index}-spark"))
		.aria_hidden(true)
		.child(canvas.solid(800, ink.skribble.marker(), star.clone()))
		.child(canvas.ink(801, ink.skribble.ink(), star))
}

// ------------------------------------------------------------------ tomorrow

/// A box on the panel on each layout, `(x, y, w, h)` in its units, as
/// percentage classes.
fn area(desk: (f64, f64, f64, f64), phone: (f64, f64, f64, f64)) -> String {
	let pct = |value: f64| (value * 10000.0).round() / 100.0;
	let place = |prefix: &str, (pw, ph): (f64, f64), (x, y, w, h): (f64, f64, f64, f64)| {
		format!(
			"{prefix}left-[{}%] {prefix}top-[{}%] {prefix}w-[{}%] {prefix}h-[{}%]",
			pct(x / pw),
			pct(y / ph),
			pct(w / pw),
			pct(h / ph)
		)
	};
	format!(
		"absolute {} {}",
		place("", PANEL.desk, desk),
		place("max-[900px]:", PANEL.phone, phone)
	)
}

/// Tomorrow: the strip, its sky, and every stretch drawn both ways.
#[component]
fn Tomorrow() -> Element {
	let ink = theme::ink();
	let (desk, phone) = (desk(), phone());

	// The sky: morning's glow round home, dusk where the late call falls,
	// and the night.
	let sky = vec![
		View().id("tomorrow-dawn").class(area(
			(-40.0, 120.0, 300.0, 240.0),
			(-40.0, 40.0, 220.0, 200.0),
		)),
		View().id("tomorrow-dusk").class(area(
			(520.0, 120.0, 300.0, 240.0),
			(0.0, 190.0, 260.0, 170.0),
		)),
		View().id("tomorrow-night").class(area(
			(860.0, -30.0, 400.0, 420.0),
			(170.0, 320.0, 260.0, 280.0),
		)),
	];

	// Scenery tomorrow keeps, whatever is shared: it waits in pencil and
	// inks in as the dot passes, like the day before.
	let scenery = vec![
		PANEL.pencil(
			sun(705),
			Some(at(0.0, 196.0, 0.42)),
			Some(at(4.0, 64.0, 0.26)),
			(500, 1000),
		),
		PANEL.pencil(
			house(),
			Some(at(52.0, 164.0, 0.62)),
			Some(at(28.0, 92.0, 0.38)),
			(500, 1000),
		),
		PANEL.pencil(
			office(),
			Some(at(196.0, 150.0, 0.42)),
			Some(at(122.0, 96.0, 0.24)),
			(500, 1000),
		),
		PANEL
			.prop(
				moon(),
				Some(at(1050.0, 26.0, 0.5)),
				Some(at(300.0, 336.0, 0.36)),
			)
			.data("sky", ""),
		PANEL
			.prop(
				stars(
					1200.0,
					360.0,
					&[
						(940.0, 60.0),
						(1000.0, 140.0),
						(1150.0, 40.0),
						(1160.0, 170.0),
					],
					791,
				),
				Some(at(0.0, 0.0, 1.0)),
				None,
			)
			.data("sky", ""),
		PANEL
			.prop(
				stars(
					390.0,
					600.0,
					&[(220.0, 360.0), (370.0, 350.0), (250.0, 520.0)],
					792,
				),
				None,
				Some(at(0.0, 0.0, 1.0)),
			)
			.data("sky", ""),
		PANEL.pop(
			sun(708),
			Some(at(1086.0, 318.0, 0.3)),
			Some(at(306.0, 526.0, 0.2)),
			(500, 1000),
		),
	];

	// Each stream's stretch, both ways: as today (`was`), and changed
	// (`will`). The changes are inked from the start, so a flip shows.
	let violet = ink.violet;
	let tone = |stream: usize| if stream == 3 { NIGHT_VIOLET } else { violet };
	let mut ways = Vec::new();
	for stream in 0..4u8 {
		let index = usize::from(stream);
		let find = |route: &[(Option<u8>, Stretch)]| {
			route
				.iter()
				.find(|(s, _)| *s == Some(stream))
				.map(|(_, stretch)| (stretch.plain.clone(), stretch.better.clone()))
				.unwrap_or_default()
		};
		let ((desk_was, desk_will), (phone_was, phone_will)) = (find(&desk), find(&phone));
		let seed = 820 + 8 * i64::from(stream);
		let (was_props, will_props) = changed(index);
		ways.push(
			View()
				.data("was", index.to_string())
				.child(PANEL.stretch(seed, &desk_was, false, tone(index)))
				.child(PANEL.stretch(seed + 1, &phone_was, true, tone(index)))
				.children(was_props),
		);
		ways.push(
			View()
				.data("will", index.to_string())
				.child(PANEL.stretch(seed + 2, &desk_will, false, tone(index)))
				.child(PANEL.stretch(seed + 3, &phone_will, true, tone(index)))
				.children(will_props),
		);
	}
	// The stretches every way shares.
	let fixed = |route: &[(Option<u8>, Stretch)], phone: bool, seed: i64| {
		route
			.iter()
			.filter(|(stream, _)| stream.is_none())
			.zip(0..)
			.map(|((_, stretch), n)| PANEL.stretch(seed + n, &stretch.plain, phone, violet))
			.collect::<Vec<_>>()
	};

	View().id("tomorrow").child(
		View()
			.id("tomorrow-sheet")
			.class(PANEL.class())
			.role(Role::Img)
			.aria_label(
				"Illustrated example: tomorrow, drawn like the day before, from home in the \
				 morning past the office, a call and the laptop into the night. What you share \
				 changes it: places add a walk at lunch, calls move the late call earlier, screen \
				 shuts the laptop at eleven, and sleep makes the night longer and calmer.",
			)
			.data("spine", route(PANEL.desk, &desk))
			.data("spine-narrow", route(PANEL.phone, &phone))
			.children(sky)
			.children(scenery)
			.children(fixed(&desk, false, 860))
			.children(fixed(&phone, true, 870))
			.children(ways),
	)
}

/// The scenery stream `index` changes: tomorrow as today, and changed.
fn changed(index: usize) -> (Vec<Element>, Vec<Element>) {
	let ink = theme::ink();
	match index {
		0 => {
			(
				Vec::new(),
				vec![
					PANEL.prop(
						park(),
						Some(at(318.0, 178.0, 0.5)),
						Some(at(232.0, 82.0, 0.44)),
					),
					PANEL.prop(
						footsteps(),
						Some(at(232.0, 300.0, 0.42)),
						Some(at(150.0, 180.0, 0.34)),
					),
				],
			)
		}
		1 => {
			(
				vec![PANEL.pencil(
					bubble(
						[(60.0, 102.0), (40.0, 146.0), (96.0, 102.0)],
						ink.skribble.ink(),
						810,
					),
					Some(at(606.0, 188.0, 0.44)),
					Some(at(58.0, 206.0, 0.38)),
					(500, 1000),
				)],
				vec![PANEL.prop(
					bubble(
						[(60.0, 102.0), (40.0, 146.0), (96.0, 102.0)],
						ink.violet,
						814,
					),
					Some(at(470.0, 196.0, 0.4)),
					Some(at(246.0, 212.0, 0.34)),
				)],
			)
		}
		2 => {
			(
				vec![PANEL.pencil(
					laptop_open(),
					Some(at(778.0, 192.0, 0.3)),
					Some(at(64.0, 346.0, 0.27)),
					(500, 450),
				)],
				vec![
					PANEL.prop(
						laptop_shut(),
						Some(at(778.0, 256.0, 0.3)),
						Some(at(64.0, 392.0, 0.27)),
					),
					PANEL.prop(
						clock(),
						Some(at(826.0, 186.0, 0.6)),
						Some(at(104.0, 338.0, 0.5)),
					),
				],
			)
		}
		_ => {
			(
				vec![PANEL.prop(
					jolt(),
					Some(at(1042.0, 214.0, 0.6)),
					Some(at(268.0, 364.0, 0.5)),
				)],
				vec![
					PANEL.prop(
						sleeping(),
						Some(at(1020.0, 230.0, 0.7)),
						Some(at(256.0, 380.0, 0.5)),
					),
					PANEL
						.prop(
							stars(
								1200.0,
								360.0,
								&[
									(900.0, 110.0),
									(980.0, 40.0),
									(1060.0, 170.0),
									(1120.0, 110.0),
								],
								793,
							),
							Some(at(0.0, 0.0, 1.0)),
							None,
						)
						.data("sky", ""),
					PANEL
						.prop(
							stars(
								390.0,
								600.0,
								&[(200.0, 400.0), (340.0, 420.0), (290.0, 340.0)],
								794,
							),
							None,
							Some(at(0.0, 0.0, 1.0)),
						)
						.data("sky", ""),
				],
			)
		}
	}
}
