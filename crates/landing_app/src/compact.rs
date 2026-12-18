//! The home page's document, written small.
//!
//! Almost all of the home page's weight is the hand-drawn ink: skribble's
//! path data, which the web renderer writes as absolute commands with every
//! number in full (`M 40.7 63.01 C 42.6 60.22 …`). [`home`] compiles the page
//! itself and writes the same drawing in fewer bytes before the document is
//! assembled:
//!
//! - Every path is written with relative commands, no spaces a reader does not
//!   need, and a repeated command left implicit, as SVG allows.
//! - Every point is rounded to a fraction of a unit chosen from the drawing's
//!   canvas (see [`steps_per_unit`]), so no point moves by more than about a
//!   third of a pixel at any width: the wobble is kept, and only anti-aliasing
//!   can tell the difference. Points are rounded where they are, and the
//!   relative steps are taken between rounded points, so errors never add up
//!   along a line.
//! - The renderer's style scopes (`lk-` and sixteen hex digits, on almost every
//!   element and again in the stylesheet) get short names, the same in both
//!   places.
//! - The scoped stylesheet's lengths lose the noise of a round trip through
//!   `f32` (`20.080000162124634%` is written `20.08%`): a number is only
//!   rewritten as a decimal that reads as the same `f32`.
//!
//! The other pages are left exactly as the renderer writes them: the
//! questions' markers on `/support` are opened by editing their absolute path
//! data in the browser.

use std::collections::HashMap;
use std::fmt::Write as _;

use leptoskit::web::VNode;
use leptoskit::web::compile_element;

/// The compiled page and the stylesheet its elements are scoped by.
pub struct Compact {
	/// The page's markup, without the stylesheet.
	pub body: String,
	/// The scoped stylesheet, for a `<style data-lk-styles>` in the head.
	pub stylesheet: String,
}

/// Compiles `element` as the web renderer does, then writes it small.
#[must_use]
pub fn home(element: leptoskit::prelude::Element) -> Compact {
	let compiled = compile_element(element);
	let mut root = compiled.root;
	let mut scopes = Scopes::default();
	rewrite(&mut root, None, &mut scopes);
	let stylesheet = trim_numbers(&scopes.rename_in(&compiled.stylesheet));
	Compact {
		body: root.to_html_string(),
		stylesheet,
	}
}

/// How finely points are kept on a canvas `width` by `height` units, as steps
/// per unit.
///
/// The bound is about a third of a CSS pixel of movement for any point at any
/// width, from the largest scale each kind of canvas is drawn at (measured
/// from 320 to 2560px wide):
///
/// - Canvases 1000 units wide and more are the desktop landscapes, shown only
///   from 900px and never wider than 1280px, so at most 1.07px per unit: half a
///   unit.
/// - A canvas with a side of 40 units or less is an icon or a mark that may be
///   drawn three or four times its size: a tenth of a unit.
/// - Everything else is drawn at most about twice its size (the phone drawings,
///   390 units wide, on a screen up to 900px wide): a quarter.
#[must_use]
pub fn steps_per_unit(width: f64, height: f64) -> i64 {
	if width >= 1000.0 {
		2
	} else if width.min(height) <= 40.0 {
		10
	} else {
		4
	}
}

fn rewrite(node: &mut VNode, steps: Option<i64>, scopes: &mut Scopes) {
	match node {
		VNode::Element(element) => {
			let mut steps = steps;
			if element.tag == "svg" {
				steps = element
					.attrs
					.iter()
					.find(|(name, _)| name == "viewBox")
					.and_then(|(_, value)| value.as_deref())
					.and_then(view_box_size)
					.map(|(width, height)| steps_per_unit(width, height));
			}
			for (name, value) in &mut element.attrs {
				let Some(value) = value else {
					continue;
				};
				match name.as_ref() {
					"d" if element.tag == "path" => {
						if let Some(steps) = steps {
							*value = path_data(value, steps);
						}
					}
					"class" | "data-lk-root" => *value = scopes.rename_in(value),
					_ => {}
				}
			}
			for child in &mut element.children {
				rewrite(child, steps, scopes);
			}
		}
		VNode::Fragment(children) => {
			for child in children {
				rewrite(child, steps, scopes);
			}
		}
		VNode::Island(island) => {
			for child in &mut island.children {
				rewrite(child, steps, scopes);
			}
		}
		VNode::Text(_) | VNode::RawHtml(_) => {}
	}
}

