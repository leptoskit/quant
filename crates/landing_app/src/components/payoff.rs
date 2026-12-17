//! "Better decisions, from your own life": the strands the visitor let
//! through braid into one suggestion, and the line, jagged until then, runs
//! smooth and rises.
//!
//! The suggestion follows the switches. Each piece of advice names the
//! streams it needs, in order of preference, and the first whose streams are
//! all shared is the one shown: the stylesheet picks it, so it works before
//! hydration, and the hydrator reads it out in a polite live region. With
//! nothing shared, the agent has nothing to go on and says so.

use leptoskit::native::Live;
use leptoskit::native::Role;
use leptoskit::prelude::*;

use crate::components::drawing::Canvas;
use crate::components::drawing::line;
use crate::spine;
use crate::spine::Mark;
use crate::spine::Way;
use crate::theme;

/// The advice, best first: the streams each needs (by number: places,
/// calls, screen, sleep) and what the agent suggests. The last needs
/// nothing, so something always holds.
pub const ADVICE: [(&[usize], &str); 8] = [
	(&[1, 3], "Late calls cost you 40 min of sleep."),
	(&[2, 3], "Screens after 11 cost you sleep."),
	(&[0, 3], "You sleep deeper on days you walk."),
	(&[3], "You sleep best in bed by 11."),
	(&[1], "Your calls run long after four."),
	(&[2], "You focus best before lunch."),
	(&[0], "You walk most on Saturdays."),
	(&[], "Nothing shared. Nothing seen."),
];

/// The section.
#[component]
pub fn Payoff() -> Element {
	let advice = ADVICE
		.iter()
		.enumerate()
		.map(|(index, (_, said))| Text(*said).id(format!("say-{index}")))
		.collect::<Vec<_>>();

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
				.child(Heading(2, "Better decisions, from your own life.").id("payoff-title")),
		)
		.child(
			View()
				.id("say-bubble")
				.data(
					"tail",
					spine::write_tails(
						&(0..4u8)
							.map(|stream| (stream, vec![Way::at(500, 0).by(0, -4)]))
							.collect::<Vec<_>>(),
					),
				)
				.child(View().id("say").role(Role::Paragraph).children(advice))
				.child(Text("").id("say-live").aria_live(Live::Polite)),
		)
		.child(Path())
}

/// The waypoints of the line: jagged to the suggestion, then smooth and
/// rising. The rise written here is for every stream shared; the hydrator
/// scales it by the share of streams the visitor lets through.
fn route(arrive: i32) -> Vec<Way> {
	let mut ways = vec![Way::at(0, 150).by(-28, 0)];
	let jags = [
		(60, 560),
		(105, 260),
		(150, 640),
		(195, 330),
		(240, 700),
		(285, 380),
		(330, 640),
		(375, 300),
		(420, 600),
		(465, 420),
	];
	ways.extend(jags.iter().map(|&(x, y)| Way::at(x, y).mark(Mark::Corner)));
	ways.push(Way::at(arrive, 560).mark(Mark::Arrive));
	ways.extend(
		[(640, -30), (760, -90), (880, -150), (1000, -170)]
			.iter()
			.map(|&(x, rise)| Way::at(x, 560).by(0, rise).mark(Mark::Rise)),
	);
	ways
}

/// The line under the suggestion, drawn statically as sleep alone leaves it.
#[component]
fn Path() -> Element {
	let canvas = Canvas::new(1000.0, 200.0);
	// The suggestion's tail points at where the strands meet the line: just
	// inside its left edge beside the heading, and halfway across on phones.
	let ways = route(565);
	let shared = ways
		.iter()
		.map(|way| {
			match way.mark {
				Mark::Rise => {
					Way {
						dy: way.dy / 4,
						..*way
					}
				}
				_ => *way,
			}
		})
		.collect::<Vec<_>>();

	View()
		.id("payoff-line")
		.aria_hidden(true)
		.data("spine", spine::write(&ways))
		.data("spine-narrow", spine::write(&route(500)))
		.child(
			canvas
				.ink(
					760,
					theme::ink().violet,
					vec![line(canvas, &shared[1..], false)],
				)
				.data("line", ""),
		)
}
