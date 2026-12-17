//! The journey: the home page's one violet line, drawn as the page scrolls,
//! with the coral dot (the visitor) riding its tip.
//!
//! The scenes write their waypoints into the page (see [`crate::spine`]).
//! This module places them on the real layout, runs a smooth line through
//! them, and maps the scroll position to a length along it, so the tip stays
//! a little below the middle of the window: where the line runs sideways or
//! loops, scroll is spent on the line's length instead, so the dot neither
//! races nor stalls. The day's strands follow in a bundle, wind into the
//! notebook, leave it for their switches, and braid into the suggestion.
//!
//! Scrolling stays native: one passive scroll listener sets where the dot
//! should be, and one animation frame loop eases it there, then sleeps. Only
//! `stroke-dashoffset`, `transform` and `opacity` change while it runs. The
//! line is decorative and hidden from assistive technology; under reduced
//! motion it is drawn once, whole.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::AddEventListenerOptions;
use web_sys::Document;
use web_sys::Element;
use web_sys::HtmlElement;
use web_sys::HtmlInputElement;
use web_sys::ResizeObserver;
use web_sys::Window;

use crate::spine;
use crate::spine::Mark;

const SVG: &str = "http://www.w3.org/2000/svg";

/// Below this width the scenes stack, and the line takes the phone route.
const NARROW: f64 = 900.0;

/// Where the dot rides, as a share of the window's height from the top.
const RIDE: f64 = 0.62;

/// Scroll spent per pixel of line where it runs sideways or up: the dot
/// never moves faster than `1 / PACE` times the scroll.
const PACE: f64 = 0.32;

/// The dot's ease toward where it should be, in milliseconds.
const EASE: f64 = 70.0;

/// Past this many pixels of line behind, the dot jumps instead of easing.
const SNAP: f64 = 2400.0;

/// Samples per path element, so a frame repaints one short piece of line.
const CHUNK: usize = 90;

/// How far each strand runs beside the line, by stream.
const BESIDE: [f64; 4] = [9.0, -9.0, 18.0, -18.0];

/// The dot's radius, in pixels.
const DOT: f64 = 8.0;

/// The streams' switches, by stream.
const SWITCHES: [&str; 4] = ["share-0", "share-1", "share-2", "share-3"];

#[derive(Clone, Copy, Debug, Default)]
struct Pt {
	x: f64,
	y: f64,
}

impl Pt {
	fn new(x: f64, y: f64) -> Self {
		Self { x, y }
	}

	fn minus(self, other: Self) -> Self {
		Self::new(self.x - other.x, self.y - other.y)
	}

	fn plus(self, other: Self) -> Self {
		Self::new(self.x + other.x, self.y + other.y)
	}

	fn times(self, by: f64) -> Self {
		Self::new(self.x * by, self.y * by)
	}

	fn length(self) -> f64 {
		(self.x * self.x + self.y * self.y).sqrt()
	}

	fn unit(self) -> Self {
		let length = self.length();
		if length > 1e-6 {
			self.times(1.0 / length)
		} else {
			Self::default()
		}
	}

	/// This direction turned a quarter clockwise.
	fn normal(self) -> Self {
		Self::new(-self.y, self.x)
	}

	fn lerp(self, other: Self, by: f64) -> Self {
		self.plus(other.minus(self).times(by))
	}
}

/// A polyline and the distance along it at each point.
#[derive(Default)]
struct Line {
	points: Vec<Pt>,
	along: Vec<f64>,
}

impl Line {
	/// A smooth line through `ways`, sharp where a way is a corner. Also
	/// returns the index of each way's point.
	fn through(ways: &[(Pt, bool)]) -> (Self, Vec<usize>) {
		let mut points = Vec::new();
		let mut at = Vec::with_capacity(ways.len());
		let Some(first) = ways.first() else {
			return (Self::default(), at);
		};
		points.push(first.0);
		at.push(0);
		// The direction through each waypoint. Per axis, a waypoint where the
		// line turns back, or where a straight run along the rail begins or
		// ends, is crossed level, so the curve never bulges past its
		// waypoints: it cannot swing off screen or across the words beside a
		// rail.
		let heading = |index: usize| -> Pt {
			if ways[index].1 {
				return Pt::default();
			}
			let here = ways[index].0;
			let before = here.minus(ways[index.saturating_sub(1)].0);
			let after = ways[(index + 1).min(ways.len() - 1)].0.minus(here);
			let (before, after) = match (index, ways.len() - 1 - index) {
				(0, _) => (after, after),
				(_, 0) => (before, before),
				_ => (before, after),
			};
			let level = |a: f64, b: f64| if a * b > 0.0 { a + b } else { 0.0 };
			Pt {
				x: level(before.x, after.x),
				y: level(before.y, after.y),
			}
			.unit()
		};
		for index in 0..ways.len().saturating_sub(1) {
			let (from, to) = (ways[index].0, ways[index + 1].0);
			let span = to.minus(from).length();
			let (leave, arrive) = (heading(index).times(span), heading(index + 1).times(span));
			let steps = count(span / 2.5).max(1);
			for step in 1..=steps {
				let t = f64::from(u32::try_from(step).unwrap_or(1))
					/ f64::from(u32::try_from(steps).unwrap_or(1));
				let (t2, t3) = (t * t, t * t * t);
				let point = from
					.times(2.0 * t3 - 3.0 * t2 + 1.0)
					.plus(leave.times(t3 - 2.0 * t2 + t))
					.plus(to.times(-2.0 * t3 + 3.0 * t2))
					.plus(arrive.times(t3 - t2));
				points.push(point);
			}
			at.push(points.len() - 1);
		}
		(Self::from_points(points), at)
	}

