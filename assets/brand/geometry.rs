//! Shared whelmo outlines for the native UI and the landing page.
//! The colours live in each surface's palette.

use std::sync::OnceLock;

use leptoskit::native::Drawing;
use leptoskit::native::Paint;
use leptoskit::native::PathData;
use leptoskit::native::VectorPath;
use leptoskit::native::ViewBox;
use leptoskit::prelude::Element;
use leptoskit::prelude::Vector;

const WAVE: &str = "M24 108 C158 89 125 250 168 309 L211 237 C231 203 281 203 301 237 L344 309 \
                    C387 250 354 89 488 108 C433 187 489 384 322 419 Q315 421 311 414 L256 326 \
                    L201 414 Q197 421 190 419 C23 384 79 187 24 108 Z";
const SUN: (f32, f32, f32) = (256.0, 114.0, 62.0);
const LETTERS: [&str; 6] = [
	"M0 43 C26 36 32 47 36 68 Q41 97 49 115 L69 60 Q74 46 86 46 Q98 46 103 60 L123 115 Q131 97 \
	 136 68 C140 47 146 36 172 43 C165 89 154 126 140 144 Q133 152 121 152 Q108 152 103 138 L86 \
	 93 L69 138 Q64 152 51 152 Q39 152 32 144 C18 126 7 89 0 43 Z",
	"M184 2 Q215 -6 215 20 V56 C223 45 236 39 250 39 C277 39 292 56 292 85 V149 Q261 157 261 132 \
	 V90 Q261 66 240 66 C225 66 215 77 215 94 V133 Q215 157 184 149 Z",
	"M341 107 C345 121 358 129 374 128 C386 127 395 123 402 116 C416 124 417 132 406 141 Q394 153 \
	 370 153 C333 153 309 130 309 96 C309 63 333 39 366 39 C396 39 418 59 419 84 Q420 92 411 94 Z \
	 M339 88 L389 79 Q383 59 363 62 Q341 65 339 88 Z",
	"M436 2 Q467 -6 467 20 V107 C467 125 478 129 491 123 C503 139 495 151 476 152 C451 153 436 \
	 139 436 111 Z",
	"M509 42 Q532 37 538 56 C545 45 557 39 571 39 C587 39 598 45 604 57 C613 45 626 39 642 39 \
	 C668 39 682 55 682 83 V149 Q651 157 651 132 V89 C651 73 645 65 632 65 C619 65 611 75 611 91 \
	 V136 C611 158 580 158 580 136 V89 C580 73 574 65 561 65 C548 65 540 75 540 91 V133 Q540 157 \
	 509 149 Z",
	"M758 39 C791 39 814 62 814 94 C814 128 788 153 754 153 C720 153 697 130 697 98 C697 64 723 \
	 39 758 39 Z M758 65 C740 65 728 80 728 99 C728 116 738 127 753 127 C771 127 783 112 783 93 \
	 C783 76 773 65 758 65 Z",
];

pub(super) fn mark_box() -> ViewBox {
	ViewBox::new(0.0, 0.0, 512.0, 512.0).expect("a square mark")
}

pub(super) fn wave() -> VectorPath {
	static PATH: OnceLock<PathData> = OnceLock::new();
	VectorPath::new(
		PATH.get_or_init(|| PathData::parse(WAVE).expect("the wave outline"))
			.clone(),
	)
}

pub(super) fn sun() -> VectorPath {
	let (x, y, radius) = SUN;
	VectorPath::new(PathData::circle(x, y, radius).expect("a positive sun radius"))
}

/// The lettering inherits its ink from the surrounding theme.
pub(super) fn wordmark() -> Element {
	static NAME: OnceLock<Drawing> = OnceLock::new();
	let drawing = NAME.get_or_init(|| {
		let bounds = ViewBox::new(-4.0, -5.0, 822.0, 163.0).expect("the wordmark bounds");
		let mut drawing = Drawing::new(bounds);
		for letter in LETTERS {
			let outline = PathData::parse(letter).expect("a whelmo letter outline");
			drawing.push(VectorPath::new(outline).fill(Paint::CurrentColor));
		}
		drawing
	});
	Vector(drawing.view_box())
		.drawing(drawing.clone())
		.accessibility_label("whelmo")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn outlines_match_the_exported_artwork() {
		let mark = include_str!("mark.svg");
		assert_eq!(mark, include_str!("../landing/favicon.svg"));
		let (x, y, r) = SUN;
		let circle = format!(r#"cx="{x}" cy="{y}" r="{r}""#);
		let lockup = include_str!("lockup.svg");
		for svg in [
			mark,
			lockup,
			include_str!("mono.svg"),
			include_str!("icon.svg"),
			include_str!("icon-square.svg"),
			include_str!("splash.svg"),
		] {
			assert!(svg.contains("<title>whelmo</title>"));
			assert!(svg.contains(WAVE));
			assert!(svg.contains(&circle));
		}
		let word = include_str!("wordmark.svg");
		assert!(word.contains("<title>whelmo</title>"));
		assert!(word.contains(r#"viewBox="-4 -5 822 163""#));
		for svg in [word, lockup] {
			let paths = svg
				.split(" d=\"")
				.skip(1)
				.map(|part| part.split_once('"').unwrap().0)
				.collect::<Vec<_>>();
			assert!(paths.ends_with(&LETTERS));
		}
	}
}
