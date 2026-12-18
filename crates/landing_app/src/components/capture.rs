//! "Your day leaves a trail": one wide landscape the line travels through.
//! A street with its buildings becomes two calls, the calls become what you
//! said, what you said becomes a screen of writing, and the screen gives way
//! to night, when the page itself goes dark around the dot until morning.
//!
//! Each stretch is a [`Panel`] of scenery that waits in faint pencil and
//! inks in as the dot passes, with the questions it answers written beside
//! it. Between the big drawings the dot brushes past small things (footsteps,
//! a coffee, a heartbeat, a message) that each leave their mark. Every word
//! is there from the start; only the drawing waits for the dot.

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
use crate::theme;

/// One question the day answers, and its answer.
struct Moment {
	/// The question, as a visitor might ask an agent.
	asked: &'static str,
	/// The answer, in a few words.
	answer: &'static str,
	/// The drawing in words, for assistive technology.
	description: &'static str,
}

/// The day's questions, in order. The index is the stream's number, from
/// the strand each leaves to the switch it meets.
const MOMENTS: [Moment; 4] = [
	Moment {
		asked: "Where was I yesterday?",
		answer: "Home, coffee, office, park.",
		description: "Illustrated example: the violet line walks down a street of little \
		              buildings, from home at 8:10 to a coffee shop at 9:30, the office at 13:00 \
		              and the park at 18:45, past footsteps, a coffee and a heartbeat.",
	},
	Moment {
		asked: "Who did I talk to?",
		answer: "Two calls, 52 minutes.",
		description: "Illustrated example: the violet line becomes the sound of two calls, at \
		              10:02 and 16:30, with their words hanging above as speech bubbles.",
	},
	Moment {
		asked: "Could I say it better?",
		answer: "Fewer ums, shorter sentences.",
		description: "Illustrated example: the violet line draws a speech bubble around what you \
		              said. Two ums and a like are circled in coral and struck out, and the \
		              sentence tightens up.",
	},
	Moment {
		asked: "How did I sleep?",
		answer: "Seven hours. Restless around three.",
		description: "Illustrated example: the page darkens to night under a crescent moon and \
		              stars, and the violet line becomes a night's sleep from 23:40 to 7:05, \
		              dipping deep twice and waking sharply around three, until morning.",
	},
];

/// The section: the heading, then the landscape.
#[component]
pub fn Capture() -> Element {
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
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, -12), Way::at(0, 1000).by(-26, 0)]),
				)
				.child(Heading(2, "Your day leaves a trail.").id("day-title"))
				.child(Text("illustrated examples").id("day-note")),
		)
		.child(
			View()
				.id("day-land")
				.child(street())
				.child(calls())
				.child(better())
				.child(screen())
				.child(night()),
		)
}

/// The words for a moment: placed on the panel on wide screens, and above
/// it, beside the line's rail, on phones.
fn words(index: usize, panel: Panel, desk: (f64, f64, f64)) -> Element {
	let moment = &MOMENTS[index];
	let (x, y, width) = desk;
	let pct = |value: f64| (value * 10000.0).round() / 100.0;
	View()
		.id(format!("moment-{index}-words"))
		.class(format!(
			"min-[900px]:absolute min-[900px]:left-[{}%] min-[900px]:top-[{}%] min-[900px]:w-[{}%]",
			pct(x / panel.desk.0),
			pct(y / panel.desk.1),
			pct(width / panel.desk.0),
		))
		.data("spine", "")
		.data(
			"spine-narrow",
			spine::write(&[Way::at(0, 0).by(-26, 0), Way::at(0, 1000).by(-26, 0)]),
		)
		.child(Text(moment.asked).id(format!("moment-{index}-ask")))
		.child(Text(moment.answer).id(format!("moment-{index}-answer")))
}

/// A moment: its words and its panel of scenery, with the line's route.
#[allow(clippy::too_many_arguments)]
fn moment(
	id: &str,
	index: Option<usize>,
	panel: Panel,
	words_at: (f64, f64, f64),
	desk: &[Step],
	phone: &[Step],
	seed: i64,
	scenery: Vec<Element>,
) -> Element {
	let mut sheet = View()
		.id(format!("{id}-sheet"))
		.class(panel.class())
		.data("spine", panel.spine(desk))
		.data("spine-narrow", panel.spine_narrow(phone))
		.children(scenery)
		.children(panel.lines(seed, desk, phone));
	if let Some(index) = index {
		sheet = sheet.role(Role::Img).aria_label(MOMENTS[index].description);
	}
	let mut view = View().id(id.to_owned()).class("relative");
	if let Some(index) = index {
		view = view.child(words(index, panel, words_at));
	}
	view.child(sheet)
}

/// The day's strand for `stream` starts beside the line here.
const fn strand(x: f64, y: f64, stream: u8) -> Step {
	marked(x, y, Mark::Strand(stream))
}

// ------------------------------------------------------------------ props

/// A sheet `w` by `h` for one prop.
fn sheet(w: f64, h: f64) -> Canvas {
	#[allow(clippy::cast_possible_truncation)]
	let canvas = Canvas::new(w as f32, h as f32);
	canvas
}

