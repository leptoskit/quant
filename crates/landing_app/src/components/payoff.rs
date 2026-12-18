//! "Better decisions, from your own life": the agent's suggestion, and the
//! line that leaves it, jagged, and smooths out and rises across the whole
//! page by as much as the visitor shares.
//!
//! The suggestion follows the switches. There is one piece of advice for
//! each choice of streams, so every flip changes it: the stylesheet picks
//! the one whose streams are exactly those shared, so it works before
//! hydration, and the hydrator reads it out in a polite live region. With
//! nothing shared, the agent has nothing to go on and says so.

use leptoskit::native::Live;
use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::Shape;

use crate::components::drawing::Canvas;
use crate::spine;
use crate::spine::Mark;
use crate::spine::Way;
use crate::theme;

/// The advice, one for every choice of streams (by number: places, calls,
/// screen, sleep), the most streams first, and what the agent suggests from
/// them. The last needs nothing, so something always holds, and every flip
/// of a switch changes what it says.
pub const ADVICE: [(&[usize], &str); 16] = [
	(
		&[0, 1, 2, 3],
		"Walk after late calls, and screens off by 11.",
	),
	(&[0, 1, 3], "A walk after late calls wins back your sleep."),
	(
		&[1, 2, 3],
		"Late calls and screens cost you an hour of sleep.",
	),
	(&[0, 2, 3], "Walk more, screen less: you sleep deeper."),
	(&[0, 1, 2], "Your calls run shorter on days you walk."),
	(&[1, 3], "Late calls cost you 40 min of sleep."),
	(&[2, 3], "Screens after 11 cost you sleep."),
	(&[0, 3], "You sleep deeper on days you walk."),
	(&[1, 2], "You focus best before your first call."),
	(&[0, 2], "A walk at lunch cuts your screen time."),
	(&[0, 1], "Your best calls come after a walk."),
	(&[3], "Lights out by 11 suits you."),
	(&[1], "Your calls run long after four."),
	(&[2], "You focus best before lunch."),
	(&[0], "You walk most on Saturdays."),
	(&[], "Nothing shared. Nothing seen."),
];

/// What the agent says: one piece of advice, in a speech bubble under it.
/// The strands it was given braid into the bubble from above, and the line
/// leaves from its foot for the rest of the page.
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

/// The section: the heading, then the line, the width of the page.
#[component]
pub fn Payoff() -> Element {
	View()
		.id("payoff")
		.role(Role::Region)
		.aria_label("Better decisions, from your own life.")
		.child(
			View()
				.id("payoff-head")
				.data(
					"spine",
					spine::write(&[Way::at(0, 0).by(-28, 0), Way::at(0, 1000).by(-28, 0)]),
				)
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, 0), Way::at(0, 1000).by(-26, 0)]),
				)
				.child(Heading(2, "Better decisions, from your own life.").id("payoff-title")),
		)
		.child(Path())
}

/// The rising line's points: across from `left`, flat at `flat` with
/// `jag` pixels of jaggedness when nothing is shared, and `rise` pixels
/// higher at the far end when everything is.
fn route(left: i32, flat: i32, jag: f64, rise: f64, count: i32) -> Vec<Way> {
	(0..=count)
		.map(|step| {
			let x = left + (980 - left) * step / count;
			let along = f64::from(step) / f64::from(count);
			let up = along * along * (3.0 - 2.0 * along);
			let sign = if step % 2 == 0 { 1.0 } else { -1.0 };
			// Rounded to whole pixels: the format keeps integers.
			#[allow(clippy::cast_possible_truncation)]
			let way = Way::at(x, flat)
				.by((sign * jag) as i32, (-rise * up.powf(1.4)) as i32)
				.mark(Mark::Rise);
			way
		})
		.collect()
}

/// The line under the heading, the width of the page, drawn statically as
/// the two streams shared on load leave it.
#[component]
fn Path() -> Element {
	let canvas = Canvas::new(1000.0, 400.0);
	let desk = route(170, 860, 38.0, 300.0, 18);
	let narrow = route(36, 880, 22.0, 190.0, 10);
	// What the hydrator draws with two streams of four shared.
	let shared = desk
		.iter()
		.map(|way| {
			let along = f64::from(way.x) / 1000.0;
			let smooth = 1.0 - 0.5 * (along * 1.25).min(1.0);
			(
				f64::from(way.x),
				f64::from(way.y) * 0.4 + f64::from(way.dx) * smooth * 1.0 + f64::from(way.dy) * 0.5,
			)
		})
		.collect::<Vec<_>>();

	View()
		.id("payoff-line")
		.aria_hidden(true)
		.data("spine", spine::write(&desk))
		.data("spine-narrow", spine::write(&narrow))
		.child(
			canvas
				.ink(760, theme::ink().violet, vec![Shape::linear_path(shared)])
				.data("line", ""),
		)
}