	fn from_points(points: Vec<Pt>) -> Self {
		let mut along = Vec::with_capacity(points.len());
		let mut total = 0.0;
		for (index, point) in points.iter().enumerate() {
			if index > 0 {
				total += point.minus(points[index - 1]).length();
			}
			along.push(total);
		}
		Self { points, along }
	}

	fn total(&self) -> f64 {
		self.along.last().copied().unwrap_or(0.0)
	}

	/// The index of the last point at or before `distance` along.
	fn index_at(&self, distance: f64) -> usize {
		self.along
			.partition_point(|&a| a <= distance)
			.saturating_sub(1)
	}

	/// The point `distance` along the line.
	fn at(&self, distance: f64) -> Pt {
		let Some(&last) = self.points.last() else {
			return Pt::default();
		};
		let index = self.index_at(distance);
		if index + 1 >= self.points.len() {
			return last;
		}
		let (a, b) = (self.along[index], self.along[index + 1]);
		let share = if b > a { (distance - a) / (b - a) } else { 0.0 };
		self.points[index].lerp(self.points[index + 1], within(share, 0.0, 1.0))
	}

	/// The points averaged over `reach` neighbours on each side.
	fn smoothed(&self, reach: usize) -> Vec<Pt> {
		let count = self.points.len();
		let mut sums = Vec::with_capacity(count + 1);
		sums.push(Pt::default());
		for point in &self.points {
			let last = sums[sums.len() - 1];
			sums.push(last.plus(*point));
		}
		(0..count)
			.map(|index| {
				let from = index.saturating_sub(reach);
				let to = (index + reach + 1).min(count);
				let n = f64::from(u32::try_from(to - from).unwrap_or(1));
				sums[to].minus(sums[from]).times(1.0 / n)
			})
			.collect()
	}

	/// The path data for points `from` to `to`.
	fn data(&self, from: usize, to: usize) -> String {
		let mut data = String::with_capacity((to - from + 1) * 12);
		for (index, point) in self.points[from..=to].iter().enumerate() {
			data.push(if index == 0 { 'M' } else { 'L' });
			number(&mut data, point.x);
			data.push(' ');
			number(&mut data, point.y);
		}
		data
	}
}

/// How many whole steps fit in `amount`.
fn count(amount: f64) -> usize {
	// Lines are at most a few tens of thousands of pixels long.
	#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
	let steps = amount.max(0.0).ceil() as usize;
	steps
}

/// Writes `value` to one decimal place, without the float formatter.
fn number(out: &mut String, value: f64) {
	#[allow(clippy::cast_possible_truncation)]
	let tenths = (value * 10.0 + if value < 0.0 { -0.5 } else { 0.5 }) as i64;
	if tenths < 0 {
		out.push('-');
	}
	let tenths = tenths.unsigned_abs();
	let mut digits = [0u8; 20];
	let mut at = digits.len();
	let mut whole = tenths / 10;
	loop {
		at -= 1;
		digits[at] = b'0' + u8::try_from(whole % 10).unwrap_or(0);
		whole /= 10;
		if whole == 0 {
			break;
		}
	}
	out.push_str(std::str::from_utf8(&digits[at..]).unwrap_or("0"));
	let rest = tenths % 10;
	if rest != 0 {
		out.push('.');
		out.push(char::from(b'0' + u8::try_from(rest).unwrap_or(0)));
	}
}

/// `value` kept between `low` and `high`. `f64::clamp` would do, but its
/// check formats floats, and that machinery is most of a Wasm bundle.
fn within(value: f64, low: f64, high: f64) -> f64 {
	value.max(low).min(high)
}

/// `value` eased in and out, from 0 to 1.
fn ease(value: f64) -> f64 {
	let v = within(value, 0.0, 1.0);
	v * v * (3.0 - 2.0 * v)
}

/// A stretch of drawn path and how much of it is showing.
struct Piece {
	path: Element,
	/// Where along the main line (or the strand's clock) it starts and ends.
	from: f64,
	to: f64,
	/// For strands, the clock at each point and the length there.
	clock: Vec<f64>,
	along: Vec<f64>,
	shown: f64,
}

impl Piece {
	fn length(&self) -> f64 {
		self.along.last().copied().unwrap_or(self.to - self.from)
	}

	/// Shows as much as `at` along the line has reached.
	fn show(&mut self, at: f64) {
		let drawn = if self.clock.is_empty() {
			within(at - self.from, 0.0, self.to - self.from)
		} else {
			let index = self.clock.partition_point(|&c| c <= at);
			if index == 0 {
				0.0
			} else if index >= self.clock.len() {
				self.length()
			} else {
				let (c0, c1) = (self.clock[index - 1], self.clock[index]);
				let share = if c1 > c0 { (at - c0) / (c1 - c0) } else { 1.0 };
				self.along[index - 1] + (self.along[index] - self.along[index - 1]) * share
			}
		};
		if (drawn - self.shown).abs() < 0.05 {
			return;
		}
		self.shown = drawn;
		let mut offset = String::new();
		// Nothing drawn moves the dash wholly off the path, round cap and all.
		let hidden = if drawn < 0.05 { 3.0 } else { 0.0 };
		number(&mut offset, self.length() + 1.0 + hidden - drawn);
		let _ = self.path.set_attribute("stroke-dashoffset", &offset);
	}
}

