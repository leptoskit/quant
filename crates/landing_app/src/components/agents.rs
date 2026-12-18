//! "You choose what each one sees": the notebook hands out one strand for
//! each stream, each strand runs through a switch that sits on it like a
//! valve, and from there it fans out to the agents that may read it: three
//! of them, a coach, a planner and a writer, each with grants of its own.
//!
//! Every agent's choice is native form state, so the scene works by
//! keyboard and before hydration, and the stylesheet does the rest: each
//! agent is a radio button the size of its drawing (tap it to pick it), and
//! owns four switches, of which only the picked agent's show, on the
//! strands. The radio and its four switches are siblings, so `:checked ~`
//! reads the picked agent's grant for a stream with one selector, whoever
//! is picked. The fan is drawn by the stylesheet too: one wire from each
//! stream to each agent that has it, the picked agent's in bold.
//!
//! With motion, the hydrator sends a stream's little drawing along its
//! strand into the picked agent when it is switched on, and the agent looks
//! and lights up; an agent given nothing sits in the dark and shrugs.

use leptoskit::native::RadioGroup;
use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Tone;

use crate::components::Suggestion;
use crate::components::cast;
use crate::components::drawing::Canvas;
use crate::components::drawing::scrawl;
use crate::components::spark;
use crate::spine;
use crate::spine::Mark;
use crate::spine::Way;
use crate::theme;

/// The small drawing of one stream.
const ICON: Canvas = Canvas::new(48.0, 48.0);

/// The streams, in the order the day left them.
pub(crate) const STREAMS: [&str; 4] = ["Places", "Calls", "Screen", "Sleep"];

/// The agents, by the job each does for you.
pub(crate) const ROLES: [&str; 3] = ["coach", "planner", "writer"];

/// What each agent may read when the page loads: the coach your places and
/// your sleep, the planner your calls, and the writer nothing at all.
pub(crate) const GRANTS: [[bool; 4]; 3] = [
	[true, false, false, true],
	[false, true, false, false],
	[false, false, false, false],
];

/// The notebook's width and height on wide screens, in pixels: smaller
/// than the agents' column is tall, so the agents lead the scene.
const BOOK: (f64, f64) = (200.0, 200.0 * 280.0 / 220.0);

/// On wide screens the board is 24 even tracks tall: each stream's row
/// takes five, the first twenty, and each agent eight.
const TRACK: f64 = 20.5;

/// Where a stream's strand runs on wide screens, in pixels from the top of
/// the board: three fifths of the way down its row.
fn strand_y(stream: u8) -> f64 {
	TRACK * (5.0 * f64::from(stream) + 3.0)
}

/// The section: the heading, then the notebook, the strands through their
/// switches, the agents, and what the picked one says.
#[component]
pub fn Agents() -> Element {
	let rows = STREAMS
		.iter()
		.enumerate()
		.map(|(index, name)| row(index, name))
		.collect::<Vec<_>>();
	let crew = (0..ROLES.len()).map(member).collect::<Vec<_>>();
	let tokens = (0..STREAMS.len())
		.map(|index| {
			View()
				.id(format!("share-{index}-token"))
				.aria_hidden(true)
				.children(icon(index, theme::ink().violet, 640))
		})
		.collect::<Vec<_>>();

	View()
		.id("agents")
		.role(Role::Region)
		.aria_label("You choose what each one sees.")
		.child(
			View()
				.id("agents-head")
				.data(
					"spine",
					spine::write(&[Way::at(0, 0).by(-28, 0), Way::at(0, 1000).by(-28, 0)]),
				)
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, 0), Way::at(0, 1000).by(-26, 0)]),
				)
				.child(Heading(2, "You choose what each one sees.").id("agents-title")),
		)
		.child(
			View()
				.id("agents-board")
				.child(Book())
				.child(View().id("share-rows").aria_hidden(true).children(rows))
				.children(crew)
				.child(Suggestion())
				.children(tokens)
				// What the speaking agent sends on into tomorrow.
				.children((0..STREAMS.len()).map(spark).collect::<Vec<_>>()),
		)
}

