//! The spine's waypoints: the one violet line the home page is drawn along.
//!
//! The server writes each scene's waypoints into its markup, in a
//! `data-spine` attribute (and `data-spine-narrow` where phones take a
//! different route); the hydrator reads them back in document order, places
//! them on the real layout and draws the line through them. Keeping the
//! format here, shared by both, means a drawing's line is written once.
//!
//! A waypoint is a position in its element's box, in thousandths of the
//! width and height, an optional nudge in pixels, and an optional mark:
//! `500,1000@0,24:c` is the middle of the bottom edge, 24px lower, and a
//! corner. Every number is an integer, so the browser never parses floats.
//!
//! Strands (one for each stream the day leaves) follow the line in a bundle,
//! then leave it for their own waypoints, written in `data-tail` as
//! `0=500,0 1000,500|1=…`: strand `0` passes the top middle, then the right
//! middle.
//!
//! A waypoint can also hold only while a stream is shared (`?N` after it)
//! or only while it is not (`!N`), so one scene can be drawn two ways and
//! the line takes the way the switches pick: `500,300:c?1`.

/// What a waypoint means, beyond its position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
	/// The line passes smoothly through.
	Smooth,
	/// The line turns sharply here.
	Corner,
	/// The strand for this stream starts beside the line here.
	Strand(u8),
	/// The strands wind into the line here, inside the notebook.
	Merge,
	/// The strands come out of the notebook here.
	Emerge,
	/// This stream's strand leaves the line here for its own tail.
	Peel(u8),
	/// A tail's switch: the strand stops here unless the stream is shared.
	Gate,
	/// A tail's strands leave the agent and braid from here.
	Braid,
	/// The shared strands reach the suggestion when the line reaches here.
	Arrive,
	/// The strands reach the agent and the suggestion by the time the dot
	/// is here, so the switches are live while they are in view.
	Ready,
	/// Night falls around the dot here.
	Night,
	/// Morning comes here.
	Wake,
	/// The line ends; the dot hops on alone to the mark's sun.
	Hop,
}

impl Mark {
	/// The mark's letters after the colon, if it has any.
	#[cfg(not(target_arch = "wasm32"))]
	fn code(self) -> Option<String> {
		Some(match self {
			Self::Smooth => return None,
			Self::Corner => "c".into(),
			Self::Strand(stream) => format!("s{stream}"),
			Self::Merge => "m".into(),
			Self::Emerge => "e".into(),
			Self::Peel(stream) => format!("p{stream}"),
			Self::Gate => "g".into(),
			Self::Braid => "b".into(),
			Self::Arrive => "a".into(),
			Self::Ready => "k".into(),
			Self::Night => "n".into(),
			Self::Wake => "w".into(),
			Self::Hop => "h".into(),
		})
	}

	/// The mark written as `code`, or a smooth point for anything unknown.
	#[cfg(target_arch = "wasm32")]
	fn parse(code: &str) -> Self {
		let stream = || code.get(1..).and_then(|n| n.parse().ok()).unwrap_or(0);
		match code.as_bytes().first() {
			Some(b'c') => Self::Corner,
			Some(b's') => Self::Strand(stream()),
			Some(b'm') => Self::Merge,
			Some(b'e') => Self::Emerge,
			Some(b'p') => Self::Peel(stream()),
			Some(b'g') => Self::Gate,
			Some(b'b') => Self::Braid,
			Some(b'a') => Self::Arrive,
			Some(b'k') => Self::Ready,
			Some(b'n') => Self::Night,
			Some(b'w') => Self::Wake,
			Some(b'h') => Self::Hop,
			_ => Self::Smooth,
		}
	}
}

/// Whether a waypoint is on the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
	/// Always.
	Always,
	/// Only while this stream is shared.
	Shared(u8),
	/// Only while this stream is not shared.
	Unshared(u8),
}

/// One waypoint in an element's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
	/// Across the box, in thousandths of its width.
	pub x: i32,
	/// Down the box, in thousandths of its height.
	pub y: i32,
	/// A nudge right, in pixels.
	pub dx: i32,
	/// A nudge down, in pixels.
	pub dy: i32,
	/// What the waypoint means.
	pub mark: Mark,
	/// Whether it is on the line.
	pub when: When,
}

impl Way {
	/// The point `x` thousandths across and `y` thousandths down.
	#[must_use]
	pub const fn at(x: i32, y: i32) -> Self {
		Self {
			x,
			y,
			dx: 0,
			dy: 0,
			mark: Mark::Smooth,
			when: When::Always,
		}
	}

	/// The same point, nudged by `dx` and `dy` pixels.
	#[must_use]
	pub const fn by(self, dx: i32, dy: i32) -> Self {
		Self { dx, dy, ..self }
	}