/// The page's paper, for fills that should read as the page.
fn paper() -> Tone {
	theme::ink().skribble.paper()
}

/// A prop drawn as `layers` of (tone, solid, shapes) on one sheet.
fn drawn(w: f64, h: f64, seed: i64, layers: Vec<(Tone, bool, Vec<Shape>)>) -> Prop {
	let canvas = sheet(w, h);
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

/// A rectangle's outline as a closed run.
fn boxed(x: f64, y: f64, w: f64, h: f64) -> Shape {
	Shape::rectangle(x, y, w, h)
}

/// Home: a pitched roof, a chimney with smoke, a door and two windows.
fn house() -> Prop {
	let ink = theme::ink();
	let outline = vec![
		boxed(30.0, 92.0, 140.0, 108.0),
		Shape::linear_path([(10.0, 100.0), (100.0, 22.0), (190.0, 100.0)]),
		Shape::linear_path([(132.0, 58.0), (132.0, 30.0), (154.0, 30.0), (154.0, 78.0)]),
		boxed(84.0, 140.0, 32.0, 60.0),
		boxed(44.0, 114.0, 28.0, 24.0),
		boxed(128.0, 114.0, 28.0, 24.0),
		Shape::line((58.0, 114.0), (58.0, 138.0)),
		Shape::line((142.0, 114.0), (142.0, 138.0)),
	];
	drawn(
		200.0,
		200.0,
		300,
		vec![
			(paper(), true, vec![boxed(30.0, 92.0, 140.0, 108.0)]),
			(
				ink.wash,
				true,
				vec![Shape::polygon([(14.0, 98.0), (100.0, 24.0), (186.0, 98.0)])],
			),
			(ink.skribble.ink(), false, outline),
			(
				ink.skribble.muted_ink(),
				false,
				vec![Shape::curve([
					(143.0, 24.0),
					(136.0, 14.0),
					(150.0, 9.0),
					(143.0, 2.0),
				])],
			),
		],
	)
}

/// The coffee shop: a striped awning, a cup on its sign, steam rising.
fn cafe() -> Prop {
	let ink = theme::ink();
	let mut scallop = vec![(10.0, 112.0)];
	for bump in 0..7 {
		let left = 10.0 + 220.0 * f64::from(bump) / 7.0;
		let step = 220.0 / 7.0;
		scallop.push((left + step * 0.5, 126.0));
		scallop.push((left + step, 112.0));
	}
	drawn(
		240.0,
		230.0,
		320,
		vec![
			(paper(), true, vec![boxed(22.0, 110.0, 196.0, 120.0)]),
			(
				ink.violet,
				true,
				vec![Shape::polygon([
					(10.0, 112.0),
					(24.0, 74.0),
					(216.0, 74.0),
					(230.0, 112.0),
				])],
			),
			(
				ink.skribble.ink(),
				false,
				vec![
					boxed(22.0, 110.0, 196.0, 120.0),
					Shape::curve(scallop),
					Shape::linear_path([
						(10.0, 112.0),
						(24.0, 74.0),
						(216.0, 74.0),
						(230.0, 112.0),
					]),
					boxed(104.0, 168.0, 32.0, 62.0),
					boxed(38.0, 142.0, 44.0, 40.0),
					boxed(158.0, 142.0, 44.0, 40.0),
					Shape::polygon([(98.0, 34.0), (104.0, 66.0), (136.0, 66.0), (142.0, 34.0)]),
					Shape::arc(144.0, 48.0, 18.0, 20.0, -1.6, 1.6),
				],
			),
			(
				ink.skribble.muted_ink(),
				false,
				vec![
					Shape::curve([(112.0, 28.0), (106.0, 18.0), (116.0, 10.0), (110.0, 2.0)]),
					Shape::curve([(128.0, 28.0), (122.0, 18.0), (132.0, 10.0), (126.0, 2.0)]),
				],
			),
		],
	)
}

/// The office: tall, with rows of windows, some lit.
fn office() -> Prop {
	let ink = theme::ink();
	let mut windows = Vec::new();
	let mut lit = Vec::new();
	for (row, y) in [56.0, 98.0, 140.0, 182.0, 224.0].into_iter().enumerate() {
		for (column, x) in [32.0, 68.0, 104.0].into_iter().enumerate() {
			let pane = boxed(x, y, 22.0, 26.0);
			if (row + column) % 3 == 0 {
				lit.push(pane);
			} else {
				windows.push(pane);
			}
		}
	}
	let mut outline = vec![
		boxed(14.0, 32.0, 132.0, 268.0),
		boxed(52.0, 10.0, 56.0, 22.0),
		boxed(64.0, 256.0, 32.0, 44.0),
	];
	outline.extend(windows);
	drawn(
		160.0,
		300.0,
		340,
		vec![
			(paper(), true, vec![boxed(14.0, 32.0, 132.0, 268.0)]),
			(ink.violet, true, lit.clone()),
			(ink.skribble.ink(), false, outline),
			(ink.skribble.ink(), false, lit),
		],
	)
}

/// The park: two trees and a bench.
fn park() -> Prop {
	let ink = theme::ink();
	drawn(
		260.0,
		200.0,
		360,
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
					Shape::line((104.0, 154.0), (152.0, 154.0)),
					Shape::line((110.0, 170.0), (110.0, 196.0)),
					Shape::line((146.0, 170.0), (146.0, 196.0)),
				],
			),
			(
				ink.skribble.muted_ink(),
				false,
				vec![
					Shape::linear_path([(8.0, 198.0), (14.0, 186.0), (20.0, 198.0)]),
					Shape::linear_path([(224.0, 198.0), (230.0, 186.0), (236.0, 198.0)]),
				],
			),
		],
	)
}