/// The width and height of a `viewBox`.
fn view_box_size(view_box: &str) -> Option<(f64, f64)> {
	let mut numbers = view_box
		.split([' ', ','])
		.filter(|part| !part.is_empty())
		.map(str::parse::<f64>);
	let (_, _, width, height) = (
		numbers.next()?.ok()?,
		numbers.next()?.ok()?,
		numbers.next()?.ok()?,
		numbers.next()?.ok()?,
	);
	Some((width, height))
}

/// `data`, absolute `M`, `L`, `Q`, `C` and `Z` commands as the renderer
/// writes them, as short relative path data with every point rounded to
/// `1 / steps` of a unit. Data in any other form is returned as it is.
#[must_use]
pub fn path_data(data: &str, steps: i64) -> String {
	encode(data, steps).unwrap_or_else(|| data.to_owned())
}

fn encode(data: &str, steps: i64) -> Option<String> {
	let mut out = Writer::default();
	// The pen and the start of the subpath, in steps.
	let (mut x, mut y) = (0_i64, 0_i64);
	let (mut start_x, mut start_y) = (0_i64, 0_i64);
	let mut tokens = data.split_ascii_whitespace().peekable();
	while let Some(token) = tokens.next() {
		let (letter, points) = match token {
			"M" => ('m', 1),
			"L" => ('l', 1),
			"Q" => ('q', 2),
			"C" => ('c', 3),
			"Z" => ('z', 0),
			_ => return None,
		};
		out.command(letter);
		if letter == 'z' {
			(x, y) = (start_x, start_y);
			continue;
		}
		let (from_x, from_y) = (x, y);
		for _ in 0..points {
			let to_x = round(tokens.next()?.parse().ok()?, steps)?;
			let to_y = round(tokens.next()?.parse().ok()?, steps)?;
			out.number(to_x - from_x, steps);
			out.number(to_y - from_y, steps);
			(x, y) = (to_x, to_y);
		}
		if letter == 'm' {
			(start_x, start_y) = (x, y);
		}
	}
	Some(out.text)
}

/// `value` in whole steps of `1 / steps` of a unit.
fn round(value: f64, steps: i64) -> Option<i64> {
	let scaled = (value * steps as f64).round();
	// Path data never comes near this, but a number that does is not path
	// data this module understands.
	#[expect(
		clippy::cast_possible_truncation,
		reason = "kept only when it is a whole number well inside i64"
	)]
	let whole = scaled as i64;
	(scaled.is_finite() && scaled.abs() < 1e15).then_some(whole)
}

/// Path data being written: a command letter is left out when it repeats
/// the one before (never `m`, whose repeated pairs would mean `l`), and a
/// space only goes between numbers that would otherwise run together.
#[derive(Default)]
struct Writer {
	text: String,
	/// The last command letter written or implied.
	last: Option<char>,
	/// Whether the text ends in a command letter.
	after_letter: bool,
	/// Whether the text ends in a number with a decimal point.
	after_point: bool,
}

impl Writer {
	fn command(&mut self, letter: char) {
		if self.last == Some(letter) && letter != 'm' && letter != 'z' {
			self.after_letter = false;
			return;
		}
		self.text.push(letter);
		self.last = Some(letter);
		self.after_letter = true;
		self.after_point = false;
	}

	/// Writes `count / steps`, `steps` a whole power of two and five such as
	/// 100, in as few characters as it takes: `-.25`, `3`, `.5`.
	fn number(&mut self, count: i64, steps: i64) {
		let negative = count < 0;
		let whole = count.unsigned_abs() / steps.unsigned_abs();
		let mut part = count.unsigned_abs() % steps.unsigned_abs();
		let mut number = String::new();
		if negative {
			number.push('-');
		}
		if whole > 0 || part == 0 {
			let _ = write!(number, "{whole}");
		}
		if part > 0 {
			number.push('.');
			while part > 0 {
				part *= 10;
				let digit = part / steps.unsigned_abs();
				number.push(char::from(b'0' + u8::try_from(digit).unwrap_or(0)));
				part %= steps.unsigned_abs();
			}
		}
		let joins = self.after_letter || negative || (self.after_point && number.starts_with('.'));
		if !joins {
			self.text.push(' ');
		}
		self.after_point = number.contains('.');
		self.after_letter = false;
		self.text.push_str(&number);
	}
}