/// The notebook the strands come out of. On wide screens the line runs
/// down through it and the strands leave its side, one for each row; on
/// phones it passes through from the rail, and the strands follow the line
/// down the rail and turn off along the top of the switches, each to its
/// own.
#[component]
fn Book() -> Element {
	let mut desk = vec![
		Way::at(500, 0).by(0, -36),
		Way::at(500, 0).by(0, 10).mark(Mark::Ready),
		Way::at(500, 60).mark(Mark::Emerge),
	];
	let mut last = 0;
	for stream in 0..4u8 {
		// Peeled just above its row, so it bends round into it.
		let at = thousandths((strand_y(stream) - 30.0) / BOOK.1);
		desk.push(Way::at(500, at).mark(Mark::Peel(stream)));
		last = at;
	}
	desk.push(Way::at(500, last.max(1000)).by(0, 30));
	// On phones the line leaves the notebook low on its left, in an easy S
	// to the rail, with the strands in order on its inner side (places
	// nearest the rail). Each strand runs on down the rail to its own bus
	// along the top of the switches, places' lowest and sleep's highest, so
	// they step off one inside another and none crosses another.
	let mut narrow = vec![
		Way::at(0, 0).by(-26, -40),
		Way::at(500, 0).by(0, -10).mark(Mark::Ready),
		Way::at(500, 400).mark(Mark::Emerge),
		Way::at(220, 820),
		Way::at(220, 1000).by(0, 8),
		Way::at(0, 1000).by(-26, 50),
	];
	for stream in 0..4u8 {
		let below = 56 + 6 * i32::from(stream);
		narrow.push(Way::at(0, 1000).by(-26, below).mark(Mark::Peel(stream)));
	}
	View()
		.id("agents-book")
		.data("spine", spine::write(&desk))
		.data("spine-narrow", spine::write(&narrow))
		.child(cast::notebook("agents-notebook", 740))
}

/// `share` in whole thousandths.
fn thousandths(share: f64) -> i32 {
	// A share of a box a few times its size at most.
	#[allow(clippy::cast_possible_truncation)]
	let value = (share * 1000.0).round() as i32;
	value
}

/// One stream: its name and drawing, then its strand through the switch
/// that shows the picked agent's grant, to where it fans out.
fn row(index: usize, name: &'static str) -> Element {
	let ink = theme::ink();
	let stream = u8::try_from(index).unwrap_or(0);
	let tail = |ways: &[Way]| spine::write_tails(&[(stream, ways.to_vec())]);
	// On phones the strand runs along the top of the switches, the first
	// stream's lowest, and turns down into its own.
	let bus = 20 - 5 * i32::from(stream);

	View()
		.id(format!("share-{index}-row"))
		.child(
			View()
				.id(format!("share-{index}-tag"))
				.child(View().id(format!("share-{index}-icon")).children(icon(
					index,
					ink.skribble.ink(),
					500,
				)))
				.child(Text(name).id(format!("share-{index}-label"))),
		)
		.child(
			View()
				.id(format!("share-{index}-line"))
				.data("tail", tail(&[Way::at(0, 500)]))
				.data(
					"tail-narrow",
					tail(&[
						Way::at(500, 0).by(-14, bus),
						Way::at(500, 0).by(0, bus + 14),
					]),
				)
				.child(
					View()
						.id(format!("share-{index}-switch"))
						.data("tail", tail(&[Way::at(500, 500).mark(Mark::Gate)]))
						.child(Toggle(index)),
				)
				// Without script, the strand on from the switch to the fan.
				.child(
					View()
						.id(format!("share-{index}-out"))
						.data("line", "")
						.data("tail", tail(&[Way::at(1000, 500)]))
						.data("tail-narrow", tail(&[Way::at(500, 1000)])),
				)
				// Nobody reads it: the strand stops in a scribble.
				.child(View().id(format!("share-{index}-knot")).child(
					Canvas::new(56.0, 40.0).ink(
						560 + seed(index),
						ink.skribble.muted_ink(),
						scrawl(4.0, 4.0, 48.0, 32.0, 2),
					),
				)),
		)
}