/// A coral map pin whose tip marks a stop.
fn pin(seed: i64) -> Prop {
	let ink = theme::ink();
	drawn(
		40.0,
		56.0,
		seed,
		vec![
			(
				ink.coral,
				true,
				vec![
					Shape::circle(20.0, 18.0, 30.0),
					Shape::polygon([(8.0, 24.0), (20.0, 54.0), (32.0, 24.0)]),
				],
			),
			(paper(), true, vec![Shape::circle(20.0, 18.0, 10.0)]),
		],
	)
}

/// Footsteps, walking right.
fn footsteps() -> Prop {
	let ink = theme::ink();
	let steps = (0..5)
		.map(|n| {
			let x = 10.0 + 27.0 * f64::from(n);
			let y = if n % 2 == 0 { 30.0 } else { 14.0 };
			Shape::ellipse(x, y, 14.0, 9.0)
		})
		.collect();
	drawn(
		140.0,
		44.0,
		380,
		vec![(ink.skribble.muted_ink(), true, steps)],
	)
}

/// A takeaway coffee, steaming.
fn coffee() -> Prop {
	let ink = theme::ink();
	drawn(
		52.0,
		74.0,
		390,
		vec![
			(
				paper(),
				true,
				vec![Shape::polygon([
					(10.0, 22.0),
					(16.0, 72.0),
					(36.0, 72.0),
					(42.0, 22.0),
				])],
			),
			(
				ink.coral,
				true,
				vec![Shape::polygon([
					(12.0, 38.0),
					(14.0, 54.0),
					(38.0, 54.0),
					(40.0, 38.0),
				])],
			),
			(
				ink.skribble.ink(),
				false,
				vec![
					Shape::polygon([(10.0, 22.0), (16.0, 72.0), (36.0, 72.0), (42.0, 22.0)]),
					boxed(6.0, 14.0, 40.0, 8.0),
				],
			),
			(
				ink.skribble.muted_ink(),
				false,
				vec![Shape::curve([
					(26.0, 12.0),
					(20.0, 7.0),
					(28.0, 4.0),
					(24.0, 1.0),
				])],
			),
		],
	)
}

/// A heart, for the heartbeat the line skips.
fn heart() -> Prop {
	let ink = theme::ink();
	drawn(
		40.0,
		36.0,
		395,
		vec![(
			ink.coral,
			true,
			vec![Shape::polygon([
				(20.0, 34.0),
				(4.0, 16.0),
				(6.0, 6.0),
				(14.0, 3.0),
				(20.0, 10.0),
				(26.0, 3.0),
				(34.0, 6.0),
				(36.0, 16.0),
			])],
		)],
	)
}

/// A phone, pinging with a message.
fn ping() -> Prop {
	let ink = theme::ink();
	drawn(
		64.0,
		84.0,
		398,
		vec![
			(
				paper(),
				true,
				vec![Shape::rounded_rectangle(12.0, 22.0, 34.0, 58.0, 7.0)],
			),
			(
				ink.skribble.ink(),
				false,
				vec![
					Shape::rounded_rectangle(12.0, 22.0, 34.0, 58.0, 7.0),
					Shape::line((24.0, 72.0), (34.0, 72.0)),
					Shape::arc(46.0, 22.0, 26.0, 26.0, -1.4, 0.1),
					Shape::arc(46.0, 22.0, 42.0, 42.0, -1.4, 0.1),
				],
			),
			(ink.coral, true, vec![Shape::circle(44.0, 22.0, 13.0)]),
		],
	)
}

/// Small clouds and a pair of birds, far off.
fn sky() -> Prop {
	let ink = theme::ink();
	drawn(
		360.0,
		120.0,
		405,
		vec![(
			ink.skribble.muted_ink(),
			false,
			vec![
				Shape::curve([
					(20.0, 80.0),
					(34.0, 60.0),
					(60.0, 64.0),
					(74.0, 48.0),
					(104.0, 56.0),
					(118.0, 80.0),
				]),
				Shape::line((20.0, 80.0), (118.0, 80.0)),
				Shape::curve([
					(220.0, 50.0),
					(232.0, 34.0),
					(254.0, 36.0),
					(266.0, 24.0),
					(290.0, 32.0),
					(300.0, 50.0),
				]),
				Shape::line((220.0, 50.0), (300.0, 50.0)),
				Shape::curve([(160.0, 98.0), (168.0, 90.0), (176.0, 98.0)]),
				Shape::curve([(176.0, 98.0), (184.0, 90.0), (192.0, 98.0)]),
			],
		)],
	)
}

