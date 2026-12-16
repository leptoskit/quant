//! whelmo's outlines in the page's paper and chalk palettes.

use leptoskit::native::Paint;
use leptoskit::prelude::*;
use leptoskit_skribble::ink::tone_class;

use crate::theme;

#[path = "../../../../assets/brand/geometry.rs"]
mod geometry;

/// The decorative mark beside the site name.
#[component]
pub fn Mark(
	/// The mark's width and height in logical pixels.
	size: f32,
	/// Kept for callers of the original sketch component. The logo is fixed.
	seed: i64,
) -> Element {
	let _ = seed;
	let palette = theme::ink();
	View()
		.aria_hidden(true)
		.class(format!("relative w-[{size}px] h-[{size}px]"))
		.child(
			Vector(geometry::mark_box())
				.class("absolute top-0 left-0 w-full h-full")
				.class(tone_class("text", palette.violet))
				.path(geometry::wave().fill(Paint::CurrentColor)),
		)
		.child(
			Vector(geometry::mark_box())
				.class("absolute top-0 left-0 w-full h-full")
				.class(tone_class("text", palette.coral))
				.path(geometry::sun().fill(Paint::CurrentColor)),
		)
}

/// The whelmo mark and wordmark, side by side.
#[component]
pub fn Lockup(
	/// The mark's width and height in logical pixels.
	size: f32,
	/// Passed through to the mark for compatibility.
	seed: i64,
	/// The wordmark's id appends `-word` to this id.
	#[prop(into)]
	id: String,
) -> Element {
	View()
		.id(id.clone())
		.class("flex-row items-center gap-1.5")
		.child(Mark(size, seed))
		.child(
			geometry::wordmark()
				.id(format!("{id}-word"))
				.class(format!("w-[{}px] h-[{size}px]", size * 2.8))
				.class(tone_class("text", theme::ink().skribble.ink())),
		)
}

#[cfg(all(test, feature = "ssr"))]
#[test]
fn both_home_links_render_the_whelmo_wordmark() {
	let html = leptoskit::web::render_document_sync(
		&leptoskit::web::SsrOptions::default(),
		|| {},
		|| leptoskit::web::render(crate::screen(crate::routes::Route::Privacy)),
	)
	.html;
	for id in ["nav-home-lockup-word", "footer-home-lockup-word"] {
		let selector = format!("id=\"{id}\"");
		let (before, word) = html.split_once(&selector).expect("wordmark id");
		let (_, start) = before.rsplit_once('<').expect("wordmark element");
		let (end, word) = word.split_once('>').expect("wordmark attributes");
		let label = "aria-label=\"whelmo\"";
		assert!(start.contains(label) || end.contains(label));
		let (svg, _) = word.split_once("</svg>").expect("inline vector");
		assert_eq!(svg.matches("<path").count(), 6);
	}
}
