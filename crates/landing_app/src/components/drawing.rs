//! The page's illustrations are stacks of skribble sketches, one per colour:
//! a sketch takes a single stroke and fill, so a coral dot on a violet line
//! is two sketches of the same size, laid over each other by the stylesheet.

use leptoskit::prelude::*;
use leptoskit_skribble::FillStyle;
use leptoskit_skribble::RoughPen;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Sketch;
use leptoskit_skribble::Tone;

use crate::spine::Way;
use crate::theme;

/// The size every layer of one drawing shares, in its own coordinates.
#[derive(Clone, Copy, Debug)]
pub struct Canvas {
	/// Width in logical pixels.
	pub width: f32,
	/// Height in logical pixels.
	pub height: f32,
}

impl Canvas {
	/// A canvas `width` by `height`.
	pub const fn new(width: f32, height: f32) -> Self {
		Self { width, height }
	}

	/// The shapes outlined in `tone`, with the page's bold pen.
	pub fn ink(self, seed: i64, tone: Tone, shapes: Vec<Shape>) -> Element {
		Sketch::builder()
			.width(self.width)
			.height(self.height)
			.seed(seed)
			.pen(RoughPen::UNIFORM)
			.theme(theme::ink().bold())
			.stroke(tone)
			.shapes(shapes)
			.build()
	}

	/// The shapes filled solid with `tone`, edged in the same colour.
	pub fn solid(self, seed: i64, tone: Tone, shapes: Vec<Shape>) -> Element {
		Sketch::builder()
			.width(self.width)
			.height(self.height)
			.seed(seed)
			.pen(RoughPen::UNIFORM)
			.theme(theme::ink().bold())
			.stroke(tone)
			.fill(tone)
			.fill_style(FillStyle::Solid)
			.shapes(shapes)
			.build()
	}
}

/// Handwriting nobody can read: `lines` rows of tight loops filling the box
/// at `(x, y)`, `width` by `height`. It stands for words the drawing does
/// not show.
pub fn scrawl(x: f64, y: f64, width: f64, height: f64, lines: u32) -> Vec<Shape> {
	let rows = f64::from(lines.max(1));
	let pitch = height / rows;
	(0..lines.max(1))
		.map(|row| {
			let base = y + pitch * (f64::from(row) + 0.65);
			// Shorter last lines, like the end of a paragraph.
			let reach = if row + 1 == lines && lines > 1 {
				width * 0.6
			} else {
				width
			};
			let mut points = Vec::new();
			let mut along = 0.0;
			let mut up = false;
			while along < reach {
				points.push((x + along, if up { base - pitch * 0.42 } else { base }));
				along += 7.0;
				up = !up;
			}
			points.push((x + reach, base));
			Shape::linear_path(points)
		})
		.collect()
}

/// Where `ways` fall on `canvas`, in its own coordinates.
pub fn points(canvas: Canvas, ways: &[Way]) -> Vec<(f64, f64)> {
	let (width, height) = (f64::from(canvas.width), f64::from(canvas.height));
	ways.iter()
		.map(|way| {
			(
				f64::from(way.x) * width / 1000.0 + f64::from(way.dx),
				f64::from(way.y) * height / 1000.0 + f64::from(way.dy),
			)
		})
		.collect()
}

/// The line through `ways` on `canvas`: smooth, or straight between corners.
pub fn line(canvas: Canvas, ways: &[Way], smooth: bool) -> Shape {
	let points = points(canvas, ways);
	if smooth {
		Shape::curve(points)
	} else {
		Shape::linear_path(points)
	}
}