/// A dashed line along `points`, `dash` long with `gap` between.
fn dashed(points: &[(f64, f64)], dash: f64, gap: f64) -> Vec<Shape> {
	let mut shapes = Vec::new();
	let mut run = Vec::new();
	let mut drawing = true;
	let mut left = dash;
	for pair in points.windows(2) {
		let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
		let span = (x1 - x0).hypot(y1 - y0);
		let mut gone = 0.0;
		if drawing && run.is_empty() {
			run.push((x0, y0));
		}
		while span - gone > left {
			gone += left;
			let point = (x0 + (x1 - x0) * gone / span, y0 + (y1 - y0) * gone / span);
			if drawing {
				run.push(point);
				shapes.push(Shape::linear_path(std::mem::take(&mut run)));
				left = gap;
			} else {
				run.push(point);
				left = dash;
			}
			drawing = !drawing;
		}
		left -= span - gone;
		if drawing {
			run.push((x1, y1));
		}
	}
	if run.len() > 1 {
		shapes.push(Shape::linear_path(run));
	}
	shapes
}

/// A dashed violet arrow from the long call's bubble down to the big one:
/// what was said, taken down for a closer look.
fn replay() -> Prop {
	let ink = theme::ink();
	let mut way = vec![(174.0, 6.0)];
	way.extend((1..=24).map(|step| {
		let t = f64::from(step) / 24.0;
		let ease = 1.0 - (1.0 - t) * (1.0 - t);
		(174.0 - 164.0 * ease, 6.0 + 310.0 * t * t.sqrt())
	}));
	let mut shapes = dashed(&way, 14.0, 9.0);
	shapes.push(Shape::linear_path([
		(-2.0, 300.0),
		(10.0, 318.0),
		(24.0, 302.0),
	]));
	drawn(200.0, 330.0, 404, vec![(ink.violet, false, shapes)])
}

/// The laptop's screen gone dark: the night, a moon and stars on it.
fn dark_screen() -> Prop {
	drawn(
		480.0,
		280.0,
		566,
		vec![
			(
				NIGHT_SCREEN,
				true,
				vec![Shape::rounded_rectangle(46.0, 12.0, 388.0, 224.0, 8.0)],
			),
			(
				theme::ink().skribble.marker(),
				true,
				vec![crescent(366.0, 70.0, 30.0)],
			),
			(
				cast::white(),
				false,
				[(110.0, 64.0), (184.0, 150.0), (270.0, 88.0), (330.0, 186.0)]
					.iter()
					.flat_map(|&(x, y)| {
						[
							Shape::line((x - 6.0, y), (x + 6.0, y)),
							Shape::line((x, y - 6.0), (x, y + 6.0)),
						]
					})
					.collect(),
			),
		],
	)
}

/// The night's blue, for the screen that goes dark before it.
const NIGHT_SCREEN: Tone = Tone::fixed(Rgba::new(0x15, 0x14, 0x3a, 0xff));

/// The street's road, across the whole panel on wide screens.
fn road(w: f64, h: f64, rows: &[(f64, f64)], seed: i64) -> Prop {
	let ink = theme::ink();
	let mut lines = Vec::new();
	for &(top, bottom) in rows {
		lines.push(Shape::line((0.0, top), (w, top + 2.0)));
		lines.push(Shape::line((0.0, bottom), (w, bottom - 2.0)));
	}
	drawn(w, h, seed, vec![(ink.skribble.muted_ink(), false, lines)])
}

// ------------------------------------------------------------------ street