/// Short names for the renderer's style scopes, given in the order they are
/// first met.
#[derive(Default)]
struct Scopes {
	names: HashMap<String, String>,
}

impl Scopes {
	/// `text` with every scope (`lk-` or `lk-r`, then sixteen hex digits)
	/// renamed.
	fn rename_in(&mut self, text: &str) -> String {
		let mut out = String::with_capacity(text.len());
		let mut rest = text;
		while let Some(at) = rest.find("lk-") {
			out.push_str(&rest[..at]);
			let tail = &rest[at + 3..];
			let root = usize::from(tail.starts_with('r'));
			let hex = tail.get(root..root + 16);
			let ends = tail
				.as_bytes()
				.get(root + 16)
				.is_none_or(|next| !next.is_ascii_alphanumeric() && *next != b'-' && *next != b'_');
			match hex {
				Some(hex) if ends && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
					let scope = &rest[at..at + 3 + root + 16];
					let count = self.names.len();
					let name = self
						.names
						.entry(scope.to_owned())
						.or_insert_with(|| format!("lk{count:x}"));
					out.push_str(name);
					rest = &rest[at + 3 + root + 16..];
				}
				_ => {
					out.push_str("lk-");
					rest = tail;
				}
			}
		}
		out.push_str(rest);
		out
	}
}

/// `css` with each number of five or more decimals written as the shortest
/// decimal, of six places at most, that reads as the same `f32`: the browsers
/// keep lengths as `f32`, so they read both the same. A number no shorter
/// decimal stands for, such as an aspect ratio already written as an `f32`,
/// is kept as it is.
fn trim_numbers(css: &str) -> String {
	let bytes = css.as_bytes();
	let mut out = String::with_capacity(css.len());
	let mut index = 0;
	let mut copied = 0;
	while index < bytes.len() {
		let starts = bytes[index].is_ascii_digit()
			&& (index == 0
				|| !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'.'));
		if !starts {
			index += 1;
			continue;
		}
		let mut end = index;
		while end < bytes.len() && bytes[end].is_ascii_digit() {
			end += 1;
		}
		let point = end;
		if point < bytes.len() && bytes[point] == b'.' {
			end += 1;
			while end < bytes.len() && bytes[end].is_ascii_digit() {
				end += 1;
			}
		}
		let decimals = end.saturating_sub(point + 1);
		if decimals >= 5
			&& let Some(short) = shortest_f32(&css[index..end])
		{
			out.push_str(&css[copied..index]);
			out.push_str(&short);
			copied = end;
		}
		index = end.max(index + 1);
	}
	out.push_str(&css[copied..]);
	out
}

/// The shortest decimal, of six places at most, that reads as the same `f32`
/// as `number`, when it is shorter.
fn shortest_f32(number: &str) -> Option<String> {
	let single = number.parse::<f32>().ok()?.to_bits();
	let value = number.parse::<f64>().ok()?;
	(0..=6).find_map(|places| {
		let fixed = format!("{value:.places$}");
		let short = if fixed.contains('.') {
			fixed.trim_end_matches('0').trim_end_matches('.')
		} else {
			&fixed
		};
		(short.len() < number.len() && short.parse::<f32>().ok()?.to_bits() == single)
			.then(|| short.to_owned())
	})
}

#[cfg(test)]
mod tests {
	use leptoskit::native::PathData;
	use leptoskit::native::vector::PathCommand;

	use super::*;

	/// The absolute points of `data`, as the renderer reads it.
	fn points(data: &str) -> Vec<(char, Vec<(f32, f32)>)> {
		PathData::parse(data)
			.expect("valid path data")
			.commands()
			.iter()
			.map(|command| {
				match *command {
					PathCommand::MoveTo(p) => ('M', vec![(p.x, p.y)]),
					PathCommand::LineTo(p) => ('L', vec![(p.x, p.y)]),
					PathCommand::QuadTo { control, to } => {
						('Q', vec![(control.x, control.y), (to.x, to.y)])
					}
					PathCommand::CubicTo {
						control1,
						control2,
						to,
					} => {
						(
							'C',
							vec![
								(control1.x, control1.y),
								(control2.x, control2.y),
								(to.x, to.y),
							],
						)
					}
					PathCommand::Close => ('Z', vec![]),
				}
			})
			.collect()
	}