	/// The same point, with a meaning.
	#[must_use]
	pub const fn mark(self, mark: Mark) -> Self {
		Self { mark, ..self }
	}

	/// The same point, on the line only `when`.
	#[must_use]
	pub const fn when(self, when: When) -> Self {
		Self { when, ..self }
	}

	/// The point at (`x`, `y`) on a drawing `width` by `height`.
	#[cfg(not(target_arch = "wasm32"))]
	#[must_use]
	pub fn on(width: f64, height: f64, x: f64, y: f64) -> Self {
		Self::at(thousandths(x / width), thousandths(y / height))
	}
}

/// `share` of a box, in whole thousandths.
#[cfg(not(target_arch = "wasm32"))]
fn thousandths(share: f64) -> i32 {
	// Waypoints sit within a few boxes of their element, so this never
	// overflows.
	#[allow(clippy::cast_possible_truncation)]
	let value = (share * 1000.0).round() as i32;
	value
}

/// The waypoints as a `data-spine` value.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn write(ways: &[Way]) -> String {
	use std::fmt::Write as _;

	ways.iter()
		.map(|way| {
			let mut text = format!("{},{}", way.x, way.y);
			if way.dx != 0 || way.dy != 0 {
				let _ = write!(text, "@{},{}", way.dx, way.dy);
			}
			if let Some(code) = way.mark.code() {
				text.push(':');
				text.push_str(&code);
			}
			match way.when {
				When::Always => {}
				When::Shared(stream) => {
					let _ = write!(text, "?{stream}");
				}
				When::Unshared(stream) => {
					let _ = write!(text, "!{stream}");
				}
			}
			text
		})
		.collect::<Vec<_>>()
		.join(" ")
}

/// Strand tails as a `data-tail` value: each stream and its waypoints.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn write_tails(tails: &[(u8, Vec<Way>)]) -> String {
	tails
		.iter()
		.map(|(stream, ways)| format!("{stream}={}", write(ways)))
		.collect::<Vec<_>>()
		.join("|")
}

/// The waypoints in a `data-spine` value; anything malformed is skipped.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn read(text: &str) -> Vec<Way> {
	text.split_ascii_whitespace().filter_map(read_one).collect()
}

/// The tails in a `data-tail` value.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn read_tails(text: &str) -> Vec<(u8, Vec<Way>)> {
	text.split('|')
		.filter_map(|tail| {
			let (stream, ways) = tail.split_once('=')?;
			Some((stream.trim().parse().ok()?, read(ways)))
		})
		.collect()
}

#[cfg(target_arch = "wasm32")]
fn read_one(text: &str) -> Option<Way> {
	let (text, when) = match text.bytes().position(|byte| byte == b'?' || byte == b'!') {
		Some(at) => {
			let stream = text.get(at + 1..)?.parse().ok()?;
			let when = if text.as_bytes()[at] == b'?' {
				When::Shared(stream)
			} else {
				When::Unshared(stream)
			};
			(text.get(..at)?, when)
		}
		None => (text, When::Always),
	};
	let (place, mark) = match text.split_once(':') {
		Some((place, code)) => (place, Mark::parse(code)),
		None => (text, Mark::Smooth),
	};
	let (at, by) = match place.split_once('@') {
		Some((at, by)) => (at, Some(by)),
		None => (place, None),
	};
	let pair = |text: &str| -> Option<(i32, i32)> {
		let (a, b) = text.split_once(',')?;
		Some((a.parse().ok()?, b.parse().ok()?))
	};
	let (x, y) = pair(at)?;
	let (dx, dy) = match by {
		Some(by) => pair(by)?,
		None => (0, 0),
	};
	Some(Way {
		x,
		y,
		dx,
		dy,
		mark,
		when,
	})
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
	use super::*;

	#[test]
	fn waypoints_are_written_in_whole_numbers() {
		let ways = [
			Way::at(500, 1000).by(0, 24).mark(Mark::Corner),
			Way::on(640.0, 400.0, 320.0, 100.0),
			Way::at(0, 0).mark(Mark::Peel(3)),
			Way::at(10, 20).mark(Mark::Corner).when(When::Shared(1)),
			Way::at(30, 40).by(-2, 0).when(When::Unshared(2)),
		];
		assert_eq!(
			write(&ways),
			"500,1000@0,24:c 500,250 0,0:p3 10,20:c?1 30,40@-2,0!2"
		);
		assert_eq!(
			write_tails(&[
				(0, vec![Way::at(1, 2)]),
				(2, vec![Way::at(3, 4).mark(Mark::Gate)])
			]),
			"0=1,2|2=3,4:g"
		);
	}
}
