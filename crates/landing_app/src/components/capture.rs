//! "Your day leaves a trail": the line passes through one day and becomes
//! what the day was. A route through town, two calls, a transcript on the
//! screen, then a night's sleep, each beside the question it answers.
//!
//! Each drawing carries its stretch of the spine (see [`crate::spine`]) and
//! a static copy of the same line, which the page shows until, and unless,
//! the hydrator draws the spine through it. The pieces marked `data-pop`
//! (pins, bubbles, circles, the moon) appear as the dot passes them; words
//! never wait for the dot.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::Shape;

use crate::components::drawing::Canvas;
use crate::components::drawing::line;
use crate::components::drawing::scrawl;
use crate::spine;
use crate::spine::Mark;
use crate::spine::Way;
use crate::theme;

/// Every moment is drawn on the same sheet.
const SHEET: Canvas = Canvas::new(640.0, 400.0);

/// One moment of the day: the question it answers, the answer, and what its
/// drawing shows.
struct Moment {
	/// The question, as a visitor might ask an agent.
	asked: &'static str,
	/// The answer, in six words or fewer.
	answer: &'static str,
	/// The drawing in words, for assistive technology.
	description: &'static str,
	/// Handwritten notes on the drawing: the text, and where its centre sits
	/// as a percentage of the sheet from the left and from the top.
	notes: &'static [(&'static str, u8, u8)],
}

/// The day, in order. The index is also the stream's number, from the
/// strand each moment leaves to the switch it meets.
const MOMENTS: [Moment; 4] = [
	Moment {
		asked: "Where was I yesterday?",
		answer: "Home, café, office, park.",
		description: "Illustrated example: the violet line becomes a route through a small town, \
		              from home at 8:10 to a café at 9:30, the office at 13:00 and the park at \
		              18:45.",
		notes: &[
			("8:10", 27, 13),
			("9:30", 91, 36),
			("13:00", 64, 66),
			("18:45", 47, 92),
		],
	},
	Moment {
		asked: "Who did I talk to?",
		answer: "Two calls, 52 minutes.",
		description: "Illustrated example: the violet line becomes the sound of two calls, a \
		              12-minute call at 10:02 and a 40-minute call at 16:30, with their words \
		              left as scribbles.",
		notes: &[("10:02 · 12 min", 27, 90), ("16:30 · 40 min", 69, 90)],
	},
	Moment {
		asked: "Could I say it better?",
		answer: "Drop the “um”s and “like”s.",
		description: "Illustrated example: on a screen, the violet line writes out a transcript \
		              in scribbles, and the words um and like are circled in coral and struck out.",
		notes: &[],
	},
	Moment {
		asked: "How did I sleep?",
		answer: "Seven hours. Restless around three.",
		description: "Illustrated example: at dusk, under a crescent moon, the violet line \
		              becomes a night's sleep from 23:40 to 7:05, dipping deep twice and rising \
		              sharply around three.",
		notes: &[("23:40", 10, 60), ("3:00", 50, 93), ("7:05", 90, 40)],
	},
];

/// The section: the heading, then the day, one moment after another.
#[component]
pub fn Capture() -> Element {
	let mut day = Vec::new();
	for (index, moment) in MOMENTS.iter().enumerate() {
		if index > 0 {
			day.push(Bend(index));
		}
		day.push(moment_view(index, moment));
	}

	View()
		.id("day")
		.role(Role::Region)
		.aria_label("Your day leaves a trail.")
		.child(
			View()
				.id("day-head")
				.data(
					"spine",
					spine::write(&[Way::at(0, 0).by(-28, -12), Way::at(0, 1000).by(-28, 0)]),
				)
				.child(Heading(2, "Your day leaves a trail.").id("day-title"))
				.child(Text("illustrated examples").id("day-note")),
		)
		.children(day)
}

/// The turn of the line between one moment and the next. Wide screens
/// alternate the drawings, so the line swings across; phones keep it on the
/// left.
#[component]
fn Bend(index: usize) -> Element {
	let (from, to) = if index % 2 == 1 {
		(545, 455)
	} else {
		(965, 35)
	};
	View()
		.id(format!("bend-{index}"))
		.aria_hidden(true)
		.data(
			"spine",
			spine::write(&[Way::at(i32::midpoint(from, to), 500)]),
		)
		.data("spine-narrow", spine::write(&[Way::at(0, 500).by(-26, 0)]))
		.child(
			View()
				.id(format!("bend-{index}-line"))
				.data("line", "")
				.child(Canvas::new(1000.0, 100.0).ink(
					820 + i64::try_from(index).unwrap_or(0),
					theme::ink().violet,
					vec![Shape::curve([
						(f64::from(from), 0.0),
						(f64::from(from) + f64::from(to - from) * 0.2, 45.0),
						(f64::from(from) + f64::from(to - from) * 0.8, 55.0),
						(f64::from(to), 100.0),
					])],
				)),
		)
}

