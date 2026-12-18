//! The cast the page shares with the film: the violet notebook with the mark
//! on its label and a coral lock, and the agent, a black sheet of paper with
//! a folded corner, big white eyes and small legs.
//!
//! Both are stacks of same-sized sketches. The agent's face is in layers the
//! stylesheet and the hydrator choose between: open eyes with pupils that
//! look about, happy eyes and a smile, and a shrug with heavy lids when it
//! is given nothing. The page draws several agents from the one drawing, so
//! its parts are named by `data-part`, never by id, and every copy is the
//! same markup.

use leptoskit::prelude::*;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Tone;
use leptoskit_skribble::colorway::Rgba;

use crate::components::Mark;
use crate::components::drawing::Canvas;
use crate::theme;

/// The agent's paper: black in daylight and at night.
const AGENT_INK: Tone = Tone::fixed(Rgba::new(0x1f, 0x1d, 0x1a, 0xff));

/// The whites of its eyes, and the notebook's label.
const WHITE: Tone = Tone::fixed(Rgba::new(0xff, 0xfd, 0xf6, 0xff));

/// The agent's sheet.
pub const AGENT: Canvas = Canvas::new(200.0, 232.0);

/// Where the agent's eyes sit on its sheet.
const EYES: [(f64, f64); 2] = [(70.0, 100.0), (132.0, 100.0)];

/// The agent: legs, body, and every face it can pull, stacked.
pub fn agent() -> Element {
	let ink = theme::ink();
	let body = vec![Shape::polygon([
		(20.0, 30.0),
		(150.0, 30.0),
		(180.0, 60.0),
		(180.0, 192.0),
		(20.0, 192.0),
	])];
	let fold = vec![Shape::polygon([
		(150.0, 30.0),
		(150.0, 60.0),
		(180.0, 60.0),
	])];
	let whites = EYES
		.iter()
		.map(|&(x, y)| Shape::circle(x, y, 48.0))
		.collect::<Vec<_>>();
	let pupils = EYES
		.iter()
		.map(|&(x, y)| Shape::circle(x, y + 2.0, 21.0))
		.collect::<Vec<_>>();
	let happy = EYES
		.iter()
		.map(|&(x, y)| Shape::arc(x, y + 8.0, 40.0, 34.0, 3.4, 6.0))
		.chain([Shape::arc(101.0, 140.0, 48.0, 34.0, 0.35, 2.8)])
		.collect::<Vec<_>>();
	let lids = EYES
		.iter()
		.map(|&(x, y)| {
			Shape::polygon([
				(x - 26.0, y - 28.0),
				(x + 26.0, y - 28.0),
				(x + 26.0, y - 2.0),
				(x - 26.0, y + 4.0),
			])
		})
		.collect::<Vec<_>>();

	View()
		.data("part", "figure")
		.aria_hidden(true)
		.child(View().data("part", "legs").child(AGENT.ink(
			601,
			ink.skribble.ink(),
			vec![
				Shape::linear_path([(72.0, 190.0), (70.0, 222.0), (52.0, 225.0)]),
				Shape::linear_path([(128.0, 190.0), (131.0, 222.0), (150.0, 225.0)]),
			],
		)))
		.child(View().data("part", "arms").child(AGENT.ink(
			602,
			ink.skribble.ink(),
			vec![
				Shape::linear_path([(22.0, 130.0), (6.0, 150.0), (4.0, 112.0)]),
				Shape::linear_path([(178.0, 130.0), (194.0, 150.0), (196.0, 112.0)]),
			],
		)))
		.child(
			View()
				.data("part", "body")
				.child(AGENT.solid(603, AGENT_INK, body.clone()))
				.child(AGENT.ink(604, ink.skribble.ink(), body))
				.child(AGENT.solid(605, WHITE, fold.clone()))
				.child(AGENT.ink(606, AGENT_INK, fold)),
		)
		.child(
			View()
				.data("part", "eyes")
				.child(AGENT.solid(607, WHITE, whites))
				.child(
					View()
						.data("part", "pupils")
						.child(AGENT.solid(608, AGENT_INK, pupils)),
				),
		)
		.child(
			View()
				.data("part", "lids")
				.child(AGENT.solid(609, AGENT_INK, lids)),
		)
		.child(View().data("part", "mouth").child(AGENT.ink(
			610,
			WHITE,
			vec![Shape::line((90.0, 152.0), (112.0, 152.0))],
		)))
		.child(
			View()
				.data("part", "happy")
				.child(AGENT.ink(611, WHITE, happy)),
		)
		.child(View().data("part", "frown").child(AGENT.ink(
			612,
			WHITE,
			vec![Shape::curve([
				(84.0, 156.0),
				(94.0, 148.0),
				(106.0, 156.0),
				(118.0, 149.0),
			])],
		)))
		.child(View().data("part", "sparks").child(AGENT.ink(
			613,
			ink.coral,
			vec![
				Shape::line((14.0, 24.0), (4.0, 8.0)),
				Shape::line((42.0, 18.0), (39.0, 2.0)),
				Shape::line((184.0, 22.0), (196.0, 6.0)),
			],
		)))
}