/// A piece of a drawing that appears as the dot passes.
struct Pop {
	element: Element,
	at: f64,
	on: Option<bool>,
}

/// The notebook's moving parts and the stretch of line that closes it.
struct Book {
	cover: HtmlElement,
	strap: HtmlElement,
	lock: HtmlElement,
	from: f64,
	to: f64,
	shown: f64,
}

/// Everything measured from the layout.
#[derive(Default)]
struct Drawing {
	line: Line,
	/// The scroll key at each point of the line: how far the page must
	/// scroll for the dot to get there.
	keys: Vec<f64>,
	/// The page's top, in page coordinates.
	top: f64,
	/// Where the line stops and the dot hops alone.
	hop: f64,
	pieces: Vec<Piece>,
	pops: Vec<Pop>,
	book: Option<Book>,
	eyes: Option<(HtmlElement, Pt)>,
	/// The sun's centre and the dot's scale once it is the sun.
	sun: Option<(Pt, f64)>,
	dot: Option<Element>,
	/// whelmo's mark, and whether it is lit: the line has reached it.
	mark: Option<(Element, Option<bool>)>,
	/// The page's full height when measured. Read each frame, it would
	/// force a layout after the last frame's writes.
	page: f64,
}

/// The journey's state between frames.
struct Journey {
	window: Window,
	doc: Document,
	home: Element,
	drawing: Drawing,
	at: f64,
	aim: f64,
	last: Option<f64>,
	running: bool,
	stale: bool,
	still: bool,
	/// The stream whose switch just flipped: the measure the flip asks for
	/// rebuilds its strand, and the new strand shakes.
	twitch: Option<usize>,
}

type Frame = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;

/// Draws the journey on the home page, if this is the home page.
pub fn wire(window: &Window, doc: &Document) {
	let Some(home) = doc.get_element_by_id("home") else {
		return;
	};
	let still = window
		.match_media("(prefers-reduced-motion: reduce)")
		.ok()
		.flatten()
		.is_some_and(|list| list.matches());
	let journey = Rc::new(RefCell::new(Journey {
		window: window.clone(),
		doc: doc.clone(),
		home: home.clone(),
		drawing: Drawing::default(),
		at: 0.0,
		aim: 0.0,
		last: None,
		running: false,
		stale: true,
		still,
		twitch: None,
	}));
	{
		let mut journey = journey.borrow_mut();
		journey.measure();
		journey.aim();
		journey.at = journey.aim;
		journey.draw();
	}
	if let Some(root) = doc.document_element() {
		let _ = root.set_attribute("data-spine", if still { "still" } else { "moving" });
	}

	let frame: Frame = Rc::new(RefCell::new(None));
	{
		let journey = journey.clone();
		let again = frame.clone();
		let window = window.clone();
		*frame.borrow_mut() = Some(Closure::new(move |now: f64| {
			let more = journey.borrow_mut().step(now);
			if more {
				request(&window, &again);
			} else {
				journey.borrow_mut().running = false;
			}
		}));
	}
	let kick = {
		let journey = journey.clone();
		let window = window.clone();
		let frame = frame.clone();
		move |stale: bool| {
			let mut state = journey.borrow_mut();
			state.stale |= stale;
			if !state.stale {
				state.aim();
			}
			if !state.running {
				state.running = true;
				state.last = None;
				drop(state);
				request(&window, &frame);
			}
		}
	};

	if !still {
		let kick = kick.clone();
		let options = AddEventListenerOptions::new();
		options.set_passive(true);
		let scrolled = Closure::<dyn FnMut()>::new(move || kick(false));
		let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
			"scroll",
			scrolled.as_ref().unchecked_ref(),
			&options,
		);
		scrolled.forget();
	}
	{
		let kick = kick.clone();
		let resized = Closure::<dyn FnMut()>::new(move || kick(true));
		if let Ok(observer) = ResizeObserver::new(resized.as_ref().unchecked_ref()) {
			observer.observe(&home);
		}
		resized.forget();
	}
	if let Some(ready) = js_sys::Reflect::get(doc, &"fonts".into())
		.ok()
		.and_then(|fonts| js_sys::Reflect::get(&fonts, &"ready".into()).ok())
		.and_then(|ready| ready.dyn_into::<js_sys::Promise>().ok())
	{
		let kick = kick.clone();
		let loaded = Closure::<dyn FnMut(wasm_bindgen::JsValue)>::new(move |_| kick(true));
		let _ = ready.then(&loaded);
		loaded.forget();
	}
	if let Some(toggle) = doc.get_element_by_id("theme-toggle") {
		let kick = kick.clone();
		let changed = Closure::<dyn FnMut()>::new(move || kick(true));
		let _ = toggle.add_event_listener_with_callback("click", changed.as_ref().unchecked_ref());
		changed.forget();
	}
	for (stream, id) in SWITCHES.iter().enumerate() {
		let Some(switch) = doc.get_element_by_id(id) else {
			continue;
		};
		let kick = kick.clone();
		let doc = doc.clone();
		let journey = journey.clone();
		let flipped = Closure::<dyn FnMut()>::new(move || {
			journey.borrow_mut().twitch = Some(stream);
			speak(&doc);
			kick(true);
		});
		let _ = switch.add_event_listener_with_callback("change", flipped.as_ref().unchecked_ref());
		flipped.forget();
	}
}