/// One moment: the question and answer, then the drawing the line becomes.
fn moment_view(index: usize, moment: &Moment) -> Element {
	let (layers, ways, smooth) = drawing(index);
	let mut route = vec![Way::at(60, 0).by(0, -22)];
	route.extend(ways.iter().copied());
	let stream = u8::try_from(index).unwrap_or(0);
	route.push(Way::at(940, 1000).by(0, 22).mark(Mark::Strand(stream)));

	let notes = moment
		.notes
		.iter()
		.map(|(text, left, top)| {
			Text(*text)
				.class(format!("absolute left-[{left}%] top-[{top}%]"))
				.aria_hidden(true)
		})
		.collect::<Vec<_>>();

	View()
		.id(format!("moment-{index}"))
		.child(
			View()
				.id(format!("moment-{index}-words"))
				.data("spine", "")
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, 0), Way::at(0, 1000).by(-26, 0)]),
				)
				.child(Text(moment.asked).id(format!("moment-{index}-ask")))
				.child(Text(moment.answer).id(format!("moment-{index}-answer"))),
		)
		.child(
			View()
				.id(format!("moment-{index}-sheet"))
				.role(Role::Figure)
				.aria_label(moment.description)
				.data("spine", spine::write(&route))
				.child(
					View()
						.id(format!("moment-{index}-drawing"))
						.children(layers)
						.child(
							SHEET
								.ink(
									450 + seed(index),
									theme::ink().violet,
									vec![line(SHEET, &ways, smooth)],
								)
								.data("line", ""),
						),
				)
				.children(notes),
		)
}

/// A small seed offset for the moment at `index`.
fn seed(index: usize) -> i64 {
	i64::try_from(index).unwrap_or(0) * 10
}

/// The drawing for the moment at `index`: its scenery, the waypoints the
/// line takes through it, and whether that line is smooth.
fn drawing(index: usize) -> (Vec<Element>, Vec<Way>, bool) {
	match index {
		0 => town(),
		1 => calls(),
		2 => screen(),
		_ => night(),
	}
}

/// The waypoints at these points on the sheet.
fn ways(points: &[(f64, f64)]) -> Vec<Way> {
	points
		.iter()
		.map(|&(x, y)| Way::on(640.0, 400.0, x, y))
		.collect()
}

/// The waypoints at these points on the sheet, each a sharp turn.
fn corners(points: &[(f64, f64)]) -> Vec<Way> {
	ways(points)
		.into_iter()
		.map(|way| way.mark(Mark::Corner))
		.collect()
}

/// A layer that appears as the dot passes (`x`, `y`) on the sheet.
fn pop(layer: Element, x: f64, y: f64) -> Element {
	let at = Way::on(640.0, 400.0, x, y);
	layer.data("pop", format!("{},{}", at.x, at.y))
}

