//! "Better decisions, from your own life": the agent's suggestion, and
//! tomorrow, drawn by the same line in the same hand as the day before it
//! and changed by what the visitor shares.
//!
//! The suggestion follows the picked agent's switches. There is one piece
//! of advice for each choice of streams, so every flip changes it, and so
//! does picking an agent with other grants: the stylesheet picks the one
//! whose streams are exactly those the picked agent may read, so it works
//! before hydration, and the hydrator reads it out in a polite live region.
//! With nothing shared, the agent has nothing to go on and says so.
//!
//! Tomorrow is a strip of one day: morning at home, the office, a call, the
//! laptop, and a torn-out piece of night sky. It is finished from the
//! start: what goes as today went is drawn in plain ink, and each stream
//! changes one stretch of it, in colour under a stroke of the highlighter,
//! the way the advice says: places add a walk round a park, calls bring the
//! late call earlier, screen shuts the laptop at eleven, and sleep turns a
//! restless night calm. Each stretch is drawn both ways, and the line's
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

/// What the picked agent says: one piece of advice, in a speech bubble
/// beside it on wide screens and under the agents on phones, its tail
/// pointing at the agent speaking. On phones the line touches its side on
/// the way down to tomorrow; the agent's sparks leave from the agent.
#[component]
pub fn Suggestion() -> Element {
	let advice = ADVICE
		.iter()
		.enumerate()
		.map(|(index, (_, said))| Text(*said).id(format!("say-{index}")))
		.collect::<Vec<_>>();

	View()
		.id("say-bubble")
		.data("spine", "")
		.data(
			"spine-narrow",
			spine::write(&[Way::at(0, 500).by(-26, 0).mark(Mark::Arrive)]),
		)
		.child(View().id("say").role(Role::Paragraph).children(advice))
		.child(Text("").id("say-live").aria_live(Live::Polite))
}

/// The section: tomorrow, right under the suggestion, so a flip is seen
/// to change it; then what it comes to, in one line.
#[component]
pub fn Payoff() -> Element {
	View()
		.id("payoff")
		.role(Role::Region)
		.aria_label("Better decisions, from your own life.")
		.child(Tomorrow())
		.child(
			View()
				.id("payoff-head")
				// On wide screens the line runs on down the right-hand edge.
				.data("spine", "")
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, 0), Way::at(0, 1000).by(-26, 0)]),
				)
				.child(Heading(2, "Better decisions, from your own life.").id("payoff-title")),
		)
}

/// Tomorrow's strip: as wide as the first day's landscape on wide screens,
/// three rows down a phone.
const PANEL: Panel = Panel {
	desk: (1200.0, 300.0),
	phone: (390.0, 600.0),
};

/// The violet the line takes at night, light enough for the dark sky.
const NIGHT_VIOLET: Tone = Tone::fixed(Rgba::new(0xa7, 0x9e, 0xff, 0xff));

/// Tomorrow's night sky: the first night's blue on paper, and a lighter
/// indigo on charcoal, so it still reads as a piece of sky there.
const NIGHT: Tone = Tone {
	light: Rgba::new(0x15, 0x14, 0x3a, 0xff),
	dark: Rgba::new(0x2b, 0x28, 0x6e, 0xff),
};

/// The cloud over a restless night.
const CLOUD: Tone = Tone {
	light: Rgba::new(0x44, 0x41, 0x7a, 0xff),
	dark: Rgba::new(0x55, 0x51, 0x96, 0xff),
};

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
				);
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

/// A restless night's sleep along `base`: a jagged wave, `spikes` where it
/// wakes. Points are (x, dy) from the base.
fn restless(base: f64, points: &[(f64, f64)]) -> Vec<Step> {
	points.iter().map(|&(x, dy)| turn(x, base + dy)).collect()
}

