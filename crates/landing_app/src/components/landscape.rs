//! A landscape the line travels through: wide panels on the page's own
//! paper, each with scenery placed on it and the line's route through it.
//!
//! A panel keeps one aspect ratio on wide screens and another on phones,
//! and every piece of scenery (a "prop") is placed on it twice, in the
//! panel's own units, once for each. The places become percentage classes,
//! so a prop sits where the route expects it at any width, and the route is
//! written once per layout, for the hydrator (`data-spine` and
//! `data-spine-narrow`) and for the finished drawing shown without script.
//!
//! Props marked as pencil wait faint until the dot passes, then ink in.

use leptoskit::prelude::*;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Tone;

use crate::components::drawing::Canvas;
use crate::spine;
use crate::spine::Mark;
use crate::spine::Way;
use crate::theme;

/// A panel's size on wide screens and on phones, in its own units.
#[derive(Clone, Copy)]
pub struct Panel {
	/// Wide screens: width and height.
	pub desk: (f64, f64),
	/// Phones: width and height.
	pub phone: (f64, f64),
}

/// Where a prop's top left corner sits on a panel, and its scale.
#[derive(Clone, Copy)]
pub struct At {
	/// From the left, in panel units.
	pub x: f64,
	/// From the top, in panel units.
	pub y: f64,
	/// The prop's size, times its own.
	pub s: f64,
}

/// A prop at (`x`, `y`), scaled by `s`.
pub const fn at(x: f64, y: f64, s: f64) -> At {
	At { x, y, s }
}

/// One piece of scenery, drawn on its own sheet.
pub struct Prop {
	/// The sheet.
	pub sheet: Canvas,
	/// The layers, bottom first.
	pub layers: Vec<Element>,
}

impl Prop {
	/// A prop drawn on a sheet `width` by `height`.
	pub fn new(width: f64, height: f64, layers: Vec<Element>) -> Self {
		#[allow(clippy::cast_possible_truncation)]
		let sheet = Canvas::new(width as f32, height as f32);
		Self { sheet, layers }
	}
}

/// A percentage, to two places.
fn pct(value: f64) -> String {
	let hundredths = (value * 10000.0).round() / 100.0;
	format!("{hundredths}%")
}

/// A point on the route: its place in panel units and its meaning.
#[derive(Clone, Copy)]
pub struct Step {
	/// From the left, in panel units.
	pub x: f64,
	/// From the top, in panel units.
	pub y: f64,
	/// What the point means.
	pub mark: Mark,
}

/// A smooth point of the route.
pub const fn go(x: f64, y: f64) -> Step {
	Step {
		x,
		y,
		mark: Mark::Smooth,
	}
}

/// A sharp turn of the route.
pub const fn turn(x: f64, y: f64) -> Step {
	Step {
		x,
		y,
		mark: Mark::Corner,
	}
}

/// A point of the route with a meaning.
pub const fn marked(x: f64, y: f64, mark: Mark) -> Step {
	Step { x, y, mark }
}

impl Panel {
	/// The classes that size the panel: its aspect ratio on each layout.
	pub fn class(self) -> String {
		let (dw, dh) = self.desk;
		let (pw, ph) = self.phone;
		format!("relative w-full aspect-[{dw}/{dh}] max-[900px]:aspect-[{pw}/{ph}]")
	}

	/// The classes that place a box `size` units big at `desk` and `phone`;
	/// `None` leaves it out of that layout.
	pub fn place(self, size: (f64, f64), desk: Option<At>, phone: Option<At>) -> String {
		let box_class = |prefix: &str, (w, h): (f64, f64), at: At| {
			format!(
				"{prefix}left-[{}] {prefix}top-[{}] {prefix}w-[{}] {prefix}h-[{}]",
				pct(at.x / w),
				pct(at.y / h),
				pct(size.0 * at.s / w),
				pct(size.1 * at.s / h),
			)
		};
		match (desk, phone) {
			(Some(desk), Some(phone)) => {
				format!(
					"absolute {} {}",
					box_class("", self.desk, desk),
					box_class("max-[900px]:", self.phone, phone)
				)
			}
			(Some(desk), None) => {
				format!(
					"absolute {} max-[900px]:hidden",
					box_class("", self.desk, desk)
				)
			}
			(None, Some(phone)) => {
				format!(
					"absolute {} min-[900px]:hidden",
					box_class("", self.phone, phone)
				)
			}
			(None, None) => "hidden".into(),
		}
	}

	/// The prop, placed. A `pencil` prop waits faint until the dot passes
	/// the point `ink` (in thousandths of its own sheet), then inks in.
	pub fn prop(self, prop: Prop, desk: Option<At>, phone: Option<At>) -> Element {
		let size = (f64::from(prop.sheet.width), f64::from(prop.sheet.height));
		View()
			.class(self.place(size, desk, phone))
			.data("prop", "")
			.aria_hidden(true)
			.children(prop.layers)
	}

	/// The prop, faint until the dot passes `ink` on its sheet, in
	/// thousandths of its width and height.
	pub fn pencil(
		self,
		prop: Prop,
		desk: Option<At>,
		phone: Option<At>,
		ink: (i32, i32),
	) -> Element {
		self.prop(prop, desk, phone)
			.data("pop", format!("{},{}", ink.0, ink.1))
			.data("pencil", "")
	}