fn request(window: &Window, frame: &Frame) {
	if let Some(callback) = frame.borrow().as_ref() {
		let _ = window.request_animation_frame(callback.as_ref().unchecked_ref());
	}
}

/// The id of one part of a stream's strand. Built by hand: the page keeps
/// the formatting machinery out of its Wasm.
fn strand_id(stream: usize, part: &str) -> String {
	let digit = u8::try_from(stream).map_or('0', |stream| char::from(b'0' + stream % 10));
	let mut id = String::from("spine-");
	id.push(digit);
	id.push('-');
	id.push_str(part);
	id
}

/// Reads out the suggestion the switches now give, in the live region.
fn speak(doc: &Document) {
	let Some(live) = doc.get_element_by_id("say-live") else {
		return;
	};
	let Some(said) = doc.get_element_by_id("say") else {
		return;
	};
	let children = said.children();
	for index in 0..children.length() {
		let Some(advice) = children.item(index) else {
			continue;
		};
		if advice.get_bounding_client_rect().height() > 0.0 {
			live.set_text_content(advice.text_content().as_deref());
			return;
		}
	}
}

/// Whether the stream's switch is on.
fn shared(doc: &Document, stream: usize) -> bool {
	doc.get_element_by_id(SWITCHES[stream])
		.and_then(|input| input.dyn_into::<HtmlInputElement>().ok())
		.is_some_and(|input| input.checked())
}

/// One measured waypoint.
struct Placed {
	at: Pt,
	mark: Mark,
}

/// A strand's own waypoints after it leaves the line, in page coordinates.
type Tails = [Vec<Placed>; 4];

impl Journey {
	/// The element's box relative to the page's own top left.
	fn frame_of(&self, element: &Element) -> (Pt, Pt) {
		let home = self.home.get_bounding_client_rect();
		let rect = element.get_bounding_client_rect();
		(
			Pt::new(rect.left() - home.left(), rect.top() - home.top()),
			Pt::new(rect.width(), rect.height()),
		)
	}

	fn place(origin: Pt, size: Pt, way: &spine::Way, rise: f64) -> Pt {
		let lift = if way.mark == Mark::Rise { rise } else { 1.0 };
		Pt::new(
			origin.x + size.x * f64::from(way.x) / 1000.0 + f64::from(way.dx),
			origin.y + size.y * f64::from(way.y) / 1000.0 + f64::from(way.dy) * lift,
		)
	}

	/// Whether the window is narrow enough for the phone route.
	fn narrow(&self) -> bool {
		self.window
			.inner_width()
			.ok()
			.and_then(|width| width.as_f64())
			.is_some_and(|width| width < NARROW)
	}

	/// Every waypoint on the page, in order, and every strand's tail.
	fn waypoints(&self) -> (Vec<Placed>, Tails) {
		let narrow = self.narrow();
		let rise = (0..4).filter(|&stream| shared(&self.doc, stream)).count();
		let rise = f64::from(u32::try_from(rise).unwrap_or(0)) / 4.0;
		let mut ways = Vec::new();
		let mut tails: Tails = Default::default();
		let Ok(found) = self.home.query_selector_all("[data-spine], [data-tail]") else {
			return (ways, tails);
		};
		for index in 0..found.length() {
			let Some(element) = found
				.item(index)
				.and_then(|node| node.dyn_into::<Element>().ok())
			else {
				continue;
			};
			let (origin, size) = self.frame_of(&element);
			if size.x <= 0.0 && size.y <= 0.0 {
				continue;
			}
			let text = narrow
				.then(|| element.get_attribute("data-spine-narrow"))
				.flatten()
				.or_else(|| element.get_attribute("data-spine"));
			if let Some(text) = text {
				for way in spine::read(&text) {
					ways.push(Placed {
						at: Self::place(origin, size, &way, rise),
						mark: way.mark,
					});
				}
			}
			if let Some(text) = element.get_attribute("data-tail") {
				for (stream, list) in spine::read_tails(&text) {
					let Some(tail) = tails.get_mut(usize::from(stream)) else {
						continue;
					};
					tail.extend(list.iter().map(|way| {
						Placed {
							at: Self::place(origin, size, way, rise),
							mark: way.mark,
						}
					}));
				}
			}
		}
		(ways, tails)
	}