/// One agent: its radio, its four switches, the wires that bring it what
/// it may read, and its drawing with its name under it. The radio covers
/// the drawing, so tapping the agent picks it.
fn member(agent: usize) -> Element {
	let role = ROLES[agent];
	let name = format!("agent-{agent}-name");
	let group = RadioGroup::new("agent").expect("a short, plain group name");
	let pick = Radio(group, agent == 0)
		.id(format!("pick-{agent}"))
		.name("agent")
		.value(role)
		.data("p", "")
		.aria_labelled_by([name.clone()]);
	let grants = STREAMS
		.iter()
		.enumerate()
		.map(|(stream, label)| {
			Switch(GRANTS[agent][stream])
				.id(format!("grant-{agent}-{stream}"))
				.data("s", stream.to_string())
				.aria_label(format!("{label}, for the {role}"))
		})
		.collect::<Vec<_>>();
	let wires = (0..STREAMS.len())
		.map(|stream| wire(agent, stream))
		.collect::<Vec<_>>();

	View()
		.id(format!("crew-{agent}"))
		.child(pick)
		.children(grants)
		.children(wires)
		.child(
			View()
				.id(format!("agent-{agent}"))
				.data("agent", "")
				.child(
					View()
						.data("part", "art")
						.aria_hidden(true)
						.child(cast::agent())
						.children(prop(agent)),
				)
				.child(Text(role).id(name)),
		)
}

/// The wire that brings `stream` to `agent`, drawn by the stylesheet round
/// two bends from the stream's switch to the agent's side (on phones, from
/// under the switch down to the agent's head). It notes which way it bends:
/// up to an agent higher than the strand, or left to one further left.
fn wire(agent: usize, stream: usize) -> Element {
	let (a, s) = (
		f64::from(u8::try_from(agent).unwrap_or(0)),
		f64::from(u8::try_from(stream).unwrap_or(0)),
	);
	let wide_up = 8.0 * a + 4.0 < 5.0 * s + 3.0;
	let narrow_left = 4.0 * a + 2.0 < 3.0 * s + 1.5;
	let mut wire = View()
		.id(format!("wire-{agent}-{stream}"))
		.data("w", stream.to_string())
		.aria_hidden(true);
	if wide_up {
		wire = wire.data("up", "");
	}
	if narrow_left {
		wire = wire.data("left", "");
	}
	wire
}

/// What tells each agent apart, on its own sheet over the agent's: the
/// coach's cap and whistle, the planner's calendar, the writer's pencil.
fn prop(agent: usize) -> Vec<Element> {
	let ink = theme::ink();
	let sheet = cast::AGENT;
	match agent {
		0 => {
			let cap = vec![Shape::polygon([
				(30.0, 32.0),
				(36.0, 12.0),
				(60.0, 2.0),
				(92.0, 2.0),
				(114.0, 14.0),
				(120.0, 32.0),
			])];
			let brim = vec![Shape::polygon([
				(6.0, 34.0),
				(30.0, 26.0),
				(120.0, 28.0),
				(120.0, 36.0),
				(10.0, 40.0),
			])];
			vec![
				sheet.solid(620, ink.coral, cap.clone()),
				sheet.ink(621, ink.skribble.ink(), cap),
				sheet.solid(622, ink.coral, brim.clone()),
				sheet.ink(623, ink.skribble.ink(), brim),
				sheet.ink(
					624,
					cast::white(),
					vec![
						Shape::curve([(70.0, 192.0), (84.0, 172.0), (98.0, 168.0)]),
						Shape::rounded_rectangle(96.0, 160.0, 26.0, 14.0, 6.0),
					],
				),
			]
		}
		1 => {
			let page = vec![Shape::rounded_rectangle(150.0, 126.0, 46.0, 52.0, 4.0)];
			let mut lines = vec![Shape::line((150.0, 140.0), (196.0, 140.0))];
			for x in [161.0, 173.0, 185.0] {
				lines.push(Shape::line((x, 144.0), (x, 174.0)));
			}
			lines.push(Shape::line((150.0, 157.0), (196.0, 157.0)));
			lines.push(Shape::line((160.0, 120.0), (160.0, 132.0)));
			lines.push(Shape::line((186.0, 120.0), (186.0, 132.0)));
			vec![
				sheet.solid(630, cast::white(), page.clone()),
				sheet.ink(631, ink.skribble.ink(), page),
				sheet.ink(632, ink.skribble.ink(), lines),
				sheet.solid(633, ink.coral, vec![Shape::circle(179.0, 166.0, 9.0)]),
			]
		}
		_ => {
			let pencil = vec![Shape::polygon([
				(150.0, 56.0),
				(186.0, 8.0),
				(196.0, 16.0),
				(160.0, 64.0),
			])];
			vec![
				sheet.solid(640, ink.skribble.marker(), pencil.clone()),
				sheet.ink(641, ink.skribble.ink(), pencil),
				sheet.solid(
					642,
					ink.skribble.ink(),
					vec![Shape::polygon([
						(150.0, 56.0),
						(160.0, 64.0),
						(146.0, 72.0),
					])],
				),
			]
		}
	}
}