	/// The prop, hidden until the dot passes `ink`, then popping in.
	pub fn pop(self, prop: Prop, desk: Option<At>, phone: Option<At>, ink: (i32, i32)) -> Element {
		self.prop(prop, desk, phone)
			.data("pop", format!("{},{}", ink.0, ink.1))
	}

	/// A short handwritten note centred on (`x`, `y`) on each layout.
	pub fn note(
		self,
		text: &'static str,
		desk: Option<(f64, f64)>,
		phone: Option<(f64, f64)>,
	) -> Element {
		let place = |prefix: &str, (w, h): (f64, f64), (x, y): (f64, f64)| {
			format!("{prefix}left-[{}] {prefix}top-[{}]", pct(x / w), pct(y / h))
		};
		let class = match (desk, phone) {
			(Some(d), Some(p)) => {
				format!(
					"absolute {} {}",
					place("", self.desk, d),
					place("max-[900px]:", self.phone, p)
				)
			}
			(Some(d), None) => format!("absolute {} max-[900px]:hidden", place("", self.desk, d)),
			(None, Some(p)) => format!("absolute {} min-[900px]:hidden", place("", self.phone, p)),
			(None, None) => "hidden".into(),
		};
		Text(text).class(class).data("note", "").aria_hidden(true)
	}

	/// The route's waypoints on wide screens, for `data-spine`.
	pub fn spine(self, steps: &[Step]) -> String {
		write(self.desk, steps)
	}

	/// The route's waypoints on phones, for `data-spine-narrow`.
	pub fn spine_narrow(self, steps: &[Step]) -> String {
		write(self.phone, steps)
	}

	/// The finished line along both routes, for the page without script:
	/// one sheet per layout, each hidden in the other.
	pub fn lines(self, seed: i64, desk: &[Step], phone: &[Step]) -> Vec<Element> {
		let sheet = |(w, h): (f64, f64)| {
			#[allow(clippy::cast_possible_truncation)]
			let canvas = Canvas::new(w as f32, h as f32);
			canvas
		};
		vec![
			sheet(self.desk)
				.ink(seed, theme::ink().violet, vec![drawn(desk)])
				.class("max-[900px]:hidden")
				.data("line", ""),
			sheet(self.phone)
				.ink(seed + 1, theme::ink().violet, vec![drawn(phone)])
				.class("min-[900px]:hidden")
				.data("line", ""),
		]
	}
}

impl Panel {
	/// One stretch of the finished line in `tone`, on wide screens or, if
	/// `phone`, on phones only.
	pub fn stretch(self, seed: i64, steps: &[Step], phone: bool, tone: Tone) -> Element {
		let ((w, h), hidden) = if phone {
			(self.phone, "min-[900px]:hidden")
		} else {
			(self.desk, "max-[900px]:hidden")
		};
		#[allow(clippy::cast_possible_truncation)]
		let canvas = Canvas::new(w as f32, h as f32);
		canvas
			.ink(seed, tone, vec![drawn(steps)])
			.class(hidden)
			.data("line", "")
	}
}

/// Steps as waypoints in thousandths of a panel `size`.
fn write(size: (f64, f64), steps: &[Step]) -> String {
	let ways = steps
		.iter()
		.map(|step| Way::on(size.0, size.1, step.x, step.y).mark(step.mark))
		.collect::<Vec<_>>();
	spine::write(&ways)
}

/// The line through the steps, in panel units: straight into corners,
/// smooth elsewhere, as the hydrator draws it.
fn drawn(steps: &[Step]) -> Shape {
	let mut points = Vec::with_capacity(steps.len() * 4);
	let mut run: Vec<(f64, f64)> = Vec::new();
	let mut shapes: Vec<(f64, f64)> = Vec::new();
	for step in steps {
		run.push((step.x, step.y));
		if step.mark == Mark::Corner {
			shapes.extend(smooth(&run));
			run = vec![(step.x, step.y)];
		}
	}
	shapes.extend(smooth(&run));
	points.extend(shapes);
	points.dedup();
	if points.len() < 2 {
		points.push((0.0, 0.0));
	}
	Shape::linear_path(points)
}

/// A Catmull-Rom run through `points`, sampled finely.
fn smooth(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
	if points.len() < 3 {
		return points.to_vec();
	}
	let mut out = vec![points[0]];
	for index in 0..points.len() - 1 {
		let p0 = points[index.saturating_sub(1)];
		let p1 = points[index];
		let p2 = points[index + 1];
		let p3 = points[(index + 2).min(points.len() - 1)];
		for step in 1..=8 {
			let t = f64::from(step) / 8.0;
			let (t2, t3) = (t * t, t * t * t);
			let blend = |a: f64, b: f64, c: f64, d: f64| {
				0.5 * (2.0 * b
					+ (c - a) * t
					+ (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
					+ (3.0 * b - a - 3.0 * c + d) * t3)
			};
			out.push((blend(p0.0, p1.0, p2.0, p3.0), blend(p0.1, p1.1, p2.1, p3.1)));
		}
	}
	out
}