/// A tiny town; the line becomes the day's route through it.
fn town() -> (Vec<Element>, Vec<Way>, bool) {
	let ink = theme::ink();
	let mut buildings = vec![
		// home
		Shape::rectangle(52.0, 46.0, 62.0, 46.0),
		Shape::polygon([(44.0, 48.0), (83.0, 14.0), (122.0, 48.0)]),
		Shape::rectangle(76.0, 66.0, 14.0, 26.0),
		// café, with its awning
		Shape::rectangle(470.0, 34.0, 110.0, 58.0),
		Shape::polygon([(462.0, 34.0), (588.0, 34.0), (576.0, 14.0), (474.0, 14.0)]),
		// office
		Shape::rectangle(250.0, 150.0, 86.0, 100.0),
		// park
		Shape::circle(88.0, 318.0, 46.0),
		Shape::circle(138.0, 302.0, 56.0),
		Shape::line((88.0, 341.0), (88.0, 372.0)),
		Shape::line((138.0, 330.0), (138.0, 372.0)),
	];
	for row in [166.0, 196.0, 226.0] {
		for column in [264.0, 287.0, 310.0] {
			buildings.push(Shape::rectangle(column, row, 13.0, 15.0));
		}
	}
	let route = ways(&[
		(38.0, 60.0),
		(83.0, 100.0),
		(220.0, 116.0),
		(380.0, 102.0),
		(525.0, 106.0),
		(590.0, 160.0),
		(520.0, 214.0),
		(410.0, 236.0),
		(352.0, 264.0),
		(300.0, 300.0),
		(220.0, 352.0),
		(300.0, 384.0),
		(450.0, 378.0),
	]);
	let pins = [(525.0, 106.0), (352.0, 264.0), (220.0, 352.0)];

	let mut layers = vec![
		SHEET.ink(
			401,
			ink.skribble.muted_ink(),
			vec![
				Shape::line((16.0, 124.0), (624.0, 128.0)),
				Shape::line((16.0, 276.0), (624.0, 270.0)),
				Shape::line((200.0, 16.0), (204.0, 388.0)),
				Shape::line((430.0, 16.0), (426.0, 388.0)),
			],
		),
		SHEET.ink(402, ink.skribble.ink(), buildings),
	];
	for (number, (x, y)) in (0..).zip(pins) {
		layers.push(pop(
			SHEET.solid(404 + number, ink.coral, vec![Shape::circle(x, y, 16.0)]),
			x,
			y,
		));
	}
	(layers, route, true)
}

/// Two calls: the line becomes their sound, and the words hang above it.
fn calls() -> (Vec<Element>, Vec<Way>, bool) {
	let ink = theme::ink();
	let mut first = vec![
		Shape::rounded_rectangle(56.0, 34.0, 232.0, 118.0, 24.0),
		Shape::linear_path([(150.0, 152.0), (166.0, 196.0), (186.0, 152.0)]),
	];
	first.extend(scrawl(82.0, 54.0, 182.0, 76.0, 3));
	let mut second = vec![
		Shape::rounded_rectangle(318.0, 22.0, 296.0, 130.0, 24.0),
		Shape::linear_path([(440.0, 152.0), (452.0, 196.0), (478.0, 152.0)]),
	];
	second.extend(scrawl(344.0, 42.0, 244.0, 88.0, 3));

	let mut route = ways(&[(40.0, 120.0), (40.0, 250.0)]);
	route.extend(corners(&wave(48.0, 592.0, 250.0)));
	route.extend(ways(&[(600.0, 250.0), (604.0, 330.0)]));

	let layers = vec![
		pop(SHEET.ink(421, ink.skribble.ink(), first), 166.0, 250.0),
		pop(SHEET.ink(422, ink.skribble.ink(), second), 452.0, 250.0),
	];
	(layers, route, false)
}

/// The sound of two calls between `from` and `to` across the sheet, on a
/// baseline at `base`: a short call, a pause, a long one.
fn wave(from: f64, to: f64, base: f64) -> Vec<(f64, f64)> {
	let loudness = |x: f64| -> f64 {
		let burst = |centre: f64, half: f64, peak: f64| {
			let distance = ((x - centre) / half).abs();
			if distance < 1.0 {
				peak * (1.0 - distance * distance)
			} else {
				0.0
			}
		};
		3.0 + burst(166.0, 66.0, 50.0).max(burst(452.0, 124.0, 62.0))
	};
	// A fixed rhythm of louder and softer syllables.
	let rhythm = [1.0, 0.55, 0.85, 0.4, 0.95, 0.7, 0.5, 0.9];
	let mut points = Vec::new();
	let mut x = from;
	let mut step = 0;
	while x <= to {
		let sign = if step % 2 == 0 { -1.0 } else { 1.0 };
		points.push((x, base + sign * loudness(x) * rhythm[step % rhythm.len()]));
		x += 8.0;
		step += 1;
	}
	points
}

