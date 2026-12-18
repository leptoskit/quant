//! "You choose what each one sees": the notebook hands out one strand for
//! each stream, each strand runs through a switch that sits on it like a
//! valve, and the shared ones reach the agent, which says what it makes of
//! them.
//!
//! Each switch is a native checkbox with the switch role, so it works by
//! keyboard and before hydration; the stylesheet does the rest. A strand
//! switched on runs through to the agent; a strand switched off stops at its
//! switch in a scribble. With motion, the hydrator sends the stream's little
//! drawing along the strand into the agent when it is switched on, and the
//! agent looks, lights up, or shrugs when it has nothing. Nothing is
//! readable by default, so only sleep starts on.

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

/// The streams shared when the page loads: calls and sleep.
const SHARED: [usize; 2] = [1, 3];

/// Where each row's strand runs, as a share of the notebook's height on
/// wide screens: the rows are as tall as the notebook.
const ROW_LINE: [i32; 4] = [180, 430, 680, 930];

/// The section: the heading, then the notebook, the strands through their
/// switches, the agent, and what it says.
#[component]
pub fn Agents() -> Element {
	let rows = STREAMS
		.iter()
		.enumerate()
		.map(|(index, name)| row(index, name))
		.collect::<Vec<_>>();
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
				.child(
					View()
						.id("share-rows")
						.role(Role::List)
						.aria_label("What the agent may read")
						.children(rows),
				)
				.child(Agent())
				.child(Suggestion())
				.children(tokens)
				// What the agent sends on into tomorrow.
				.children((0..STREAMS.len()).map(spark).collect::<Vec<_>>()),
		)
}

/// The notebook the strands come out of. On wide screens the line runs
/// down through it and the strands leave its side, one for each row; on
/// phones it passes through from the rail and the strands follow the line
/// down to their rows.
#[component]
fn Book() -> Element {
	let mut desk = vec![
		Way::at(500, 0).by(0, -36),
		Way::at(500, 0).by(0, 10).mark(Mark::Ready),
		Way::at(500, 60).mark(Mark::Emerge),
	];
	for (stream, y) in (0..4u8).zip(ROW_LINE) {
		desk.push(Way::at(500, y - 100).mark(Mark::Peel(stream)));
	}
	desk.push(Way::at(500, 1000).by(0, 30));
	let narrow = [
		Way::at(0, 0).by(-26, -40),
		Way::at(500, 0).by(0, -10).mark(Mark::Ready),
		Way::at(500, 400).mark(Mark::Emerge),
		Way::at(500, 1000).by(0, 10),
		Way::at(0, 1000).by(-26, 40),
	];
	View()
		.id("agents-book")
		.data("spine", spine::write(&desk))
		.data("spine-narrow", spine::write(&narrow))
		.child(cast::notebook("agents-notebook", 740))
}

/// One stream: its name and drawing just above its strand, then the strand
/// through a switch on its way to the agent.
fn row(index: usize, name: &'static str) -> Element {
	let ink = theme::ink();
	let label = format!("share-{index}-label");
	let stream = u8::try_from(index).unwrap_or(0);
	let tail = |ways: &[Way]| spine::write_tails(&[(stream, ways.to_vec())]);

	View()
		.id(format!("share-{index}-row"))
		.role(Role::ListItem)
		.child(
			View()
				.id(format!("share-{index}-tag"))
				.child(
					View()
						.id(format!("share-{index}-icon"))
						.aria_hidden(true)
						.children(icon(index, ink.skribble.ink(), 500)),
				)
				.child(Text(name).id(label.clone())),
		)
		.child(
			View()
				.id(format!("share-{index}-line"))
				// On phones the strand leaves the rail here.
				.data("spine", "")
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 500).by(-26, -30).mark(Mark::Peel(stream))]),
				)
				.data("tail", tail(&[Way::at(0, 500)]))
				.child(
					View()
						.id(format!("share-{index}-switch"))
						.data("tail", tail(&[Way::at(500, 500).mark(Mark::Gate)]))
						.child(Toggle(index))
						.child(
							Switch(SHARED.contains(&index))
								.id(format!("share-{index}"))
								.aria_labelled_by([label]),
						),
				)
				.child(
					View()
						.id(format!("share-{index}-out"))
						.aria_hidden(true)
						.data("tail", tail(&[Way::at(1000, 500)]))
						.child(
							View()
								.id(format!("share-{index}-wire"))
								.data("line", "")
								.child(Canvas::new(160.0, 24.0).ink(
									580 + seed(index),
									ink.violet,
									vec![Shape::curve([
										(0.0, 12.0),
										(60.0, 9.0),
										(110.0, 15.0),
										(160.0, 12.0),
									])],
								)),
						)
						.child(View().id(format!("share-{index}-knot")).child(
							Canvas::new(56.0, 40.0).ink(
								560 + seed(index),
								ink.skribble.muted_ink(),
								scrawl(4.0, 4.0, 48.0, 32.0, 2),
							),
						)),
				),
		)
		.child(Text(format!("{name}: the agent can read it.")).id(format!("share-{index}-yes")))
		.child(Text(format!("{name}: the agent sees nothing.")).id(format!("share-{index}-no")))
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
/// and a knob the stylesheet slides across when the checkbox over it is
/// checked.
#[component]
fn Toggle(index: usize) -> Element {
	let ink = theme::ink();
	let canvas = Canvas::new(88.0, 48.0);

	View()
		.aria_hidden(true)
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

/// The agent, with a way in for each strand on its side, and the strands
/// leaving from its feet for what it says.
#[component]
fn Agent() -> Element {
	let inputs = [420, 520, 620, 720];
	let tails = (0..4u8)
		.zip(inputs)
		.map(|(stream, y)| {
			(
				stream,
				vec![Way::at(100, y), Way::at(500, 830).mark(Mark::Braid)],
			)
		})
		.collect::<Vec<_>>();

	View()
		.id("agent")
		.data("tail", spine::write_tails(&tails))
		.child(cast::agent())
}