/// The route on wide screens: one row, morning to night, left to right,
/// along the ground at 246.
fn desk() -> Vec<(Option<u8>, Stretch)> {
	let mut call_late = vec![go(520.0, 246.0), go(576.0, 247.0), go(624.0, 246.0)];
	call_late.extend(voice(636.0, 776.0, 246.0, 42.0));
	call_late.extend([go(788.0, 246.0), go(800.0, 246.0)]);
	let mut call_early = vec![go(520.0, 246.0), go(530.0, 246.0)];
	call_early.extend(voice(538.0, 626.0, 246.0, 28.0));
	call_early.extend([go(680.0, 247.0), go(740.0, 246.0), go(800.0, 246.0)]);
	let mut screen_late = vec![go(800.0, 246.0), go(812.0, 224.0), go(822.0, 194.0)];
	screen_late.extend(writing(828.0, 926.0, 186.0));
	screen_late.push(go(932.0, 198.0));
	screen_late.extend(writing(924.0, 832.0, 210.0));
	screen_late.extend([
		go(836.0, 228.0),
		go(874.0, 247.0),
		go(930.0, 248.0),
		marked(968.0, 246.0, Mark::Night),
	]);
	let mut sleep_restless = vec![
		marked(968.0, 246.0, Mark::Night),
		go(990.0, 244.0),
		go(1004.0, 248.0),
	];
	sleep_restless.extend(restless(
		246.0,
		&[
			(1016.0, 16.0),
			(1028.0, 26.0),
			(1040.0, 8.0),
			(1050.0, -58.0),
			(1060.0, 16.0),
			(1074.0, 30.0),
			(1088.0, 10.0),
			(1098.0, -34.0),
			(1108.0, 20.0),
			(1122.0, 28.0),
		],
	));
	sleep_restless.extend([
		go(1138.0, 254.0),
		go(1154.0, 246.0),
		marked(1172.0, 232.0, Mark::Wake),
	]);
	vec![
		(
			None,
			same(vec![
				go(24.0, 0.0),
				go(24.0, 120.0),
				go(34.0, 196.0),
				go(78.0, 238.0),
				go(150.0, 246.0),
			]),
		),
		(
			Some(0),
			changes(
				vec![go(150.0, 246.0), go(336.0, 248.0), go(520.0, 246.0)],
				vec![
					go(150.0, 246.0),
					go(296.0, 248.0),
					go(338.0, 234.0),
					go(356.0, 190.0),
					go(376.0, 136.0),
					go(410.0, 102.0),
					go(456.0, 98.0),
					go(494.0, 126.0),
					go(512.0, 180.0),
					go(510.0, 226.0),
					go(520.0, 246.0),
				],
			),
		),
		(Some(1), changes(call_late, call_early)),
		(
			Some(2),
			changes(
				screen_late,
				vec![
					go(800.0, 246.0),
					go(886.0, 248.0),
					marked(968.0, 246.0, Mark::Night),
				],
			),
		),
		(
			Some(3),
			changes(
				sleep_restless,
				vec![
					marked(968.0, 246.0, Mark::Night),
					go(986.0, 262.0),
					go(1016.0, 278.0),
					go(1056.0, 284.0),
					go(1098.0, 280.0),
					go(1134.0, 284.0),
					go(1160.0, 266.0),
					marked(1172.0, 232.0, Mark::Wake),
				],
			),
		),
		(
			None,
			same(vec![
				marked(1172.0, 232.0, Mark::Wake),
				go(1186.0, 262.0),
				go(1190.0, 300.0),
			]),
		),
	]
}