/// A small seed offset for the stream at `index`.
fn seed(index: usize) -> i64 {
	i64::try_from(index).unwrap_or(0)
}

/// The drawing of the stream at `index`, in `tone`: a route with a pin, a
/// speech bubble, a screen, and a moon over a sleep wave.
fn icon(index: usize, tone: Tone, base: i64) -> Vec<Element> {
	let ink = theme::ink();
	let shapes = match index {
		0 => {
			vec![
				Shape::curve([(4.0, 40.0), (14.0, 30.0), (26.0, 38.0), (40.0, 26.0)]),
				Shape::circle(30.0, 13.0, 16.0),
				Shape::linear_path([(23.0, 17.0), (30.0, 30.0), (37.0, 17.0)]),
			]
		}
		1 => {
			vec![
				Shape::rounded_rectangle(4.0, 6.0, 40.0, 26.0, 8.0),
				Shape::linear_path([(12.0, 32.0), (10.0, 42.0), (22.0, 32.0)]),
				Shape::line((12.0, 15.0), (36.0, 15.0)),
				Shape::line((12.0, 23.0), (28.0, 23.0)),
			]
		}
		2 => {
			vec![
				Shape::rectangle(4.0, 6.0, 40.0, 28.0),
				Shape::line((24.0, 34.0), (24.0, 41.0)),
				Shape::line((14.0, 42.0), (34.0, 42.0)),
				Shape::line((11.0, 15.0), (33.0, 15.0)),
				Shape::line((11.0, 23.0), (27.0, 23.0)),
			]
		}
		_ => {
			vec![
				Shape::arc(16.0, 14.0, 20.0, 20.0, 1.1, 5.2),
				Shape::curve([(21.0, 5.5), (15.0, 14.0), (21.0, 22.5)]),
				Shape::curve([
					(4.0, 36.0),
					(12.0, 30.0),
					(20.0, 40.0),
					(28.0, 32.0),
					(36.0, 40.0),
					(44.0, 34.0),
				]),
			]
		}
	};
	let mut layers = vec![ICON.ink(base + seed(index), tone, shapes)];
	if index == 0 {
		layers.push(ICON.solid(base + 9, ink.coral, vec![Shape::circle(30.0, 13.0, 7.0)]));
	}
	layers
}

/// A drawn switch, big enough to sit on its strand like a valve: a track,
/// and a knob the stylesheet slides across when the picked agent's switch
/// for the stream is on.
#[component]
fn Toggle(index: usize) -> Element {
	let ink = theme::ink();
	let canvas = Canvas::new(88.0, 48.0);

	View()
		.child(canvas.solid(
			589,
			ink.skribble.paper(),
			vec![Shape::rounded_rectangle(3.0, 4.0, 82.0, 40.0, 20.0)],
		))
		.child(canvas.ink(
			590,
			ink.skribble.ink(),
			vec![Shape::rounded_rectangle(3.0, 4.0, 82.0, 40.0, 20.0)],
		))
		.child(
			View()
				.id(format!("share-{index}-knob"))
				.child(Canvas::new(32.0, 32.0).solid(
					591,
					ink.skribble.ink(),
					vec![Shape::circle(16.0, 16.0, 28.0)],
				)),
		)
}