	/// Measures the layout and rebuilds the drawing.
	fn measure(&mut self) {
		self.stale = false;
		let twitch = self.twitch.take();
		let (ways, tails) = self.waypoints();
		let corners = ways
			.iter()
			.map(|way| (way.at, way.mark == Mark::Corner))
			.collect::<Vec<_>>();
		let (line, at) = Line::through(&corners);
		let mark_at = |wanted: Mark| -> Option<f64> {
			ways.iter()
				.position(|way| way.mark == wanted)
				.map(|index| line.along[at[index]])
		};
		let total = line.total();
		let hop = mark_at(Mark::Hop).unwrap_or(total);
		let merge = mark_at(Mark::Merge);
		let emerge = mark_at(Mark::Emerge);
		let arrive = mark_at(Mark::Arrive);

		let svg = self.canvas();
		let mut pieces = Vec::new();
		// the line, in short pieces, up to where the dot hops alone
		let end = line.index_at(hop);
		let mut from = 0;
		while from < end {
			let to = (from + CHUNK).min(end);
			let path = self.path(&svg, &line.data(from, to), "spine-line", None);
			let (start, stop) = (line.along[from], line.along[to]);
			dash(&path, stop - start);
			pieces.push(Piece {
				path,
				from: start,
				to: stop,
				clock: Vec::new(),
				along: Vec::new(),
				shown: -1.0,
			});
			from = to;
		}

		// the strands
		let flow = line.smoothed(22);
		for stream in 0..4u8 {
			let (Some(start), Some(peel)) = (
				ways.iter().position(|way| way.mark == Mark::Strand(stream)),
				ways.iter().position(|way| way.mark == Mark::Peel(stream)),
			) else {
				continue;
			};
			let (first, last) = (at[start], at[peel]);
			if first >= last {
				continue;
			}
			let parts = strand(
				&line,
				&flow,
				first,
				last,
				// a tighter bundle in a phone's narrow margin
				BESIDE[usize::from(stream)] * if self.narrow() { 0.55 } else { 1.0 },
				(merge, emerge),
				&tails[usize::from(stream)],
				arrive,
				stream,
			);
			for (part, (points, clock)) in ["a", "b", "c"].iter().zip(parts) {
				if points.len() < 2 {
					continue;
				}
				let shape = Line::from_points(points);
				let id = strand_id(usize::from(stream), part);
				let path = self.path(
					&svg,
					&shape.data(0, shape.points.len() - 1),
					"spine-strand",
					Some(&id),
				);
				if twitch == Some(usize::from(stream)) {
					let _ = path.set_attribute("data-twitch", "");
				}
				dash(&path, shape.total());
				pieces.push(Piece {
					path,
					from: clock.first().copied().unwrap_or(0.0),
					to: clock.last().copied().unwrap_or(0.0),
					clock,
					along: shape.along,
					shown: -1.0,
				});
			}
		}

		// the dot, on its own small surface over the drawing
		let dot = self.dot();

		// what appears as the dot passes
		let mut pops = Vec::new();
		if let Ok(found) = self.home.query_selector_all("[data-pop]") {
			for index in 0..found.length() {
				let Some(element) = found
					.item(index)
					.and_then(|node| node.dyn_into::<Element>().ok())
				else {
					continue;
				};
				let Some(way) = element
					.get_attribute("data-pop")
					.and_then(|text| spine::read(&text).into_iter().next())
				else {
					continue;
				};
				let (origin, size) = self.frame_of(&element);
				let point = Self::place(origin, size, &way, 1.0);
				// It grows from where it sits, not from the middle of its
				// sheet.
				if let Some(style) = element.dyn_ref::<HtmlElement>().map(HtmlElement::style) {
					let mut origin = String::new();
					number(&mut origin, f64::from(way.x) / 10.0);
					origin.push_str("% ");
					number(&mut origin, f64::from(way.y) / 10.0);
					origin.push('%');
					let _ = style.set_property("transform-origin", &origin);
				}
				let nearest = line
					.points
					.iter()
					.enumerate()
					.min_by(|a, b| {
						let (da, db) = (a.1.minus(point).length(), b.1.minus(point).length());
						da.total_cmp(&db)
					})
					.map_or(0, |(index, _)| index);
				pops.push(Pop {
					element,
					at: line.along.get(nearest).copied().unwrap_or(0.0),
					on: None,
				});
			}
		}

		let book = match (merge, emerge) {
			(Some(merge), Some(emerge)) => {
				let part = |id: &str| {
					self.doc
						.get_element_by_id(id)
						.and_then(|element| element.dyn_into::<HtmlElement>().ok())
				};
				match (part("vault-cover"), part("vault-strap"), part("vault-lock")) {
					(Some(cover), Some(strap), Some(lock)) => {
						Some(Book {
							cover,
							strap,
							lock,
							from: merge - 160.0,
							to: emerge + 40.0,
							shown: -1.0,
						})
					}
					_ => None,
				}
			}
			_ => None,
		};

		let eyes = self
			.doc
			.get_element_by_id("agent-eyes")
			.and_then(|element| element.dyn_into::<HtmlElement>().ok())
			.map(|eyes| {
				let (origin, size) = self.frame_of(&eyes);
				let centre = origin.plus(size.times(0.5));
				(eyes, centre)
			});

		let sun = self.doc.get_element_by_id("start-mark").map(|mark| {
			let (_, size) = self.frame_of(&mark);
			let centre = line.points.last().copied().unwrap_or_default();
			(centre, (size.x * 62.0 / 512.0 / DOT).max(1.0))
		});

		let height = self
			.window
			.inner_height()
			.ok()
			.and_then(|height| height.as_f64())
			.unwrap_or(800.0);
		let keys = keys(&line, height);
		let home = self.home.get_bounding_client_rect();
		let scrolled = self.window.scroll_y().unwrap_or(0.0);
		self.drawing = Drawing {
			line,
			keys,
			top: home.top() + scrolled,
			hop,
			pieces,
			pops,
			book,
			eyes,
			sun,
			dot: Some(dot),
			mark: self
				.doc
				.get_element_by_id("start-mark")
				.map(|mark| (mark, None)),
			page: self
				.doc
				.document_element()
				.map_or(0.0, |root| f64::from(root.scroll_height())),
		};
		if self.still {
			self.at = self.drawing.line.total();
		}
	}