/// The route on phones: along the top row, back along the middle, and out
/// along the bottom into the night, then home along the foot.
fn phone() -> Vec<(Option<u8>, Stretch)> {
	let mut call_late = vec![go(330.0, 300.0), go(260.0, 301.0), go(190.0, 300.0)];
	call_late.extend(voice(178.0, 56.0, 300.0, 26.0));
	call_late.push(go(44.0, 300.0));
	let mut call_early = vec![go(330.0, 300.0)];
	call_early.extend(voice(318.0, 246.0, 300.0, 18.0));
	call_early.extend([go(190.0, 301.0), go(110.0, 300.0), go(44.0, 300.0)]);
	let mut screen_late = vec![go(56.0, 436.0), go(66.0, 412.0)];
	screen_late.extend(writing(76.0, 168.0, 390.0));
	screen_late.extend([go(178.0, 410.0), marked(198.0, 436.0, Mark::Night)]);
	let mut sleep_restless = vec![
		marked(198.0, 436.0, Mark::Night),
		go(222.0, 434.0),
		go(236.0, 440.0),
	];
	sleep_restless.extend(restless(
		436.0,
		&[
			(246.0, 14.0),
			(256.0, 24.0),
			(266.0, 8.0),
			(274.0, -40.0),
			(282.0, 16.0),
			(294.0, 26.0),
			(304.0, 8.0),
			(312.0, -24.0),
			(320.0, 18.0),
			(332.0, 24.0),
		],
	));
	sleep_restless.extend([
		go(346.0, 444.0),
		go(358.0, 436.0),
		marked(372.0, 426.0, Mark::Wake),
	]);
	vec![
		(
			None,
			same(vec![
				go(14.0, 0.0),
				go(14.0, 110.0),
				go(24.0, 152.0),
				go(56.0, 176.0),
				go(104.0, 182.0),
			]),
		),
		(
			Some(0),
			changes(
				vec![go(104.0, 182.0), go(236.0, 184.0), go(366.0, 182.0)],
				vec![
					go(104.0, 182.0),
					go(176.0, 184.0),
					go(212.0, 168.0),
					go(230.0, 126.0),
					go(258.0, 88.0),
					go(300.0, 76.0),
					go(340.0, 90.0),
					go(362.0, 132.0),
					go(366.0, 182.0),
				],
			),
		),
		(
			None,
			same(vec![
				go(366.0, 182.0),
				go(380.0, 214.0),
				go(378.0, 262.0),
				go(354.0, 294.0),
				go(330.0, 300.0),
			]),
		),
		(Some(1), changes(call_late, call_early)),
		(
			None,
			same(vec![
				go(44.0, 300.0),
				go(18.0, 326.0),
				go(16.0, 376.0),
				go(30.0, 414.0),
				go(56.0, 436.0),
			]),
		),
		(
			Some(2),
			changes(
				screen_late,
				vec![
					go(56.0, 436.0),
					go(126.0, 438.0),
					marked(198.0, 436.0, Mark::Night),
				],
			),
		),
		(
			Some(3),
			changes(
				sleep_restless,
				vec![
					marked(198.0, 436.0, Mark::Night),
					go(214.0, 452.0),
					go(240.0, 470.0),
					go(276.0, 478.0),
					go(312.0, 472.0),
					go(344.0, 478.0),
					go(364.0, 458.0),
					marked(372.0, 426.0, Mark::Wake),
				],
			),
		),
		(
			None,
			same(vec![
				marked(372.0, 426.0, Mark::Wake),
				go(384.0, 466.0),
				go(380.0, 522.0),
			]),
		),
		(
			None,
			same(vec![
				go(380.0, 522.0),
				go(358.0, 548.0),
				go(300.0, 556.0),
				go(60.0, 560.0),
				go(22.0, 574.0),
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

/// The plain ink tomorrow is drawn in where it goes as today went.
fn plain() -> Tone {
	theme::ink().skribble.ink()
}

/// Home: a roof, a chimney, a door, two windows, in plain ink.
fn house() -> Prop {
	art(
		200.0,
		200.0,
		700,
		vec![
			(
				paper(),
				true,
				vec![
					Shape::rectangle(30.0, 92.0, 140.0, 108.0),
					Shape::polygon([(14.0, 98.0), (100.0, 24.0), (186.0, 98.0)]),
				],
			),
			(
				plain(),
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

/// The office: tall, with rows of windows, in plain ink.
fn office() -> Prop {
	let mut outline = vec![
		Shape::rectangle(14.0, 32.0, 132.0, 268.0),
		Shape::rectangle(52.0, 10.0, 56.0, 22.0),
		Shape::rectangle(64.0, 256.0, 32.0, 44.0),
	];
	for y in [56.0, 104.0, 152.0, 200.0] {
		for x in [32.0, 68.0, 104.0] {
			outline.push(Shape::rectangle(x, y, 22.0, 28.0));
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
			(plain(), false, outline),
		],
	)
}

/// The park the walk goes round: two trees in leaf and a bench.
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
				ink.violet,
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

/// A bus, in plain ink: the usual way.
fn bus() -> Prop {
	art(
		160.0,
		80.0,
		734,
		vec![
			(
				paper(),
				true,
				vec![Shape::rounded_rectangle(6.0, 8.0, 148.0, 56.0, 10.0)],
			),
			(
				plain(),
				false,
				vec![
					Shape::rounded_rectangle(6.0, 8.0, 148.0, 56.0, 10.0),
					Shape::rectangle(18.0, 18.0, 26.0, 20.0),
					Shape::rectangle(52.0, 18.0, 26.0, 20.0),
					Shape::rectangle(86.0, 18.0, 26.0, 20.0),
					Shape::rectangle(124.0, 18.0, 20.0, 36.0),
					Shape::line((6.0, 46.0), (120.0, 46.0)),
				],
			),
			(
				plain(),
				true,
				vec![
					Shape::circle(40.0, 66.0, 20.0),
					Shape::circle(118.0, 66.0, 20.0),
				],
			),
		],
	)
}

/// A bus stop's sign on its pole, in plain ink.
fn bus_stop() -> Prop {
	art(
		40.0,
		120.0,
		736,
		vec![(
			plain(),
			false,
			vec![
				Shape::line((20.0, 30.0), (20.0, 118.0)),
				Shape::circle(20.0, 18.0, 30.0),
				Shape::line((12.0, 18.0), (28.0, 18.0)),
				Shape::line((12.0, 118.0), (28.0, 118.0)),
			],
		)],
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

/// A speech bubble with scribbled words, its tail at `tail`, in `tone`,
/// filled with `fill`.
fn bubble(tail: [(f64, f64); 3], tone: Tone, fill: Tone, seed: i64) -> Prop {
	let (w, h) = (240.0, 150.0);
	let mut words = scrawl(28.0, 24.0, w - 56.0, h - 70.0, 2);
	words.truncate(2);
	art(
		w,
		h,
		seed,
		vec![
			(
				fill,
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

/// The laptop, open late, in plain ink.
fn laptop_open() -> Prop {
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
				plain(),
				false,
				vec![
					Shape::rounded_rectangle(40.0, 6.0, 400.0, 236.0, 10.0),
					Shape::polygon([(14.0, 244.0), (466.0, 244.0), (478.0, 272.0), (2.0, 272.0)]),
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
				ink.wash,
				true,
				vec![Shape::rounded_rectangle(30.0, 24.0, 420.0, 22.0, 8.0)],
			),
			(
				ink.violet,
				false,
				vec![
					Shape::rounded_rectangle(30.0, 24.0, 420.0, 22.0, 8.0),
					Shape::polygon([(14.0, 46.0), (466.0, 46.0), (478.0, 74.0), (2.0, 74.0)]),
				],
			),
		],
	)
}

/// A clock at eleven, its face in the highlighter's yellow.
fn clock() -> Prop {
	let ink = theme::ink();
	art(
		80.0,
		80.0,
		760,
		vec![
			(
				ink.skribble.marker(),
				true,
				vec![Shape::circle(40.0, 40.0, 68.0)],
			),
			(
				cast::paper_black(),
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

/// A torn-out piece of night sky, `w` by `h`: ragged on every side, most
/// on the side the evening comes in from.
fn night_sky(w: f64, h: f64, seed: i64) -> Prop {
	let jag = [0.0, 7.0, 2.0, 9.0, 3.0, 8.0, 1.0, 6.0, 4.0];
	let mut rim = jag.iter().cycle();
	let mut next = || rim.next().copied().unwrap_or(0.0);
	let mut outline = Vec::new();
	let edge = |count: u32| (0..count).map(move |n| f64::from(n) / f64::from(count));
	for t in edge(14) {
		outline.push((3.0 + next(), h - 4.0 - (h - 8.0) * t));
	}
	for t in edge(10) {
		outline.push((6.0 + (w - 10.0) * t, 2.0 + next() * 0.45));
	}
	for t in edge(12) {
		outline.push((w - 2.0 - next() * 0.45, 4.0 + (h - 8.0) * t));
	}
	for t in edge(10) {
		outline.push((w - 4.0 - (w - 10.0) * t, h - 2.0 - next() * 0.45));
	}
	art(
		w,
		h,
		seed,
		vec![(NIGHT, true, vec![Shape::polygon(outline)])],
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

/// Bright stars: four-pointed glints in the highlighter's yellow at
/// `points` on a sheet `w` by `h`.
fn glints(w: f64, h: f64, points: &[(f64, f64)], seed: i64) -> Prop {
	let shapes = points
		.iter()
		.map(|&(x, y)| {
			Shape::polygon([
				(x, y - 9.0),
				(x + 2.5, y - 2.5),
				(x + 9.0, y),
				(x + 2.5, y + 2.5),
				(x, y + 9.0),
				(x - 2.5, y + 2.5),
				(x - 9.0, y),
				(x - 2.5, y - 2.5),
			])
		})
		.collect();
	art(
		w,
		h,
		seed,
		vec![(theme::ink().skribble.marker(), true, shapes)],
	)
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
fn jolt(seed: i64) -> Prop {
	art(
		60.0,
		40.0,
		seed,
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

/// A low cloud, drifting over a restless night's moon.
fn cloud() -> Prop {
	art(
		120.0,
		60.0,
		796,
		vec![(
			CLOUD,
			true,
			vec![
				Shape::circle(34.0, 36.0, 40.0),
				Shape::circle(62.0, 26.0, 44.0),
				Shape::circle(90.0, 36.0, 36.0),
				Shape::rounded_rectangle(14.0, 34.0, 96.0, 20.0, 10.0),
			],
		)],
	)
}

/// What the agent sends into tomorrow when a stream is shared: a spark in
/// the highlighter's yellow.
pub fn spark(index: usize) -> Element {
	let ink = theme::ink();
	let canvas = Canvas::new(64.0, 64.0);
	let star = vec![Shape::polygon([
		(32.0, 2.0),
		(40.0, 24.0),
		(62.0, 32.0),
		(40.0, 40.0),
		(32.0, 62.0),
		(24.0, 40.0),
		(2.0, 32.0),
		(24.0, 24.0),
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
fn area(desk: Area, phone: Area) -> String {
	let pct = |value: f64| (value * 10000.0).round() / 100.0;
	let place = |prefix: &str, (pw, ph): (f64, f64), (x, y, w, h): Area| {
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

/// A box on the panel, `(x, y, w, h)` in its units.
type Area = (f64, f64, f64, f64);

/// Where the highlighter marks a changed stretch, on each layout.
const MARKED: [(Area, Area); 3] = [
	((296.0, 230.0, 226.0, 32.0), (146.0, 170.0, 222.0, 26.0)),
	((518.0, 230.0, 124.0, 32.0), (238.0, 288.0, 92.0, 26.0)),
	((800.0, 230.0, 156.0, 32.0), (50.0, 424.0, 142.0, 26.0)),
];

/// Tomorrow: the strip, its night, and every stretch drawn both ways.
#[component]
fn Tomorrow() -> Element {
	let ink = theme::ink();
	let (desk, phone) = (desk(), phone());

	// What tomorrow keeps, whatever is shared: home, the office, and the
	// night with its moon. It is inked from the start, so the strip is
	// finished whenever it is in view; the line and the dot walk it.
	let scenery = vec![
		PANEL
			.prop(
				night_sky(240.0, 300.0, 790),
				Some(at(960.0, 0.0, 1.0)),
				None,
			)
			.data("sky", ""),
		PANEL
			.prop(
				night_sky(200.0, 184.0, 791),
				None,
				Some(at(190.0, 340.0, 1.0)),
			)
			.data("sky", ""),
		PANEL.prop(
			house(),
			Some(at(56.0, 88.0, 0.8)),
			Some(at(24.0, 82.0, 0.5)),
		),
		PANEL.prop(
			office(),
			Some(at(222.0, 36.0, 0.7)),
			Some(at(132.0, 60.0, 0.4)),
		),
		PANEL
			.prop(
				moon(),
				Some(at(1102.0, 22.0, 0.5)),
				Some(at(326.0, 350.0, 0.34)),
			)
			.data("sky", ""),
		PANEL
			.prop(
				stars(
					1200.0,
					300.0,
					&[(1000.0, 44.0), (1062.0, 118.0), (1180.0, 150.0)],
					792,
				),
				Some(at(0.0, 0.0, 1.0)),
				None,
			)
			.data("sky", ""),
		PANEL
			.prop(
				stars(390.0, 600.0, &[(222.0, 372.0), (290.0, 362.0)], 793),
				None,
				Some(at(0.0, 0.0, 1.0)),
			)
			.data("sky", ""),
		PANEL
			.prop(
				sun(708),
				Some(at(1130.0, 222.0, 0.26)),
				Some(at(300.0, 494.0, 0.22)),
			)
			.data("sky", ""),
	];

	// Each stream's stretch, both ways: as today (`was`), plain, and
	// changed (`will`), in colour, under a stroke of the highlighter.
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
		let night = index == 3;
		let (was_tone, will_tone) = if night {
			(cast::white(), NIGHT_VIOLET)
		} else {
			(plain(), ink.violet)
		};
		let (was_props, will_props) = changed(index);
		let marked = MARKED
			.get(index)
			.map(|&(desk, phone)| View().data("hi", "").class(area(desk, phone)));
		// The line runs over its props, so the late writing shows on the
		// open laptop's screen.
		ways.push(
			View()
				.data("was", index.to_string())
				.children(was_props)
				.child(PANEL.stretch(seed, &desk_was, false, was_tone))
				.child(PANEL.stretch(seed + 1, &phone_was, true, was_tone)),
		);
		ways.push(
			View()
				.data("will", index.to_string())
				.children(marked.into_iter().collect::<Vec<_>>())
				.children(will_props)
				.child(PANEL.stretch(seed + 2, &desk_will, false, will_tone))
				.child(PANEL.stretch(seed + 3, &phone_will, true, will_tone)),
		);
	}
	// The stretches every way shares, in plain ink.
	let fixed = |route: &[(Option<u8>, Stretch)], phone: bool, seed: i64| {
		route
			.iter()
			.filter(|(stream, _)| stream.is_none())
			.zip(0..)
			.map(|((_, stretch), n)| {
				let night = stretch.plain.first().is_some_and(|s| s.mark == Mark::Wake);
				let tone = if night { cast::white() } else { plain() };
				PANEL
					.stretch(seed + n, &stretch.plain, phone, tone)
					.data("fixed", "")
			})
			.collect::<Vec<_>>()
	};

	View()
		.id("tomorrow")
		.child(Text("tomorrow, illustrated").id("payoff-note"))
		.child(
			View()
				.id("tomorrow-sheet")
				.class(PANEL.class())
				.role(Role::Img)
				.aria_label(
					"Illustrated example: tomorrow, drawn like the day before, from home in the \
					 morning past the office, a call and the laptop into the night. What you \
					 share changes it, and each change is marked: places add a walk round a park, \
					 calls move the late call earlier, screen shuts the laptop at eleven, and \
					 sleep makes the night longer and calmer.",
				)
				.data("spine", route(PANEL.desk, &desk))
				.data("spine-narrow", route(PANEL.phone, &phone))
				.children(scenery)
				.children(fixed(&desk, false, 860))
				.children(fixed(&phone, true, 870))
				.children(ways),
		)
}

/// The scenery stream `index` changes: tomorrow as today, plain, and
/// changed, in colour.
fn changed(index: usize) -> (Vec<Element>, Vec<Element>) {
	let ink = theme::ink();
	let tail = [(60.0, 102.0), (40.0, 146.0), (96.0, 102.0)];
	match index {
		0 => {
			(
				// Without places, the way goes as it went: the bus, in plain
				// ink, past the stop.
				vec![
					PANEL.prop(
						bus_stop(),
						Some(at(352.0, 175.0, 0.6)),
						Some(at(206.0, 135.0, 0.4)),
					),
					PANEL.prop(
						bus(),
						Some(at(384.0, 193.0, 0.7)),
						Some(at(232.0, 144.0, 0.5)),
					),
				],
				vec![
					PANEL.prop(
						park(),
						Some(at(350.0, 108.0, 0.66)),
						Some(at(214.0, 72.0, 0.56)),
					),
					PANEL.prop(
						footsteps(),
						Some(at(270.0, 254.0, 0.56)),
						Some(at(142.0, 190.0, 0.36)),
					),
				],
			)
		}
		1 => {
			(
				vec![PANEL.prop(
					bubble(tail, plain(), paper(), 810),
					Some(at(640.0, 116.0, 0.56)),
					Some(at(70.0, 212.0, 0.4)),
				)],
				vec![PANEL.prop(
					bubble(tail, ink.violet, ink.wash, 814),
					Some(at(524.0, 140.0, 0.5)),
					Some(at(236.0, 226.0, 0.34)),
				)],
			)
		}
		2 => {
			(
				vec![PANEL.prop(
					laptop_open(),
					Some(at(806.0, 160.0, 0.3)),
					Some(at(52.0, 356.0, 0.27)),
				)],
				vec![
					PANEL.prop(
						laptop_shut(),
						Some(at(806.0, 222.0, 0.3)),
						Some(at(52.0, 412.0, 0.27)),
					),
					PANEL.prop(
						clock(),
						Some(at(850.0, 146.0, 0.66)),
						Some(at(98.0, 348.0, 0.5)),
					),
				],
			)
		}
		_ => {
			(
				vec![
					PANEL
						.prop(
							cloud(),
							Some(at(1074.0, 44.0, 0.9)),
							Some(at(306.0, 366.0, 0.6)),
						)
						.data("sky", ""),
					PANEL.prop(
						jolt(797),
						Some(at(1032.0, 156.0, 0.6)),
						Some(at(260.0, 370.0, 0.5)),
					),
					PANEL.prop(
						jolt(798),
						Some(at(1080.0, 178.0, 0.5)),
						Some(at(298.0, 388.0, 0.4)),
					),
				],
				vec![
					PANEL.prop(
						sleeping(),
						Some(at(1030.0, 150.0, 0.8)),
						Some(at(248.0, 386.0, 0.6)),
					),
					PANEL
						.prop(
							stars(
								1200.0,
								300.0,
								&[
									(992.0, 92.0),
									(1036.0, 28.0),
									(1084.0, 120.0),
									(1150.0, 112.0),
									(1186.0, 36.0),
									(1012.0, 196.0),
								],
								799,
							),
							Some(at(0.0, 0.0, 1.0)),
							None,
						)
						.data("sky", ""),
					PANEL
						.prop(
							glints(1200.0, 300.0, &[(1060.0, 64.0), (1160.0, 186.0)], 801),
							Some(at(0.0, 0.0, 1.0)),
							None,
						)
						.data("sky", ""),
					PANEL
						.prop(
							stars(
								390.0,
								600.0,
								&[
									(214.0, 404.0),
									(250.0, 504.0),
									(350.0, 500.0),
									(232.0, 360.0),
								],
								802,
							),
							None,
							Some(at(0.0, 0.0, 1.0)),
						)
						.data("sky", ""),
					PANEL
						.prop(
							glints(390.0, 600.0, &[(300.0, 398.0), (214.0, 490.0)], 803),
							None,
							Some(at(0.0, 0.0, 1.0)),
						)
						.data("sky", ""),
				],
			)
		}
	}
}