/// The street: home, a coffee, the office and the park, with the time the
/// dot reached each.
fn street() -> Element {
	let panel = Panel {
		desk: (1200.0, 500.0),
		phone: (390.0, 710.0),
	};
	// At the end of the street the phone rings, threaded on the line: the
	// line comes out of it as the call.
	let desk = [
		go(40.0, 0.0),
		go(40.0, 320.0),
		go(96.0, 406.0),
		go(180.0, 408.0),
		go(330.0, 398.0),
		go(460.0, 408.0),
		go(600.0, 400.0),
		go(700.0, 408.0),
		turn(800.0, 405.0),
		turn(816.0, 405.0),
		turn(828.0, 356.0),
		turn(842.0, 452.0),
		turn(854.0, 386.0),
		turn(864.0, 405.0),
		go(960.0, 404.0),
		go(1060.0, 408.0),
		go(1124.0, 406.0),
		go(1156.0, 424.0),
		strand(1160.0, 466.0, 0),
		go(1162.0, 500.0),
	];
	let phone = [
		go(14.0, 0.0),
		go(14.0, 220.0),
		go(44.0, 258.0),
		go(90.0, 260.0),
		go(190.0, 254.0),
		go(284.0, 260.0),
		go(346.0, 266.0),
		go(374.0, 350.0),
		go(360.0, 570.0),
		go(288.0, 620.0),
		turn(236.0, 620.0),
		turn(228.0, 590.0),
		turn(218.0, 646.0),
		turn(208.0, 608.0),
		turn(200.0, 620.0),
		go(118.0, 620.0),
		go(50.0, 624.0),
		go(22.0, 640.0),
		strand(16.0, 680.0, 0),
		go(14.0, 710.0),
	];
	let scenery = vec![
		panel.pencil(
			road(1200.0, 500.0, &[(374.0, 444.0)], 410),
			Some(at(0.0, 0.0, 1.0)),
			None,
			(30, 760),
		),
		panel.pencil(
			road(390.0, 710.0, &[(230.0, 288.0), (590.0, 648.0)], 411),
			None,
			Some(at(0.0, 0.0, 1.0)),
			(100, 400),
		),
		panel.pencil(
			sky(),
			Some(at(170.0, 4.0, 1.0)),
			Some(at(150.0, 4.0, 0.6)),
			(0, 1000),
		),
		panel.pencil(
			house(),
			Some(at(80.0, 174.0, 1.0)),
			Some(at(30.0, 110.0, 0.6)),
			(500, 1000),
		),
		panel.pencil(
			cafe(),
			Some(at(340.0, 144.0, 1.0)),
			Some(at(210.0, 87.0, 0.62)),
			(500, 1000),
		),
		panel.pencil(
			office(),
			Some(at(620.0, 74.0, 1.0)),
			Some(at(240.0, 410.0, 0.6)),
			(500, 1000),
		),
		panel.pencil(
			park(),
			Some(at(930.0, 174.0, 1.0)),
			Some(at(40.0, 470.0, 0.6)),
			(500, 1000),
		),
		panel.pop(
			footsteps(),
			Some(at(250.0, 428.0, 1.0)),
			Some(at(130.0, 272.0, 0.6)),
			(0, 500),
		),
		panel.pop(
			coffee(),
			Some(at(552.0, 318.0, 1.0)),
			Some(at(326.0, 182.0, 0.7)),
			(500, 1000),
		),
		panel.pop(
			heart(),
			Some(at(812.0, 304.0, 1.0)),
			Some(at(204.0, 554.0, 0.8)),
			(500, 1000),
		),
		panel.pop(
			ping(),
			Some(at(1128.0, 398.0, 1.0)),
			Some(at(0.0, 626.0, 0.7)),
			(500, 200),
		),
		panel.pop(
			pin(420),
			Some(at(160.0, 352.0, 1.0)),
			Some(at(78.0, 230.0, 0.6)),
			(500, 1000),
		),
		panel.pop(
			pin(423),
			Some(at(440.0, 352.0, 1.0)),
			Some(at(272.0, 230.0, 0.6)),
			(500, 1000),
		),
		panel.pop(
			pin(426),
			Some(at(680.0, 352.0, 1.0)),
			Some(at(276.0, 590.0, 0.6)),
			(500, 1000),
		),
		panel.pop(
			pin(429),
			Some(at(1040.0, 352.0, 1.0)),
			Some(at(106.0, 590.0, 0.6)),
			(500, 1000),
		),
		panel.note("8:10", Some((180.0, 484.0)), Some((90.0, 310.0))),
		panel.note("9:30", Some((460.0, 484.0)), Some((284.0, 310.0))),
		panel.note("13:00", Some((700.0, 484.0)), Some((292.0, 672.0))),
		panel.note("18:45", Some((1060.0, 484.0)), Some((118.0, 672.0))),
	];
	moment(
		"day-street",
		Some(0),
		panel,
		(840.0, 20.0, 350.0),
		&desk,
		&phone,
		450,
		scenery,
	)
}

// ------------------------------------------------------------------ calls

/// The sound of two calls between `from` and `to` along `base`: a short
/// call around `first`, a pause, a long one around `second`. `dir` is 1 for
/// left to right and -1 for right to left.
fn voice(from: f64, to: f64, base: f64, bursts: [(f64, f64, f64); 2], pitch: f64) -> Vec<Step> {
	let loud = |x: f64| -> f64 {
		bursts
			.iter()
			.map(|&(centre, half, peak)| {
				let distance = ((x - centre) / half).abs();
				if distance < 1.0 {
					peak * (1.0 - distance * distance)
				} else {
					0.0
				}
			})
			.fold(2.0, f64::max)
	};
	let rhythm = [1.0, 0.55, 0.85, 0.4, 0.95, 0.7, 0.5, 0.9];
	let mut steps = Vec::new();
	let count = ((to - from).abs() / pitch).floor();
	#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
	let count = count as usize;
	for step in 0..=count {
		#[allow(clippy::cast_precision_loss)]
		let x = from + (to - from) * (step as f64) / (count as f64);
		let sign = if step % 2 == 0 { -1.0 } else { 1.0 };
		steps.push(turn(x, base + sign * loud(x) * rhythm[step % rhythm.len()]));
	}
	steps
}

