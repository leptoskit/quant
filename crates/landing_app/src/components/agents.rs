//! "You choose what each one sees": the strands leave the notebook and each
//! meets a switch on its way to an agent.
//!
//! Each switch is a native checkbox with the switch role, so it works by
//! keyboard and before hydration; the stylesheet does the rest. A strand
//! switched on runs through to the agent; a strand switched off stops at the
//! switch in a scribble. Nothing is readable by default, so only sleep starts
//! on.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Tone;

use crate::components::drawing::Canvas;
use crate::components::drawing::scrawl;
use crate::spine;
use crate::spine::Mark;
use crate::spine::Way;
use crate::theme;

/// The small drawing of one stream.
const ICON: Canvas = Canvas::new(40.0, 40.0);

/// The streams, in the order the day left them.
pub(crate) const STREAMS: [&str; 4] = ["Places", "Calls", "Screen", "Sleep"];

/// The one stream shared when the page loads.
const SHARED: usize = 3;

/// The section: the heading, a switch on each strand, and the agent.
#[component]
pub fn Agents() -> Element {
	let rows = STREAMS
		.iter()
		.enumerate()
		.map(|(index, name)| row(index, name))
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
				.child(Heading(2, "You choose what each one sees.").id("agents-title")),
		)
		.child(
			View()
				.id("agents-board")
				.child(
					View()
						.id("share-rows")
						.role(Role::List)
						.aria_label("What the agent may read")
						.children(rows),
				)
				.child(Agent()),
		)
}

/// One stream: its name, then its strand through a switch to the agent.
fn row(index: usize, name: &'static str) -> Element {
	let ink = theme::ink();
	let label = format!("share-{index}-label");
	let stream = u8::try_from(index).unwrap_or(0);
	let tail = |way: Way| spine::write_tails(&[(stream, vec![way])]);

	View()
		.id(format!("share-{index}-row"))
		.role(Role::ListItem)
		.child(Text(name).id(label.clone()))
		.child(
			View()
				.id(format!("share-{index}-line"))
				.child(
					View()
						.id(format!("share-{index}-in"))
						.aria_hidden(true)
						// The strand leaves the line a little above, to bend round into its row.
						.data(
							"spine",
							spine::write(&[Way::at(0, 500).by(-28, -34).mark(Mark::Peel(stream))]),
						)
						.data("tail", tail(Way::at(0, 500)))
						.children(icon(index, ink.skribble.ink(), 500)),
				)
				.child(
					View()
						.id(format!("share-{index}-switch"))
						.data("tail", tail(Way::at(500, 500).mark(Mark::Gate)))
						.child(Toggle(index))
						.child(
							Switch(index == SHARED)
								.id(format!("share-{index}"))
								.aria_labelled_by([label]),
						),
				)
				.child(
					View()
						.id(format!("share-{index}-out"))
						.aria_hidden(true)
						.data("tail", tail(Way::at(1000, 500)))
						.child(
							View()
								.id(format!("share-{index}-wire"))
								.data("line", "")
								.child(Canvas::new(160.0, 24.0).ink(
									580 + seed(index),
									ink.violet,
									vec![Shape::curve([
										(0.0, 12.0),
										(60.0, 8.0),
										(110.0, 16.0),
										(160.0, 12.0),
									])],
								)),
						)
						.child(View().id(format!("share-{index}-knot")).child(
							Canvas::new(48.0, 32.0).ink(
								560 + seed(index),
								ink.skribble.muted_ink(),
								scrawl(4.0, 2.0, 40.0, 28.0, 2),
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

/// The drawing of the stream at `index`, in `tone`.
fn icon(index: usize, tone: Tone, base: i64) -> Vec<Element> {
	let shapes = match index {
		// a map pin
		0 => {
			vec![
				Shape::linear_path([(11.0, 19.0), (20.0, 35.0), (29.0, 19.0)]),
				Shape::circle(20.0, 15.0, 19.0),
				Shape::circle(20.0, 15.0, 5.0),
			]
		}
		// a speech bubble
		1 => {
			vec![
				Shape::rounded_rectangle(5.0, 6.0, 30.0, 21.0, 6.0),
				Shape::linear_path([(12.0, 27.0), (9.0, 35.0), (19.0, 27.0)]),
			]
		}
		// a screen on its stand
		2 => {
			vec![
				Shape::rectangle(5.0, 7.0, 30.0, 20.0),
				Shape::line((20.0, 27.0), (20.0, 33.0)),
				Shape::line((12.0, 34.0), (28.0, 34.0)),
			]
		}
		// a crescent moon
		_ => {
			vec![
				Shape::arc(20.0, 20.0, 30.0, 30.0, 1.1, 5.2),
				Shape::curve([(27.0, 6.6), (18.0, 20.0), (27.0, 33.4)]),
			]
		}
	};
	vec![ICON.ink(base + seed(index), tone, shapes)]
}

/// A drawn switch: a track, and a knob the stylesheet slides across when
/// the checkbox over it is checked.
#[component]
fn Toggle(index: usize) -> Element {
	let ink = theme::ink();
	let canvas = Canvas::new(64.0, 36.0);

	View()
		.aria_hidden(true)
		.child(canvas.ink(
			590,
			ink.skribble.ink(),
			vec![Shape::rounded_rectangle(3.0, 5.0, 58.0, 26.0, 13.0)],
		))
		.child(
			View()
				.id(format!("share-{index}-knob"))
				.child(Canvas::new(22.0, 22.0).solid(
					591,
					ink.skribble.ink(),
					vec![Shape::circle(11.0, 11.0, 17.0)],
				)),
		)
}

/// The agent: an ink square with two eyes that follow the dot. With nothing
/// shared, it shrugs.
#[component]
fn Agent() -> Element {
	let ink = theme::ink();
	let canvas = Canvas::new(120.0, 110.0);
	let inputs = [260, 420, 580, 740];
	let tails = (0..4u8)
		.zip(inputs)
		.map(|(stream, y)| {
			(
				stream,
				vec![
					Way::at(0, y).by(-6, 0),
					Way::at(500, 1000).by(0, 8).mark(Mark::Braid),
				],
			)
		})
		.collect::<Vec<_>>();

	View()
		.id("agent")
		.aria_hidden(true)
		.data("tail", spine::write_tails(&tails))
		.child(canvas.ink(
			595,
			ink.skribble.ink(),
			vec![Shape::rounded_rectangle(10.0, 10.0, 100.0, 90.0, 14.0)],
		))
		.child(View().id("agent-eyes").child(canvas.solid(
			596,
			ink.skribble.ink(),
			vec![
				Shape::circle(44.0, 50.0, 13.0),
				Shape::circle(76.0, 50.0, 13.0),
			],
		)))
		.child(View().id("agent-shrug").child(canvas.ink(
			597,
			ink.skribble.ink(),
			vec![
				Shape::line((34.0, 52.0), (52.0, 50.0)),
				Shape::line((68.0, 50.0), (86.0, 52.0)),
				Shape::linear_path([(46.0, 78.0), (60.0, 74.0), (74.0, 78.0)]),
			],
		)))
		.child(Text("an agent").id("agent-name"))
}