	/// A fresh drawing surface the size of the page, replacing the last.
	fn canvas(&self) -> Element {
		if let Some(old) = self.doc.get_element_by_id("spine") {
			old.remove();
		}
		let svg = self.svg("svg");
		svg.set_id("spine");
		let _ = svg.set_attribute("aria-hidden", "true");
		let _ = svg.set_attribute("focusable", "false");
		let (_, size) = self.frame_of(&self.home);
		let mut width = String::new();
		number(&mut width, size.x);
		let mut height = String::new();
		number(&mut height, size.y);
		let _ = svg.set_attribute("width", &width);
		let _ = svg.set_attribute("height", &height);
		let _ = svg.set_attribute("viewBox", &["0 0 ", &width, " ", &height].concat());
		let _ = self.home.prepend_with_node_1(&svg);
		svg
	}

	fn svg(&self, tag: &str) -> Element {
		let Ok(element) = self.doc.create_element_ns(Some(SVG), tag) else {
			unreachable!();
		};
		element
	}

	fn path(&self, svg: &Element, data: &str, class: &str, id: Option<&str>) -> Element {
		let path = self.svg("path");
		let _ = path.set_attribute("d", data);
		let _ = path.set_attribute("class", class);
		if let Some(id) = id {
			path.set_id(id);
		}
		let _ = svg.append_child(&path);
		path
	}

	/// The dot: a small drawing of its own, moved by a transform. Moving a
	/// mark inside the page-tall line drawing would have Safari repaint the
	/// whole drawing, and the page under it, every frame.
	fn dot(&self) -> Element {
		if let Some(old) = self.doc.get_element_by_id("spine-dot") {
			old.remove();
		}
		let dot = self.svg("svg");
		dot.set_id("spine-dot");
		let _ = dot.set_attribute("aria-hidden", "true");
		let _ = dot.set_attribute("focusable", "false");
		let _ = dot.set_attribute("width", "24");
		let _ = dot.set_attribute("height", "24");
		let _ = dot.set_attribute("viewBox", "-12 -12 24 24");
		for (class, radius) in [("spine-halo", "11"), ("spine-you", "8")] {
			let circle = self.svg("circle");
			let _ = circle.set_attribute("class", class);
			let _ = circle.set_attribute("r", radius);
			let _ = dot.append_child(&circle);
		}
		let _ = self.home.prepend_with_node_1(&dot);
		dot
	}

	/// Sets where the dot should be from the scroll position.
	fn aim(&mut self) {
		let drawing = &self.drawing;
		let total = drawing.line.total();
		if self.still || drawing.keys.is_empty() {
			self.aim = total;
			return;
		}
		let scrolled = self.window.scroll_y().unwrap_or(0.0);
		let height = self
			.window
			.inner_height()
			.ok()
			.and_then(|height| height.as_f64())
			.unwrap_or(800.0);
		let bottom = drawing.page - height;
		if scrolled >= bottom - 2.0 {
			self.aim = total;
			return;
		}
		// At the top the dot waits beside the headline, then falls in to
		// ride a little below the middle of the window.
		let start = drawing.keys[0];
		let riding = scrolled + height * RIDE - drawing.top;
		let settle = ease(scrolled / (height * 0.5));
		let key = start + (riding.max(start) - start) * settle;
		let index = drawing.keys.partition_point(|&k| k < key);
		self.aim = if index == 0 {
			0.0
		} else if index >= drawing.keys.len() {
			total
		} else {
			let (k0, k1) = (drawing.keys[index - 1], drawing.keys[index]);
			let share = if k1 > k0 { (key - k0) / (k1 - k0) } else { 0.0 };
			let (a0, a1) = (drawing.line.along[index - 1], drawing.line.along[index]);
			a0 + (a1 - a0) * share
		};
	}

	/// One frame: re-measure if the layout changed, ease the dot toward its
	/// aim, draw. Returns whether another frame is needed.
	fn step(&mut self, now: f64) -> bool {
		if self.stale {
			self.measure();
			for piece in &mut self.drawing.pieces {
				piece.shown = -1.0;
			}
		}
		self.aim();
		let elapsed = self.last.map_or(16.0, |last| within(now - last, 0.0, 64.0));
		self.last = Some(now);
		let gap = self.aim - self.at;
		if gap.abs() > SNAP || self.still {
			self.at = self.aim;
		} else {
			self.at += gap * elapsed / (EASE + elapsed);
			if (self.aim - self.at).abs() < 0.3 {
				self.at = self.aim;
			}
		}
		self.draw();
		(self.aim - self.at).abs() > 0.0
	}