/// A speech bubble with scribbled words, `w` by `h`, its tail at
/// `tail` (base left, tip, base right).
fn bubble(w: f64, h: f64, tail: [(f64, f64); 3], tone: Tone, seed: i64) -> Prop {
	let mut words = scrawl(28.0, 24.0, w - 56.0, h - 70.0, 3);
	words.truncate(3);
	drawn(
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

/// Two calls: the line becomes their sound, and the words hang above it.
fn calls() -> Element {
	let ink = theme::ink();
	let panel = Panel {
		desk: (1200.0, 380.0),
		phone: (390.0, 430.0),
	};
	let mut desk = vec![go(1162.0, 0.0), go(1166.0, 140.0), go(1130.0, 226.0)];
	desk.extend(voice(
		1110.0,
		90.0,
		256.0,
		[(880.0, 80.0, 50.0), (430.0, 170.0, 64.0)],
		8.0,
	));
	desk.extend([go(60.0, 266.0), go(40.0, 320.0), go(40.0, 380.0)]);
	let mut phone = vec![go(14.0, 0.0), go(14.0, 210.0), go(34.0, 242.0)];
	phone.extend(voice(
		40.0,
		360.0,
		246.0,
		[(110.0, 56.0, 40.0), (270.0, 80.0, 54.0)],
		6.0,
	));
	phone.extend([
		go(378.0, 290.0),
		go(370.0, 360.0),
		go(300.0, 384.0),
		go(40.0, 386.0),
		go(16.0, 410.0),
		go(14.0, 430.0),
	]);
	let scenery = vec![
		panel.pop(
			bubble(
				260.0,
				160.0,
				[(60.0, 120.0), (44.0, 154.0), (96.0, 120.0)],
				ink.skribble.ink(),
				470,
			),
			Some(at(770.0, 16.0, 1.0)),
			Some(at(14.0, 50.0, 0.66)),
			(170, 940),
		),
		panel.pop(
			bubble(
				320.0,
				170.0,
				[(212.0, 130.0), (250.0, 164.0), (252.0, 130.0)],
				ink.violet,
				480,
			),
			Some(at(390.0, 0.0, 1.0)),
			Some(at(176.0, 22.0, 0.66)),
			(780, 950),
		),
		// What was said on the long call, taken down for a closer look.
		panel.pop(replay(), Some(at(220.0, 96.0, 1.0)), None, (100, 480)),
	];
	moment(
		"day-calls",
		Some(1),
		panel,
		(40.0, 24.0, 320.0),
		&desk,
		&phone,
		490,
		scenery,
	)
}

// ------------------------------------------------------------------ could I
// say it better?

/// What you said, drawn round by the line: a big speech bubble whose two
/// ums and a like are caught in coral and struck out, before the sentence
/// tightens up.
fn better() -> Element {
	let ink = theme::ink();
	let panel = Panel {
		desk: (1200.0, 450.0),
		phone: (390.0, 330.0),
	};
	// The bubble's tail runs on down into the laptop, where what was said
	// is written out.
	let desk = [
		go(40.0, 0.0),
		go(70.0, 30.0),
		go(200.0, 40.0),
		go(860.0, 40.0),
		go(900.0, 84.0),
		go(900.0, 316.0),
		go(860.0, 360.0),
		turn(470.0, 360.0),
		turn(404.0, 430.0),
		strand(402.0, 440.0, 1),
		go(400.0, 450.0),
	];
	let phone = [
		go(14.0, 0.0),
		go(26.0, 24.0),
		go(70.0, 30.0),
		go(340.0, 30.0),
		go(370.0, 62.0),
		go(370.0, 170.0),
		go(340.0, 200.0),
		turn(150.0, 200.0),
		turn(70.0, 270.0),
		strand(30.0, 300.0, 1),
		go(14.0, 330.0),
	];
	// The rest of the bubble the line does not draw: the tail's far side and
	// the left edge.
	let rest = |w: f64, h: f64, points: Vec<(f64, f64)>, seed: i64| {
		drawn(
			w,
			h,
			seed,
			vec![(ink.violet, false, vec![Shape::curve(points)])],
		)
	};
	let said = |w: f64, rows: &[(f64, &[(f64, f64)])], seed: i64| {
		let shapes = rows
			.iter()
			.flat_map(|&(y, runs)| {
				runs.iter()
					.flat_map(move |&(from, to)| scrawl(from, y, to - from, 26.0, 1))
			})
			.collect();
		drawn(w, 340.0, seed, vec![(ink.violet, false, shapes)])
	};
	// Words on a 760 by 340 card, placed over the bubble on each layout.
	let long: [(f64, &[(f64, f64)]); 3] = [
		(46.0, &[(40.0, 200.0), (300.0, 680.0)]),
		(126.0, &[(40.0, 120.0), (250.0, 420.0), (540.0, 680.0)]),
		(206.0, &[(40.0, 470.0)]),
	];
	let tight: [(f64, &[(f64, f64)]); 2] = [
		(46.0, &[(40.0, 330.0), (380.0, 660.0)]),
		(126.0, &[(40.0, 400.0)]),
	];
	let card_desk = Some(at(160.0, 40.0, 1.0));
	let card_phone = Some(at(40.0, 30.0, 330.0 / 760.0));
	let caught = drawn(
		760.0,
		340.0,
		530,
		vec![(
			ink.coral,
			false,
			vec![
				Shape::ellipse(250.0, 60.0, 96.0, 60.0),
				Shape::line((212.0, 70.0), (290.0, 50.0)),
				Shape::ellipse(185.0, 140.0, 116.0, 60.0),
				Shape::line((136.0, 150.0), (236.0, 128.0)),
				Shape::ellipse(480.0, 140.0, 96.0, 60.0),
				Shape::line((442.0, 150.0), (520.0, 130.0)),
			],
		)],
	);
	let fillers = View()
		.id("say-fillers")
		.class(panel.place((760.0, 340.0), card_desk, card_phone))
		.aria_hidden(true)
		.child(Text("um").class("absolute left-[32.9%] top-[17.6%]"))
		.child(Text("like").class("absolute left-[24.3%] top-[41.2%]"))
		.child(Text("um").class("absolute left-[63.2%] top-[41.2%]"));
	let scenery = vec![
		panel.pencil(
			rest(
				1200.0,
				450.0,
				vec![
					(404.0, 430.0),
					(424.0, 360.0),
					(200.0, 360.0),
					(160.0, 318.0),
					(160.0, 82.0),
					(200.0, 40.0),
				],
				520,
			),
			Some(at(0.0, 0.0, 1.0)),
			None,
			(170, 860),
		),
		panel.pencil(
			rest(
				390.0,
				330.0,
				vec![
					(70.0, 270.0),
					(110.0, 200.0),
					(70.0, 200.0),
					(40.0, 170.0),
					(40.0, 62.0),
					(70.0, 30.0),
				],
				521,
			),
			None,
			Some(at(0.0, 0.0, 1.0)),
			(150, 860),
		),
		// The tightened sentence comes first, so the stylesheet can put the
		// long one away once it is in with a sibling selector rather than a
		// `:has()` that every passing drawing would invalidate.
		panel
			.pop(said(760.0, &tight, 524), card_desk, card_phone, (0, 1000))
			.data("said", "tight"),
		panel
			.pop(said(760.0, &long, 522), card_desk, card_phone, (60, 0))
			.data("said", "long"),
		fillers.data("pop", "100,0").data("said", "long"),
		panel
			.pop(caught, card_desk, card_phone, (900, 1000))
			.data("said", "caught"),
	];
	moment(
		"day-say",
		Some(2),
		panel,
		(950.0, 96.0, 230.0),
		&desk,
		&phone,
		540,
		scenery,
	)
}

// ------------------------------------------------------------------ screen

/// A screen: the line writes across it, quickly, and leaves past a message.
fn screen() -> Element {
	let ink = theme::ink();
	let panel = Panel {
		desk: (1200.0, 350.0),
		phone: (390.0, 290.0),
	};
	let writing = |from: f64, to: f64, y: f64, back: bool| -> Vec<Step> {
		let mut steps = Vec::new();
		let mut x = from;
		let mut up = false;
		let mut letters = 0;
		while x <= to {
			steps.push(turn(x, if up { y - 12.0 } else { y + 3.0 }));
			up = !up;
			letters += 1;
			x += if letters % 7 == 0 { 20.0 } else { 8.0 };
		}
		if back {
			steps.reverse();
		}
		steps
	};
	let mut desk = vec![go(400.0, 0.0), go(418.0, 44.0), go(444.0, 84.0)];
	desk.extend(writing(460.0, 740.0, 100.0, false));
	desk.push(go(760.0, 128.0));
	desk.extend(writing(460.0, 740.0, 164.0, true));
	desk.extend([
		go(420.0, 196.0),
		go(300.0, 270.0),
		strand(150.0, 322.0, 2),
		go(120.0, 350.0),
	]);
	let mut phone = vec![go(14.0, 0.0), go(36.0, 40.0), go(92.0, 62.0)];
	phone.extend(writing(100.0, 290.0, 72.0, false));
	phone.push(go(300.0, 96.0));
	phone.extend(writing(100.0, 290.0, 122.0, true));
	phone.extend([
		go(72.0, 160.0),
		go(30.0, 220.0),
		strand(16.0, 260.0, 2),
		go(14.0, 290.0),
	]);
	let laptop = |seed: i64| {
		drawn(
			480.0,
			280.0,
			seed,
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
						Shape::polygon([
							(14.0, 244.0),
							(466.0, 244.0),
							(478.0, 272.0),
							(2.0, 272.0),
						]),
						Shape::line((200.0, 258.0), (280.0, 258.0)),
					],
				),
				(
					ink.coral,
					true,
					vec![
						Shape::circle(70.0, 26.0, 9.0),
						Shape::circle(88.0, 26.0, 9.0),
					],
				),
			],
		)
	};
	let scenery = vec![
		panel.pencil(
			laptop(560),
			Some(at(360.0, 30.0, 1.0)),
			Some(at(40.0, 30.0, 0.66)),
			(500, 450),
		),
		// Done writing, the screen goes dark with the night that follows.
		panel.pop(
			dark_screen(),
			Some(at(360.0, 30.0, 1.0)),
			Some(at(40.0, 30.0, 0.66)),
			(120, 590),
		),
		panel.pop(
			ping(),
			Some(at(196.0, 190.0, 1.0)),
			Some(at(300.0, 200.0, 0.7)),
			(300, 1000),
		),
	];
	moment(
		"day-screen",
		None,
		panel,
		(0.0, 0.0, 0.0),
		&desk,
		&phone,
		570,
		scenery,
	)
}