	const ROUGH: &str = "M 40.7 63.01 C 42.6 60.22 44.25 57.58 47.84 52.81 M 39.97 62.4 C 42.3 \
	                     60.32 43.82 56.75 47.43 52.43 L 47.9 50 L 52 49.5 Q 53.01 48 54.99 47.5 \
	                     C 0.1 -0.2 -3.5 -0.05 1000.75 999.12 Z M 318 114 C 318 148.24165 \
	                     290.24167 176 256 176 Z L 12 12";

	#[test]
	fn short_data_draws_the_same_points_within_half_a_step() {
		for steps in [2, 4, 10, 100] {
			let short = path_data(ROUGH, steps);
			let before = points(ROUGH);
			let after = points(&short);
			assert_eq!(before.len(), after.len(), "{short}");
			let tolerance = 0.5 / steps as f32 + 1e-3;
			for ((was, from), (now, to)) in before.iter().zip(&after) {
				assert_eq!(was, now, "{short}");
				for (a, b) in from.iter().zip(to) {
					assert!(
						(a.0 - b.0).abs() <= tolerance && (a.1 - b.1).abs() <= tolerance,
						"{a:?} moved to {b:?} in steps of 1/{steps}: {short}"
					);
				}
			}
			assert!(short.len() < ROUGH.len(), "{short}");
		}
	}

	#[test]
	fn numbers_run_together_only_where_svg_reads_them_apart() {
		assert_eq!(
			path_data("M 0.5 0.25 L 1 0.5 L 1.5 0.75 L 1.5 2", 4),
			"m.5.25l.5.25.5.25 0 1.25"
		);
		assert_eq!(path_data("M 10 10 Z L 12 10", 2), "m10 10zl2 0");
	}

	#[test]
	fn data_in_another_form_is_kept() {
		for data in ["", "m 1 2 l 3 4", "M 1 2 A 3 3 0 0 1 4 4", "M 1"] {
			if data.is_empty() {
				assert_eq!(path_data(data, 4), "");
			} else {
				assert_eq!(path_data(data, 4), data);
			}
		}
	}

	#[test]
	fn canvases_keep_points_finer_where_they_are_drawn_larger() {
		assert_eq!(steps_per_unit(1200.0, 300.0), 2);
		assert_eq!(steps_per_unit(390.0, 600.0), 4);
		assert_eq!(steps_per_unit(24.0, 24.0), 10);
		assert_eq!(steps_per_unit(100.0, 40.0), 10);
	}

	#[test]
	fn scopes_get_short_names_the_same_everywhere() {
		let mut scopes = Scopes::default();
		let class = scopes.rename_in("absolute lk-ece2b447f005d415 top-0");
		let root = scopes.rename_in("lk-r1d296dc649d67987");
		let css = scopes.rename_in(
			":where([data-lk-root=\"lk-r1d296dc649d67987\"]){} \
			 :where(.lk-ece2b447f005d415).top-0{} --lk-border-color:x; .lk-ece2b447f005d4150{}",
		);
		assert_eq!(class, "absolute lk0 top-0");
		assert_eq!(root, "lk1");
		assert_eq!(
			css,
			":where([data-lk-root=\"lk1\"]){} :where(.lk0).top-0{} --lk-border-color:x; \
			 .lk-ece2b447f005d4150{}"
		);
	}

	#[test]
	fn lengths_lose_their_float_noise_and_nothing_else() {
		assert_eq!(
			trim_numbers(
				"{height:20.080000162124634%;left:0rem;width:1200px;top:12.25%}.h-\\5b 20\\2e \
				 08\\25 \\5d{color:#1b1a17ff;opacity:0.33333;aspect-ratio:0.5492958}"
			),
			"{height:20.08%;left:0rem;width:1200px;top:12.25%}.h-\\5b 20\\2e 08\\25 \
			 \\5d{color:#1b1a17ff;opacity:0.33333;aspect-ratio:0.5492958}"
		);
	}
}