	/// Draws everything as far as the dot has come.
	fn draw(&mut self) {
		let at = self.at;
		let drawing = &mut self.drawing;
		let hop = drawing.hop;
		for piece in &mut drawing.pieces {
			if piece.clock.is_empty() {
				piece.show(at.min(hop));
			} else {
				piece.show(at);
			}
		}

		let mut place = drawing.line.at(at);
		let mut scale = 1.0;
		if let Some((sun, grown)) = drawing.sun {
			let total = drawing.line.total();
			if at > hop && total > hop {
				let share = within((at - hop) / (total - hop), 0.0, 1.0);
				scale = 1.0 + (grown - 1.0) * share * share;
				if share >= 1.0 {
					place = sun;
				}
			}
		}
		if let Some(dot) = &drawing.dot {
			// The surface is 24px square and scales about its centre.
			let mut transform = String::from("transform:translate(");
			number(&mut transform, place.x - 12.0);
			transform.push_str("px,");
			number(&mut transform, place.y - 12.0);
			transform.push_str("px) scale(");
			number(&mut transform, scale);
			transform.push(')');
			let _ = dot.set_attribute("style", &transform);
		}
		let lit = at >= drawing.line.total() - 0.5;
		if let Some((mark, shown)) = &mut drawing.mark
			&& *shown != Some(lit)
		{
			*shown = Some(lit);
			let _ = if lit {
				mark.set_attribute("data-lit", "")
			} else {
				mark.remove_attribute("data-lit")
			};
		}

		for pop in &mut drawing.pops {
			let on = self.still || at >= pop.at;
			if pop.on != Some(on) {
				pop.on = Some(on);
				let _ = if on {
					pop.element.set_attribute("data-on", "")
				} else {
					pop.element.remove_attribute("data-on")
				};
			}
		}

		if let Some(book) = &mut drawing.book {
			let shut = if self.still {
				1.0
			} else {
				within((at - book.from) / (book.to - book.from), 0.0, 1.0)
			};
			if (shut - book.shown).abs() > 0.001 {
				book.shown = shut;
				let cover = ease(shut / 0.55);
				let strap = ease((shut - 0.5) / 0.25);
				let lock = ease((shut - 0.72) / 0.28);
				let mut turn = String::from("scaleX(");
				number_fine(&mut turn, -1.0 + 2.0 * cover);
				turn.push(')');
				let _ = book.cover.style().set_property("transform", &turn);
				let mut drop = String::from("scaleY(");
				number_fine(&mut drop, strap);
				drop.push(')');
				let _ = book.strap.style().set_property("transform", &drop);
				let mut fall = String::from("translateY(");
				number(&mut fall, (1.0 - lock) * -28.0);
				fall.push_str("px)");
				let _ = book.lock.style().set_property("transform", &fall);
				let mut seen = String::new();
				number_fine(&mut seen, lock);
				let _ = book.lock.style().set_property("opacity", &seen);
			}
		}

		if let Some((eyes, centre)) = &drawing.eyes {
			let toward = place.minus(*centre);
			let reach = (toward.length() / 60.0).min(5.0);
			let look = toward.unit().times(reach);
			let mut transform = String::from("translate(");
			number(&mut transform, look.x);
			transform.push_str("px,");
			number(&mut transform, look.y);
			transform.push_str("px)");
			let _ = eyes.style().set_property("transform", &transform);
		}
	}
}

/// Writes `value` to two decimal places, for scales near one.
fn number_fine(out: &mut String, value: f64) {
	number(out, value * 100.0);
	out.push_str("e-2");
}

/// Dashes a path so its dash offset can draw it from the start.
fn dash(path: &Element, length: f64) {
	let mut dashes = String::new();
	number(&mut dashes, length + 1.0);
	dashes.push(' ');
	number(&mut dashes, length + 8.0);
	let _ = path.set_attribute("stroke-dasharray", &dashes);
	let mut hidden = String::new();
	number(&mut hidden, length + 4.0);
	let _ = path.set_attribute("stroke-dashoffset", &hidden);
}

/// The scroll key at each point of `line`: how far down the page the
/// window's riding line must be for the dot to be there.
///
/// Ideally that is the point's own height, so the dot rides at the same
/// place in the window. But a loop or a sideways run would then race past
/// in no scroll at all, so every pixel of line costs at least [`PACE`]
/// pixels of scroll, and the dot is let ride higher or lower in the window,
/// within `height` (the window's), to make up the difference. A backward
/// pass finds how early each run must start for the dot to stay in view; a
/// forward pass then keeps as close to the ideal as that allows.
fn keys(line: &Line, height: f64) -> Vec<f64> {
	// Over about 75px, so a waveform or a scrawl paces like the line it
	// runs along, not like every stroke of it.
	let smooth = line.smoothed(30);
	let count = smooth.len();
	if count == 0 {
		return Vec::new();
	}
	let (above, below) = ((RIDE - 0.12) * height, (0.88 - RIDE) * height);
	let span = |index: usize| smooth[index].minus(smooth[index - 1]).length();
	let mut latest = vec![0.0; count];
	latest[count - 1] = smooth[count - 1].y + above;
	for index in (0..count - 1).rev() {
		latest[index] = f64::min(
			smooth[index].y + above,
			latest[index + 1] - PACE * span(index + 1),
		);
	}
	let mut keys = Vec::with_capacity(count);
	keys.push(f64::max(
		smooth[0].y - below,
		f64::min(smooth[0].y, latest[0]),
	));
	for index in 1..count {
		let earliest = f64::max(
			keys[index - 1] + PACE * span(index),
			smooth[index].y - below,
		);
		keys.push(f64::max(earliest, f64::min(smooth[index].y, latest[index])));
	}
	keys
}