/// The closed notebook's sheet, portrait like the film's.
pub const BOOK: Canvas = Canvas::new(220.0, 280.0);

/// The notebook, closed, strapped and locked: violet, with whelmo's mark on
/// its label. `id` names it; its label's mark is drawn by [`Mark`].
pub fn notebook(id: &str, seed: i64) -> Element {
	let ink = theme::ink();
	let cover = vec![Shape::rounded_rectangle(10.0, 10.0, 192.0, 260.0, 10.0)];
	let mut pages = vec![Shape::rectangle(200.0, 18.0, 12.0, 244.0)];
	for row in 0..7 {
		let y = 40.0 + 32.0 * f64::from(row);
		pages.push(Shape::line((202.0, y), (211.0, y)));
	}
	View()
		.id(id)
		.aria_hidden(true)
		.child(BOOK.solid(seed, WHITE, pages.clone()))
		.child(BOOK.ink(seed + 1, ink.skribble.ink(), pages))
		.child(BOOK.solid(seed + 2, ink.violet, cover.clone()))
		.child(
			BOOK.ink(
				seed + 3,
				ink.skribble.ink(),
				cover
					.into_iter()
					.chain([Shape::line((40.0, 12.0), (40.0, 268.0))])
					.collect(),
			),
		)
		.child(BOOK.solid(
			seed + 4,
			WHITE,
			vec![Shape::rounded_rectangle(70.0, 40.0, 106.0, 92.0, 6.0)],
		))
		.child(BOOK.ink(
			seed + 5,
			ink.skribble.ink(),
			vec![Shape::rounded_rectangle(70.0, 40.0, 106.0, 92.0, 6.0)],
		))
		.child(View().data("part", "mark").child(Mark(64.0, 0)))
		.child(BOOK.solid(
			seed + 6,
			AGENT_INK,
			vec![Shape::rectangle(116.0, 172.0, 100.0, 34.0)],
		))
		.child(lock(BOOK, seed + 7, (128.0, 189.0), 1.0))
}

/// A coral padlock centred at `at` on `canvas`, `scale` times its usual
/// size: shackle, body and keyhole.
pub fn lock(canvas: Canvas, seed: i64, at: (f64, f64), scale: f64) -> Element {
	let ink = theme::ink();
	let (x, y) = at;
	let s = scale;
	View()
		.data("part", "lock")
		.child(View().data("part", "shackle").child(canvas.ink(
			seed,
			ink.skribble.ink(),
			vec![Shape::arc(
				x,
				y - 14.0 * s,
				30.0 * s,
				40.0 * s,
				std::f64::consts::PI,
				std::f64::consts::TAU,
			)],
		)))
		.child(canvas.solid(
			seed + 1,
			ink.coral,
			vec![Shape::rounded_rectangle(
				x - 22.0 * s,
				y - 14.0 * s,
				44.0 * s,
				36.0 * s,
				6.0 * s,
			)],
		))
		.child(canvas.solid(
			seed + 2,
			AGENT_INK,
			vec![
				Shape::circle(x, y + 1.0 * s, 9.0 * s),
				Shape::rectangle(x - 2.0 * s, y + 2.0 * s, 4.0 * s, 10.0 * s),
			],
		))
}

/// The agent's paper colour, for scenery that borrows it.
pub const fn paper_black() -> Tone {
	AGENT_INK
}

/// The label white, for scenery that borrows it.
pub const fn white() -> Tone {
	WHITE
}