/// A screen: the line writes a transcript across it, and two filler words
/// are caught.
fn screen() -> (Vec<Element>, Vec<Way>, bool) {
	let ink = theme::ink();
	let mut route = ways(&[(70.0, 40.0)]);
	for (row, y) in [(0, 84.0), (1, 154.0), (2, 224.0)] {
		let mut stroke = writing(96.0, 544.0, y);
		if row % 2 == 1 {
			stroke.reverse();
		}
		// a smooth turn at the end of each line, like a pen's
		route.push(Way::on(640.0, 400.0, stroke[0].0, stroke[0].1));
		route.extend(corners(&stroke[1..]));
	}
	route.extend(ways(&[(566.0, 250.0), (590.0, 330.0)]));

	let layers = vec![
		SHEET.ink(
			431,
			ink.skribble.ink(),
			vec![
				Shape::rounded_rectangle(40.0, 16.0, 560.0, 282.0, 16.0),
				Shape::line((320.0, 298.0), (320.0, 340.0)),
				Shape::line((236.0, 344.0), (404.0, 342.0)),
			],
		),
		pop(
			SHEET.ink(
				432,
				ink.coral,
				vec![
					Shape::ellipse(352.0, 150.0, 96.0, 52.0),
					Shape::line((310.0, 158.0), (396.0, 140.0)),
				],
			),
			352.0,
			154.0,
		),
		pop(
			SHEET.ink(
				433,
				ink.coral,
				vec![
					Shape::ellipse(196.0, 220.0, 112.0, 52.0),
					Shape::line((146.0, 228.0), (248.0, 210.0)),
				],
			),
			196.0,
			224.0,
		),
	];
	(layers, route, false)
}

/// One row of handwriting nobody can read, left to right on `y`, with a gap
/// between words.
fn writing(from: f64, to: f64, y: f64) -> Vec<(f64, f64)> {
	let mut points = Vec::new();
	let mut x = from;
	let mut up = false;
	let mut letters = 0;
	while x <= to {
		points.push((x, if up { y - 11.0 } else { y + 3.0 }));
		up = !up;
		letters += 1;
		// a word every six to nine letters, then a space
		x += if letters % 7 == 0 { 18.0 } else { 7.0 };
	}
	points
}

/// Dusk: the line becomes a night's sleep under a crescent moon.
fn night() -> (Vec<Element>, Vec<Way>, bool) {
	let ink = theme::ink();
	let sleep = ways(&[
		(60.0, 100.0),
		(60.0, 196.0),
		(100.0, 236.0),
		(130.0, 300.0),
		(160.0, 318.0),
		(196.0, 270.0),
		(228.0, 250.0),
		(258.0, 300.0),
		(290.0, 312.0),
		(320.0, 186.0),
		(348.0, 262.0),
		(380.0, 306.0),
		(414.0, 312.0),
		(446.0, 262.0),
		(476.0, 240.0),
		(508.0, 276.0),
		(546.0, 232.0),
		(580.0, 196.0),
		(604.0, 280.0),
	]);

	let layers = vec![
		pop(View().id("moment-3-dusk"), 60.0, 150.0),
		SHEET.ink(
			413,
			ink.skribble.muted_ink(),
			vec![
				Shape::line((40.0, 352.0), (600.0, 350.0)),
				Shape::line((60.0, 342.0), (60.0, 360.0)),
				Shape::line((320.0, 342.0), (320.0, 360.0)),
				Shape::line((580.0, 342.0), (580.0, 360.0)),
			],
		),
		pop(
			SHEET.ink(
				414,
				ink.skribble.muted_ink(),
				vec![
					Shape::line((392.0, 40.0), (392.0, 60.0)),
					Shape::line((382.0, 50.0), (402.0, 50.0)),
					Shape::line((450.0, 120.0), (450.0, 136.0)),
					Shape::line((442.0, 128.0), (458.0, 128.0)),
					Shape::line((604.0, 160.0), (604.0, 176.0)),
					Shape::line((596.0, 168.0), (612.0, 168.0)),
				],
			),
			180.0,
			300.0,
		),
		pop(
			SHEET.solid(
				411,
				ink.skribble.marker(),
				vec![crescent(530.0, 84.0, 40.0)],
			),
			130.0,
			300.0,
		),
	];
	(layers, sleep, true)
}

/// A crescent moon around (`x`, `y`), `radius` across, lit on the left.
fn crescent(x: f64, y: f64, radius: f64) -> Shape {
	let steps = 18;
	let mut outline = Vec::new();
	// the lit edge, round the left from top to bottom
	for step in 0..=steps {
		let turn = 0.35 + 2.3 * f64::from(step) / f64::from(steps);
		let angle = std::f64::consts::FRAC_PI_2 + turn;
		outline.push((x + radius * angle.cos(), y - radius * angle.sin()));
	}
	// the shadow's edge, back up the inside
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