/// One strand's three parts (beside the line and on to its switch, through
/// to the agent, braided into the suggestion), each with its clock.
#[allow(clippy::too_many_arguments)]
fn strand(
	line: &Line,
	flow: &[Pt],
	first: usize,
	last: usize,
	beside: f64,
	(merge, emerge): (Option<f64>, Option<f64>),
	tail: &[Placed],
	arrive: Option<f64>,
	stream: u8,
) -> [(Vec<Pt>, Vec<f64>); 3] {
	let start = line.along[first];
	// How far the strand sits from the line at `distance` along: it peels
	// out after its drawing, winds in to the notebook and out again.
	let apart = |distance: f64| -> f64 {
		let mut share = ease((distance - start) / 90.0);
		if let (Some(merge), Some(emerge)) = (merge, emerge) {
			if distance < emerge {
				share *= ease((merge - distance) / 140.0);
			} else {
				share *= ease((distance - emerge) / 120.0);
			}
		}
		share
	};
	let mut beside_line = Vec::with_capacity(last - first + 1);
	let mut clock = Vec::with_capacity(last - first + 1);
	for index in first..=last {
		let share = apart(line.along[index]);
		let before = flow[index.saturating_sub(3)];
		let after = flow[(index + 3).min(flow.len() - 1)];
		let side = after.minus(before).unit().normal();
		let base = line.points[index].lerp(flow[index], share);
		beside_line.push(base.plus(side.times(beside * share)));
		clock.push(line.along[index]);
	}

	// Its own way: to the switch, through to the agent, then braided.
	let gate = tail.iter().position(|way| way.mark == Mark::Gate);
	let braid = tail.iter().position(|way| way.mark == Mark::Braid);
	let (Some(gate), Some(braid)) = (gate, braid) else {
		return [
			(beside_line, clock),
			(Vec::new(), Vec::new()),
			(Vec::new(), Vec::new()),
		];
	};
	let smooth = |points: Vec<Pt>| -> Vec<Pt> {
		let list = points
			.into_iter()
			.map(|point| (point, false))
			.collect::<Vec<_>>();
		Line::through(&list).0.points
	};
	let places = |ways: &[Placed]| ways.iter().map(|way| way.at).collect::<Vec<_>>();
	// It leaves the bundle round a corner, like a wire bent by hand.
	let leaving = beside_line.last().copied().unwrap_or_default();
	let mut bend = vec![leaving];
	if let Some(first) = tail.first() {
		let (across, down) = (first.at.x - leaving.x, first.at.y - leaving.y);
		let radius = f64::min(30.0, f64::min(down.abs(), across.abs() / 2.0));
		bend.push(Pt::new(leaving.x, first.at.y - radius * down.signum()));
		bend.push(Pt::new(leaving.x + radius * across.signum(), first.at.y));
	}
	bend.extend(places(&tail[..=gate]));
	let to_switch = smooth(bend);
	let through = smooth(places(&tail[gate..braid]));
	let mut braided = smooth(places(&tail[braid..]));

	// the braid: each strand swings across the others, a quarter turn apart
	let braid_line = Line::from_points(braided.clone());
	let reach = braid_line.total().max(1.0);
	let phase = f64::from(stream) * std::f64::consts::FRAC_PI_2;
	for (index, point) in braided.iter_mut().enumerate() {
		let distance = braid_line.along[index];
		let before = braid_line.points[index.saturating_sub(2)];
		let after = braid_line.points[(index + 2).min(braid_line.points.len() - 1)];
		let side = after.minus(before).unit().normal();
		let swell = js_sys::Math::sin(std::f64::consts::PI * distance / reach);
		let swing = js_sys::Math::sin(distance / 9.0 + phase);
		*point = point.plus(side.times(9.0 * swell * swing));
	}

	// The tail keeps time with the line: it reaches the suggestion when the
	// dot reaches the point below it.
	let lengths = [&to_switch, &through, &braided].map(|points| Line::from_points(points.clone()));
	let whole: f64 = lengths.iter().map(Line::total).sum::<f64>().max(1.0);
	let from = line.along[last];
	let until = arrive
		.filter(|&arrive| arrive > from)
		.unwrap_or(from + whole);
	let mut gone = 0.0;
	let mut timed = lengths.map(|part| {
		let clock = part
			.along
			.iter()
			.map(|&a| from + (until - from) * (gone + a) / whole)
			.collect::<Vec<_>>();
		gone += part.total();
		(part.points, clock)
	});

	// the first part runs on from beside the line to the switch
	let [first_part, second, third] = &mut timed;
	beside_line.extend(first_part.0.iter().skip(1).copied());
	clock.extend(first_part.1.iter().skip(1).copied());
	[
		(beside_line, clock),
		std::mem::take(second),
		std::mem::take(third),
	]
}