// ------------------------------------------------------------------ night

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

/// Stars: small crosses at `points`, `size` across.
fn stars(w: f64, h: f64, points: &[(f64, f64)], size: f64, seed: i64) -> Prop {
	let half = size / 2.0;
	let shapes = points
		.iter()
		.flat_map(|&(x, y)| {
			[
				Shape::line((x - half, y), (x + half, y)),
				Shape::line((x, y - half), (x, y + half)),
			]
		})
		.collect();
	drawn(w, h, seed, vec![(cast::white(), false, shapes)])
}

/// Night: the page goes dark, a moon and stars come out, and the line
/// becomes a night's sleep until morning.
fn night() -> Element {
	let ink = theme::ink();
	let panel = Panel {
		desk: (1200.0, 560.0),
		phone: (390.0, 500.0),
	};
	let sleep = |points: &[(f64, f64)]| points.iter().map(|&(x, y)| go(x, y)).collect::<Vec<_>>();
	// Night falls as soon as the line leaves the darkened screen.
	let mut desk = vec![
		go(120.0, 0.0),
		marked(114.0, 40.0, Mark::Night),
		go(100.0, 170.0),
	];
	desk.extend(sleep(&[
		(140.0, 270.0),
		(200.0, 340.0),
		(250.0, 410.0),
		(300.0, 424.0),
		(350.0, 374.0),
		(400.0, 356.0),
		(450.0, 400.0),
		(500.0, 418.0),
		(540.0, 314.0),
		(580.0, 410.0),
		(660.0, 420.0),
		(720.0, 424.0),
		(780.0, 376.0),
		(840.0, 356.0),
		(900.0, 384.0),
		(960.0, 346.0),
		(1020.0, 326.0),
	]));
	desk.extend([
		marked(1080.0, 310.0, Mark::Wake),
		go(1150.0, 270.0),
		strand(1176.0, 450.0, 3),
		go(1176.0, 560.0),
	]);
	let mut phone = vec![
		go(14.0, 0.0),
		marked(14.0, 30.0, Mark::Night),
		go(24.0, 160.0),
	];
	phone.extend(sleep(&[
		(48.0, 220.0),
		(80.0, 290.0),
		(112.0, 320.0),
		(146.0, 292.0),
		(176.0, 310.0),
		(206.0, 236.0),
		(232.0, 310.0),
		(262.0, 324.0),
		(296.0, 300.0),
		(330.0, 284.0),
	]));
	phone.extend([
		marked(356.0, 276.0, Mark::Wake),
		go(380.0, 300.0),
		go(376.0, 400.0),
		go(330.0, 440.0),
		go(40.0, 452.0),
		strand(16.0, 476.0, 3),
		go(14.0, 500.0),
	]);
	let desk_stars = [
		(220.0, 40.0),
		(330.0, 120.0),
		(470.0, 220.0),
		(640.0, 40.0),
		(700.0, 200.0),
		(860.0, 100.0),
		(900.0, 250.0),
		(1120.0, 180.0),
		(60.0, 470.0),
		(400.0, 500.0),
		(760.0, 520.0),
	];
	let phone_stars = [
		(60.0, 24.0),
		(150.0, 10.0),
		(210.0, 90.0),
		(110.0, 150.0),
		(330.0, 130.0),
		(250.0, 170.0),
		(190.0, 420.0),
	];
	let moon = drawn(
		140.0,
		140.0,
		610,
		vec![(
			ink.skribble.marker(),
			true,
			vec![crescent(70.0, 70.0, 56.0)],
		)],
	);
	let dawn = drawn(
		240.0,
		120.0,
		612,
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
	);
	let horizon = |w: f64, h: f64, y: f64, seed: i64| {
		drawn(
			w,
			h,
			seed,
			vec![(
				ink.skribble.muted_ink(),
				false,
				vec![Shape::line((0.0, y), (w, y + 2.0))],
			)],
		)
	};
	let scenery = vec![
		panel
			.prop(
				stars(1200.0, 560.0, &desk_stars, 12.0, 614),
				Some(at(0.0, 0.0, 1.0)),
				None,
			)
			.data("sky", ""),
		panel
			.prop(
				stars(390.0, 500.0, &phone_stars, 10.0, 615),
				None,
				Some(at(0.0, 0.0, 1.0)),
			)
			.data("sky", ""),
		panel
			.prop(moon, Some(at(980.0, 24.0, 1.0)), Some(at(290.0, 4.0, 0.62)))
			.data("sky", ""),
		panel.pencil(
			horizon(1200.0, 560.0, 500.0, 616),
			Some(at(0.0, 0.0, 1.0)),
			None,
			(500, 880),
		),
		panel
			.pop(
				dawn,
				Some(at(960.0, 390.0, 1.0)),
				Some(at(250.0, 330.0, 0.5)),
				(500, 0),
			)
			.data("dawn", ""),
		panel.note("23:40", Some((150.0, 490.0)), Some((56.0, 378.0))),
		panel.note("7:05", Some((1050.0, 490.0)), Some((300.0, 378.0))),
	];
	View()
		.id("day-night-wrap")
		.child(View().id("night-wash").aria_hidden(true))
		.child(moment(
			"day-night",
			Some(3),
			panel,
			(380.0, 36.0, 440.0),
			&desk,
			&phone,
			620,
			scenery,
		))
}
