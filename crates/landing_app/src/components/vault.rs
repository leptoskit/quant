//! "Locked, on your devices": the day's strands wind into the notebook, and
//! it closes, straps and locks.
//!
//! The server draws the notebook shut. The hydrator opens it and closes it
//! again as the dot passes, by turning the cover on its spine
//! (`#vault-cover`), then dropping the strap and the lock.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::Shape;

use crate::components::Para;
use crate::components::drawing::Canvas;
use crate::components::drawing::line;
use crate::components::drawing::scrawl;
use crate::spine;
use crate::spine::Mark;
use crate::spine::Way;
use crate::theme;

/// The notebook's sheet.
const SHEET: Canvas = Canvas::new(640.0, 400.0);

/// The section: the notebook, and a dozen words.
#[component]
pub fn Vault() -> Element {
	View()
		.id("vault")
		.role(Role::Region)
		.aria_label("Locked, on your devices.")
		.child(Notebook())
		.child(
			View()
				.id("vault-words")
				.data("spine", "")
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, -8), Way::at(0, 1000).by(-26, 0)]),
				)
				.child(Heading(2, "Locked, on your devices.").id("vault-title"))
				.child(Para(
					"An encrypted vault on your machine. No server holds the key.",
				))
				.child(
					Pressable("How privacy works")
						.id("vault-privacy")
						.accessibility_label("How privacy works")
						.href("/privacy")
						.child(Text("How privacy works")),
				),
		)
}

/// The waypoints of the line as it winds into the notebook, and out.
fn route() -> Vec<Way> {
	let on = |x: f64, y: f64| Way::on(640.0, 400.0, x, y);
	vec![
		on(430.0, 0.0).by(0, -24),
		on(606.0, 70.0),
		on(616.0, 230.0),
		on(560.0, 372.0),
		on(400.0, 384.0),
		on(332.0, 300.0),
		on(352.0, 176.0),
		on(420.0, 150.0),
		on(430.0, 204.0).mark(Mark::Merge),
		on(420.0, 280.0),
		on(400.0, 346.0).mark(Mark::Emerge),
		on(330.0, 400.0).by(0, 24),
	]
}

/// The notebook, strapped shut with a coral lock, with the world's noise
/// scribbled around it and never on it.
#[component]
fn Notebook() -> Element {
	let ink = theme::ink();
	let ways = route();
	let mut noise = scrawl(14.0, 14.0, 80.0, 44.0, 2);
	noise.extend(scrawl(590.0, 300.0, 44.0, 60.0, 3));
	noise.extend(scrawl(24.0, 344.0, 160.0, 40.0, 2));
	noise.extend([
		Shape::line((604.0, 20.0), (636.0, 34.0)),
		Shape::line((600.0, 44.0), (634.0, 40.0)),
		Shape::line((240.0, 384.0), (280.0, 370.0)),
	]);
	let mut pages = vec![Shape::rectangle(304.0, 56.0, 252.0, 288.0)];
	for row in 0..8 {
		let y = 92.0 + 30.0 * f64::from(row);
		pages.push(Shape::line((322.0, y), (538.0, y + 1.0)));
	}

	View()
		.id("vault-book")
		.role(Role::Img)
		.aria_label(
			"Illustration: the day's strands wind into a notebook, which closes, straps shut and \
			 locks with a coral padlock, with scribbled noise all around it and none on it.",
		)
		.data("spine", spine::write(&ways))
		.child(SHEET.ink(701, ink.skribble.muted_ink(), noise))
		.child(SHEET.ink(702, ink.skribble.muted_ink(), pages))
		.child(
			SHEET
				.ink(
					703,
					ink.violet,
					vec![line(SHEET, &ways[1..ways.len() - 1], true)],
				)
				.data("line", ""),
		)
		.child(
			View()
				.id("vault-cover")
				.child(SHEET.solid(
					704,
					ink.skribble.paper(),
					vec![Shape::rounded_rectangle(300.0, 50.0, 262.0, 300.0, 12.0)],
				))
				.child(SHEET.ink(
					705,
					ink.skribble.ink(),
					vec![
						Shape::rounded_rectangle(300.0, 50.0, 262.0, 300.0, 12.0),
						Shape::line((330.0, 52.0), (330.0, 348.0)),
						Shape::rectangle(380.0, 110.0, 120.0, 44.0),
					],
				)),
		)
		.child(
			View()
				.id("vault-strap")
				.child(SHEET.solid(
					706,
					ink.wash,
					vec![Shape::rectangle(470.0, 40.0, 38.0, 320.0)],
				))
				.child(SHEET.ink(
					707,
					ink.violet,
					vec![Shape::rectangle(470.0, 40.0, 38.0, 320.0)],
				)),
		)
		.child(
			View()
				.id("vault-lock")
				.child(SHEET.ink(
					708,
					ink.skribble.ink(),
					vec![Shape::arc(
						489.0,
						200.0,
						44.0,
						58.0,
						std::f64::consts::PI,
						std::f64::consts::TAU,
					)],
				))
				.child(SHEET.solid(
					709,
					ink.coral,
					vec![Shape::rounded_rectangle(454.0, 198.0, 70.0, 56.0, 9.0)],
				))
				.child(SHEET.solid(
					710,
					ink.skribble.paper(),
					vec![
						Shape::circle(489.0, 219.0, 12.0),
						Shape::rectangle(486.0, 221.0, 6.0, 16.0),
					],
				)),
		)
}
