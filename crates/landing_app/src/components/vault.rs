//! "Locked, on your devices": the day's strands wind into the notebook,
//! and it closes, straps and locks.
//!
//! The server draws the notebook shut. The hydrator opens it, and closes it
//! again as the dot passes: the cover (`#vault-cover`) turns on the spine,
//! showing its inside page until it passes upright and its violet face with
//! the mark after; then the strap draws across and the coral lock clicks
//! shut with a small bounce.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::Shape;

use crate::components::Mark;
use crate::components::Para;
use crate::components::cast;
use crate::components::drawing::Canvas;
use crate::components::drawing::line;
use crate::components::drawing::scrawl;
use crate::spine;
use crate::spine::Mark as Meaning;
use crate::spine::Way;
use crate::theme;

/// The open notebook's sheet: two pages side by side, the spine at 320.
const SHEET: Canvas = Canvas::new(640.0, 420.0);

/// The section: the words, and the notebook.
#[component]
pub fn Vault() -> Element {
	View()
		.id("vault")
		.role(Role::Region)
		.aria_label("Locked, on your devices.")
		.child(
			View()
				.id("vault-words")
				.data("spine", "")
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, -8), Way::at(0, 1000).by(-26, 0)]),
				)
				.child(Heading(2, "Locked, on your devices.").id("vault-title"))
				.child(Para("Encrypted on your machine. No server holds the key."))
				.child(
					Pressable("How privacy works")
						.id("vault-privacy")
						.accessibility_label("How privacy works")
						.href("/privacy")
						.child(Text("How privacy works")),
				),
		)
		.child(Notebook())
}

/// A point on the open notebook's sheet.
fn on(x: f64, y: f64) -> Way {
	Way::on(640.0, 420.0, x, y)
}

/// The line's way onto the right-hand page, round and in, and out at the
/// foot, on wide screens: it arrives from the top right.
fn route() -> Vec<Way> {
	vec![
		on(610.0, 0.0).by(0, -40),
		on(590.0, 50.0),
		on(470.0, 70.0),
		on(370.0, 110.0),
		on(360.0, 230.0),
		on(430.0, 320.0),
		on(550.0, 300.0),
		on(570.0, 190.0),
		on(500.0, 130.0),
		on(420.0, 170.0),
		on(440.0, 230.0).mark(Meaning::Merge),
		on(500.0, 250.0),
		on(520.0, 340.0),
		on(470.0, 420.0).by(0, 36),
	]
}

/// The same on phones: in from the rail on the left, and back to it.
fn route_narrow() -> Vec<Way> {
	let mut ways = vec![
		on(0.0, 0.0).by(-26, -30),
		on(0.0, 60.0).by(-26, 0),
		on(160.0, 50.0),
		on(330.0, 60.0),
	];
	ways.extend(route()[3..13].iter().copied());
	ways.extend([on(300.0, 420.0).by(0, 30), on(0.0, 420.0).by(-26, 60)]);
	ways
}

/// The open notebook. The cover is the left page: it turns over the right
/// one, and its back is the notebook's violet face.
#[component]
fn Notebook() -> Element {
	let ink = theme::ink();
	let ways = route();
	let ruled = |left: f64| {
		let mut lines = vec![Shape::rectangle(left, 22.0, 296.0, 376.0)];
		for row in 0..10 {
			let y = 62.0 + 32.0 * f64::from(row);
			lines.push(Shape::line((left + 20.0, y), (left + 276.0, y + 1.0)));
		}
		lines
	};
	// The face, drawn mirrored on the left half so that it reads true once
	// the cover has turned over onto the right.
	let mirror = |x: f64| 640.0 - x;
	let face = vec![Shape::rounded_rectangle(
		mirror(632.0),
		8.0,
		312.0,
		404.0,
		12.0,
	)];
	let label = Shape::rounded_rectangle(mirror(574.0), 56.0, 180.0, 116.0, 8.0);
	let mut noise = scrawl(10.0, 6.0, 90.0, 36.0, 2);
	noise.extend(scrawl(540.0, 384.0, 90.0, 30.0, 1));

	View()
		.id("vault-book")
		.role(Role::Img)
		.aria_label(
			"Illustration: the day's strands wind into an open violet notebook, which closes, \
			 straps shut and locks with a coral padlock.",
		)
		.data("spine", spine::write(&ways))
		.data("spine-narrow", spine::write(&route_narrow()))
		.child(SHEET.ink(700, ink.skribble.muted_ink(), noise))
		.child(SHEET.solid(
			701,
			ink.violet,
			vec![Shape::rounded_rectangle(8.0, 8.0, 624.0, 404.0, 12.0)],
		))
		.child(SHEET.ink(
			702,
			ink.skribble.ink(),
			vec![Shape::rounded_rectangle(8.0, 8.0, 624.0, 404.0, 12.0)],
		))
		.child(SHEET.solid(
			703,
			ink.skribble.paper(),
			vec![Shape::rectangle(322.0, 22.0, 296.0, 376.0)],
		))
		.child(SHEET.ink(704, ink.skribble.muted_ink(), ruled(322.0)))
		.child(
			SHEET
				.ink(
					705,
					ink.violet,
					vec![line(SHEET, &ways[1..ways.len() - 1], true)],
				)
				.data("line", ""),
		)
		.child(
			View()
				.id("vault-cover")
				.child(
					View()
						.id("vault-inside")
						.child(SHEET.solid(
							706,
							ink.skribble.paper(),
							vec![Shape::rectangle(22.0, 22.0, 296.0, 376.0)],
						))
						.child(SHEET.ink(707, ink.skribble.muted_ink(), ruled(22.0))),
				)
				.child(
					View()
						.id("vault-face")
						.child(SHEET.solid(708, ink.violet, face.clone()))
						.child(
							SHEET.ink(
								709,
								ink.skribble.ink(),
								face.into_iter()
									.chain([Shape::line(
										(mirror(360.0), 10.0),
										(mirror(360.0), 410.0),
									)])
									.collect(),
							),
						)
						.child(SHEET.solid(710, cast::white(), vec![label.clone()]))
						.child(SHEET.ink(711, ink.skribble.ink(), vec![label]))
						.child(View().id("vault-mark").child(Mark(96.0, 0))),
				),
		)
		.child(View().id("vault-strap").child(SHEET.solid(
			712,
			cast::paper_black(),
			vec![Shape::rectangle(500.0, 252.0, 140.0, 44.0)],
		)))
		.child(
			View()
				.id("vault-lock")
				.child(cast::lock(SHEET, 714, (510.0, 274.0), 1.5)),
		)
}
