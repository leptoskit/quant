//! The journey: the home page's one violet line, drawn as the page scrolls,
//! with the coral dot (the visitor) riding its tip.
//!
//! The scenes write their waypoints into the page (see [`crate::spine`]).
//! This module places them on the real layout, runs a smooth line through
//! them, and maps the scroll position to a length along it, so the tip stays
//! a little below the middle of the window: where the line runs sideways or
//! loops, scroll is spent on the line's length instead, so the dot neither
//! races nor stalls. The day's strands follow in a bundle, wind into the
//! notebook, and come out of it again through their switches to where the
//! stylesheet fans them out to the agents. Past the board it draws
//! tomorrow, whose stretches go the way the picked agent's switches pick:
//! when one flips, or another agent is picked, a spark leaves the agent
//! speaking and runs along the line to the stretch it changes, and the line
//! there draws itself again.
//!
//! The line is drawn into one small drawing per stretch of the page rather
//! than one page-tall one, so a frame repaints only the stretch at the tip.
//!
//! Scrolling stays native: one passive scroll listener sets where the dot
//! should be, and one animation frame loop eases it there, then sleeps. Only
//! `stroke-dashoffset`, `transform`, `opacity` and the dot's circles' centres
//! change while it runs: the dot sits on a page-sized layer that never
//! moves, because moving any layer made the browser rebuild them all. The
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
use crate::spine::When;

const SVG: &str = "http://www.w3.org/2000/svg";

/// Below this width the scenes stack, and the line takes the phone route.
const NARROW: f64 = 900.0;

/// Where the dot rides, as a share of the window's height from the top.
const RIDE: f64 = 0.62;

/// Scenery inks in once its top is this share of the window's height up
/// from the bottom, so nothing waits faint in view for the dot.
const ENTER: f64 = 0.08;

/// Scroll spent per pixel of line where it runs sideways or up: the dot
/// never moves faster than `1 / PACE` times the scroll.
const PACE: f64 = 0.32;

/// The dot's ease toward where it should be, in milliseconds.
const EASE: f64 = 70.0;

/// Past this many pixels of line behind, the dot jumps instead of easing.
const SNAP: f64 = 2400.0;

/// Samples per path element, so a frame repaints one short piece of line.
const CHUNK: usize = 90;

/// The height of the page each drawing of the line covers.
const STRETCH: f64 = 1100.0;

/// How far each strand runs beside the line, by stream.
const BESIDE: [f64; 4] = [9.0, -9.0, 18.0, -18.0];

/// The same in a phone's narrow margin: a tight bundle on one side, in
/// order, so on the rail the strands are places, calls, screen, sleep out
/// from the line and step off to their switches without crossing.
const BESIDE_NARROW: [f64; 4] = [-3.5, -7.0, -10.5, -14.0];

/// How much line before `Ready` the strands take to reach the agent.
const LEAD: f64 = 520.0;

/// A switch's drawing takes this long to travel to the agent, in ms.
const TRAVEL: f64 = 750.0;

/// Picking an agent sends its sparks this soon, in ms.
const PICKED: f64 = 120.0;

/// The agent stays pleased, or put out, this long after, in ms.
const MOOD: f64 = 1100.0;

/// The spark from the agent takes this long to reach tomorrow, in ms,
/// once the drawing has reached the agent.
const HAND: f64 = 600.0;

/// The share of the spark's run spent flying from the agent to the line.
const FLY: f64 = 0.45;

/// Where it lands, the spark bursts over this long, in ms.
const BURST: f64 = 260.0;

/// A changed stretch of tomorrow draws itself again over this long, in ms.
const REDRAW: f64 = 550.0;

/// The dot's radius, in pixels.
const DOT: f64 = 8.0;

/// How many agents there are to pick from.
const AGENTS: usize = 3;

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
	/// For a stretch of tomorrow a stream changes: the stream.
	fix: Option<usize>,
}

impl Piece {
	fn length(&self) -> f64 {
		self.along.last().copied().unwrap_or(self.to - self.from)
	}

	/// How much of it `at` along the line has reached.
	fn reach(&self, at: f64) -> f64 {
		if self.clock.is_empty() {
			return within(at - self.from, 0.0, self.to - self.from);
		}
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
	}

	/// Shows `drawn` pixels of it.
	fn set(&mut self, drawn: f64) {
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

/// The dot's two circles, and where and how large they were last drawn.
struct Dot {
	halo: Element,
	you: Element,
	shown: (Pt, f64),
}

impl Dot {
	/// Draws the dot centred on `place`, `scale` times its size.
	fn show(&mut self, place: Pt, scale: f64) {
		let (was, size) = self.shown;
		if (place.x - was.x).abs() + (place.y - was.y).abs() < 0.1 && (scale - size).abs() < 0.01 {
			return;
		}
		self.shown = (place, scale);
		let mut value = String::new();
		for (circle, radius) in [(&self.halo, 11.0), (&self.you, 8.0)] {
			for (name, amount) in [("cx", place.x), ("cy", place.y), ("r", radius * scale)] {
				value.clear();
				number(&mut value, amount);
				let _ = circle.set_attribute(name, &value);
			}
		}
	}
}

/// A path not yet on the page: its data, its box, and its timing.
struct Pending {
	data: String,
	low: Pt,
	high: Pt,
	class: &'static str,
	id: Option<String>,
	from: f64,
	to: f64,
	clock: Vec<f64>,
	along: Vec<f64>,
	fix: Option<usize>,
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
	shackle: Option<HtmlElement>,
	from: f64,
	to: f64,
	shown: f64,
}

/// A stream's grant just changed for the agent speaking: when its
/// animation started, which way, and how long before the agent sends its
/// spark (the drawing's way to the agent for a flip, a moment when another
/// agent is picked, with nothing to carry).
#[derive(Clone, Copy, Default)]
struct Flip {
	start: Option<f64>,
	on: bool,
	live: bool,
	lead: f64,
}

/// Night: where it falls and lifts along the line, and what darkens.
struct Night {
	falls: f64,
	lifts: f64,
	wash: HtmlElement,
	scene: Element,
	shown: f64,
	dark: Option<bool>,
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
	/// The agent speaking, its pupils and where its eyes are, and where it
	/// sends its sparks from.
	agent: Option<Element>,
	eyes: Option<(HtmlElement, Pt)>,
	speaker: Pt,
	/// Each switch's centre, and each stream's way from it to the agent
	/// speaking: along the strand to the fan, then the agent's wire.
	switches: [Pt; 4],
	through: [Option<Line>; 4],
	/// Each stream's drawing, sent along its strand, and the board it is
	/// placed on.
	tokens: [Option<HtmlElement>; 4],
	board: Pt,
	/// Where along the line each stream's stretch of tomorrow starts and
	/// ends, and the sparks the agent sends there.
	fixes: [Option<(f64, f64)>; 4],
	sparks: [Option<HtmlElement>; 4],
	night: Option<Night>,
	/// The sun's centre and the dot's scale once it is the sun.
	sun: Option<(Pt, f64)>,
	dot: Option<Dot>,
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
	now: f64,
	running: bool,
	stale: bool,
	still: bool,
	flips: [Flip; 4],
	/// The agent's face as last set, and which way it last gulped.
	mood: &'static str,
	gulp: bool,
	tokens_shown: [bool; 4],
	sparks_shown: [bool; 4],
	/// The agent speaking, as last measured.
	picked: usize,
	/// Where the pupils were last moved to.
	pupils: Pt,
	/// The window's size, read only when measuring, never per frame.
	view: Pt,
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
		now: 0.0,
		running: false,
		stale: true,
		still,
		flips: [Flip::default(); 4],
		mood: "",
		gulp: false,
		tokens_shown: [true; 4],
		sparks_shown: [true; 4],
		picked: picked(doc),
		pupils: Pt::new(f64::MAX, f64::MAX),
		view: Pt::default(),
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
				let mut state = journey.borrow_mut();
				state.running = false;
				state.resting(true);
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
				state.resting(false);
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
		// A window that changes only its height leaves the page's box alone.
		let _ = window.add_event_listener_with_callback("resize", resized.as_ref().unchecked_ref());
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
	// Every agent's switches: only the agent speaking shows its own.
	for agent in 0..AGENTS {
		for stream in 0..4 {
			let Some(switch) = doc.get_element_by_id(&grant_id(agent, stream)) else {
				continue;
			};
			let kick = kick.clone();
			let doc = doc.clone();
			let journey = journey.clone();
			let flipped = Closure::<dyn FnMut()>::new(move || {
				{
					let mut state = journey.borrow_mut();
					if !state.still {
						state.flips[stream] = Flip {
							start: None,
							on: shared(&doc, stream),
							live: true,
							lead: TRAVEL,
						};
					}
				}
				speak(&doc);
				kick(true);
			});
			let _ =
				switch.add_event_listener_with_callback("change", flipped.as_ref().unchecked_ref());
			flipped.forget();
		}
	}
	// Picking another agent changes what is shared as a set of flips: each
	// stream the two read differently changes tomorrow, with no drawing to
	// carry, and the new agent sends its sparks at once.
	for agent in 0..AGENTS {
		let Some(radio) = doc.get_element_by_id(&pick_id(agent)) else {
			continue;
		};
		let kick = kick.clone();
		let doc = doc.clone();
		let journey = journey.clone();
		let picked_now = Closure::<dyn FnMut()>::new(move || {
			{
				let mut state = journey.borrow_mut();
				let before = state.picked;
				let now = picked(&doc);
				state.picked = now;
				if !state.still && before != now {
					for stream in 0..4 {
						let (was, is) = (granted(&doc, before, stream), granted(&doc, now, stream));
						if was != is {
							state.flips[stream] = Flip {
								start: None,
								on: is,
								live: true,
								lead: PICKED,
							};
						}
					}
				}
			}
			speak(&doc);
			kick(true);
		});
		let _ =
			radio.add_event_listener_with_callback("change", picked_now.as_ref().unchecked_ref());
		picked_now.forget();
	}
}

/// A window dimension as a number, or `fallback`.
fn read(value: Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>, fallback: f64) -> f64 {
	value
		.ok()
		.and_then(|value| value.as_f64())
		.unwrap_or(fallback)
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

/// The id of a stream's part of the board, `share-N-part`.
fn share_id(stream: usize, part: &str) -> String {
	let mut id = String::from("share-");
	id.push(char::from(b'0' + u8::try_from(stream % 10).unwrap_or(0)));
	id.push('-');
	id.push_str(part);
	id
}

/// `name-K-N`, or `name-K` without a stream: the ids of the agents' parts.
fn agent_part(name: &str, agent: usize, stream: Option<usize>) -> String {
	let digit = |n: usize| char::from(b'0' + u8::try_from(n % 10).unwrap_or(0));
	let mut id = String::from(name);
	id.push('-');
	id.push(digit(agent));
	if let Some(stream) = stream {
		id.push('-');
		id.push(digit(stream));
	}
	id
}

/// The id of an agent's switch for a stream, `grant-K-N`.
fn grant_id(agent: usize, stream: usize) -> String {
	agent_part("grant", agent, Some(stream))
}

/// The id of an agent's radio button, `pick-K`.
fn pick_id(agent: usize) -> String {
	agent_part("pick", agent, None)
}

/// The id of the wire that brings a stream to an agent, `wire-K-N`.
fn wire_id(agent: usize, stream: usize) -> String {
	agent_part("wire", agent, Some(stream))
}

/// The id of an agent's drawing, `agent-K`.
fn agent_id(agent: usize) -> String {
	agent_part("agent", agent, None)
}

/// Whether the input with `id` is checked.
fn checked(doc: &Document, id: &str) -> bool {
	doc.get_element_by_id(id)
		.and_then(|input| input.dyn_into::<HtmlInputElement>().ok())
		.is_some_and(|input| input.checked())
}

/// The agent picked to speak.
fn picked(doc: &Document) -> usize {
	(0..AGENTS)
		.find(|&agent| checked(doc, &pick_id(agent)))
		.unwrap_or(0)
}

/// Whether the agent may read the stream.
fn granted(doc: &Document, agent: usize, stream: usize) -> bool {
	checked(doc, &grant_id(agent, stream))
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

/// Whether the agent speaking may read the stream.
fn shared(doc: &Document, stream: usize) -> bool {
	granted(doc, picked(doc), stream)
}

/// Sets or clears a valueless attribute.
fn flag(element: &Element, name: &str, on: bool) {
	let _ = if on {
		element.set_attribute(name, "")
	} else {
		element.remove_attribute(name)
	};
}

/// `transform: translate(x, y)` in pixels.
fn translate(x: f64, y: f64) -> String {
	let mut text = String::from("translate(");
	number(&mut text, x);
	text.push_str("px,");
	number(&mut text, y);
	text.push_str("px)");
	text
}

/// One measured waypoint: where it is, what it means, and whether the line
/// turns sharply there.
struct Placed {
	at: Pt,
	mark: Mark,
	sharp: bool,
	/// The stream whose stretch of tomorrow it draws.
	fix: Option<u8>,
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

	/// The element with `id`'s centre on the page, if it is there.
	fn centre(&self, id: &str) -> Option<Pt> {
		let element = self.doc.get_element_by_id(id)?;
		let (origin, size) = self.frame_of(&element);
		Some(origin.plus(size.times(0.5)))
	}

	/// Where `way` falls in the box at `origin`, `size` big.
	fn place(origin: Pt, size: Pt, way: &spine::Way) -> (Pt, bool) {
		let x = origin.x + size.x * f64::from(way.x) / 1000.0;
		let y = origin.y + size.y * f64::from(way.y) / 1000.0;
		(
			Pt::new(x + f64::from(way.dx), y + f64::from(way.dy)),
			way.mark == Mark::Corner,
		)
	}

	/// Whether the window is narrow enough for the phone route.
	fn narrow(&self) -> bool {
		self.view.x < NARROW
	}

	/// Every waypoint on the page, in order, and every strand's tail.
	fn waypoints(&self) -> (Vec<Placed>, Tails) {
		let narrow = self.narrow();
		let on = [0, 1, 2, 3].map(|stream| shared(&self.doc, stream));
		// Whether the way is on the line, and the stream it draws for.
		let held = |way: &spine::Way| {
			match way.when {
				When::Always => Some(None),
				When::Shared(stream) => {
					on.get(usize::from(stream))
						.copied()
						.unwrap_or(false)
						.then_some(Some(stream))
				}
				When::Unshared(stream) => {
					(!on.get(usize::from(stream)).copied().unwrap_or(true)).then_some(Some(stream))
				}
			}
		};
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
					let Some(fix) = held(&way) else {
						continue;
					};
					let (at, sharp) = Self::place(origin, size, &way);
					ways.push(Placed {
						at,
						mark: way.mark,
						sharp,
						fix,
					});
				}
			}
			let tail = narrow
				.then(|| element.get_attribute("data-tail-narrow"))
				.flatten()
				.or_else(|| element.get_attribute("data-tail"));
			if let Some(text) = tail {
				for (stream, list) in spine::read_tails(&text) {
					let Some(tail) = tails.get_mut(usize::from(stream)) else {
						continue;
					};
					tail.extend(list.iter().map(|way| {
						let (at, sharp) = Self::place(origin, size, way);
						Placed {
							at,
							mark: way.mark,
							sharp,
							fix: None,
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
		self.view = Pt::new(
			read(self.window.inner_width(), 1200.0),
			read(self.window.inner_height(), 800.0),
		);
		let (ways, tails) = self.waypoints();
		let corners = ways
			.iter()
			.map(|way| (way.at, way.sharp))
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
		let ready = mark_at(Mark::Ready);

		// Each stream's stretch of tomorrow, from the way before its first
		// to the way after its last, as points of the line.
		let mut stretches: [Option<(usize, usize)>; 4] = Default::default();
		for (index, way) in ways.iter().enumerate() {
			let Some(stream) = way.fix.map(usize::from).filter(|&stream| stream < 4) else {
				continue;
			};
			let (before, after) = (index.saturating_sub(1), (index + 1).min(ways.len() - 1));
			let span = stretches.get_mut(stream).and_then(Option::as_mut);
			match span {
				Some(span) => span.1 = at[after],
				None => stretches[stream] = Some((at[before], at[after])),
			}
		}
		// Every night after the first is drawn light on its dark sky.
		let marks = |wanted: Mark| {
			ways.iter()
				.enumerate()
				.filter(move |(_, way)| way.mark == wanted)
		};
		let darks = marks(Mark::Night)
			.zip(marks(Mark::Wake))
			.skip(1)
			.map(|((night, _), (wake, _))| (at[night], at[wake]))
			.collect::<Vec<_>>();
		let cuts = stretches
			.iter()
			.flatten()
			.chain(&darks)
			.flat_map(|&(a, b)| [a, b])
			.collect::<Vec<_>>();

		let mut pending = Vec::new();
		// the line, in short pieces, up to where the dot hops alone, cut
		// where a stretch of tomorrow starts or ends, so each piece is in
		// one stretch or none
		let end = line.index_at(hop);
		let mut from = 0;
		while from < end {
			let mut to = (from + CHUNK).min(end);
			for &cut in &cuts {
				if cut > from && cut < to {
					to = cut;
				}
			}
			let (low, high) = bounds(&line.points[from..=to]);
			let middle = usize::midpoint(from, to);
			let within = |&(a, b): &(usize, usize)| a <= middle && middle <= b;
			pending.push(Pending {
				data: line.data(from, to),
				low,
				high,
				class: if darks.iter().any(within) {
					"spine-line spine-dark"
				} else {
					"spine-line"
				},
				id: None,
				from: line.along[from],
				to: line.along[to],
				clock: Vec::new(),
				along: Vec::new(),
				fix: stretches
					.iter()
					.position(|span| span.as_ref().is_some_and(within)),
			});
			from = to;
		}
		let fixes = stretches.map(|span| span.map(|(a, b)| (line.along[a], line.along[b])));

		// the strands
		let flow = line.smoothed(22);
		let mut through: [Option<Line>; 4] = Default::default();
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
				if self.narrow() {
					BESIDE_NARROW[usize::from(stream)]
				} else {
					BESIDE[usize::from(stream)]
				},
				(merge, emerge),
				&tails[usize::from(stream)],
				(ready, arrive),
				stream,
			);
			let stream = usize::from(stream);
			for (part, (points, clock)) in ["a", "b", "c"].into_iter().zip(parts) {
				if points.len() < 2 {
					continue;
				}
				let shape = Line::from_points(points);
				if part == "b" {
					through[stream] = Some(Line::from_points(shape.points.clone()));
				}
				// The long way beside the line is cut like the line, so a
				// frame repaints only the piece at the tip.
				let size = if part == "a" {
					CHUNK
				} else {
					shape.points.len()
				};
				let mut from = 0;
				let last = shape.points.len() - 1;
				while from < last {
					let to = (from + size).min(last);
					let (low, high) = bounds(&shape.points[from..=to]);
					let base = shape.along[from];
					pending.push(Pending {
						data: shape.data(from, to),
						low,
						high,
						class: "spine-strand",
						// the last piece of each part carries its name
						id: (to == last).then(|| strand_id(stream, part)),
						from: clock[from],
						to: clock[to],
						clock: clock[from..=to].to_vec(),
						along: shape.along[from..=to].iter().map(|a| a - base).collect(),
						fix: None,
					});
					from = to;
				}
			}
		}
		let pieces = self.paint(pending);

		// the dot, on its own small surface over the drawing
		let dot = self.dot();

		// what appears as the dot passes
		let height = self.height();
		let keys = keys(&line, height);
		let pops = self.pops(&line, &keys);

		let book = merge.and_then(|merge| {
			let part = |id: &str| {
				self.doc
					.get_element_by_id(id)
					.and_then(|element| element.dyn_into::<HtmlElement>().ok())
			};
			let shackle = self
				.doc
				.query_selector("#vault-lock [data-part=shackle]")
				.ok()
				.flatten()
				.and_then(|element| element.dyn_into::<HtmlElement>().ok());
			Some(Book {
				cover: part("vault-cover")?,
				strap: part("vault-strap")?,
				lock: part("vault-lock")?,
				shackle,
				from: merge - 30.0,
				to: merge + 100.0,
				shown: -1.0,
			})
		});

		// The agent speaking: it watches, pulls faces and sends the sparks;
		// the others sit still, as they were.
		let speaking = picked(&self.doc);
		if speaking != self.picked || self.drawing.agent.is_none() {
			self.mood = "";
			self.pupils = Pt::new(f64::MAX, f64::MAX);
		}
		self.picked = speaking;
		for other in (0..AGENTS).filter(|&other| other != speaking) {
			if let Some(agent) = self.doc.get_element_by_id(&agent_id(other)) {
				let _ = agent.remove_attribute("data-mood");
				let _ = agent.remove_attribute("data-gulp");
			}
		}
		let agent = self.doc.get_element_by_id(&agent_id(speaking));
		let part = |name: &str| {
			let mut query = String::from("[data-part=");
			query.push_str(name);
			query.push(']');
			agent
				.as_ref()
				.and_then(|agent| agent.query_selector(&query).ok().flatten())
		};
		let eyes = part("pupils")
			.and_then(|element| element.dyn_into::<HtmlElement>().ok())
			.map(|pupils| {
				let centre = part("eyes")
					.map(|eyes| {
						let (origin, size) = self.frame_of(&eyes);
						origin.plus(size.times(0.5))
					})
					.unwrap_or_default();
				(pupils, centre)
			});
		let speaker = agent
			.as_ref()
			.map(|agent| {
				let (origin, size) = self.frame_of(agent);
				origin.plus(size.times(0.5))
			})
			.unwrap_or_default();
		// Each stream's drawing goes on from the fan along the speaking
		// agent's wire, round its two bends.
		for (stream, way) in through.iter_mut().enumerate() {
			let Some(wire) = self.doc.get_element_by_id(&wire_id(speaking, stream)) else {
				continue;
			};
			let (origin, size) = self.frame_of(&wire);
			let far = origin.plus(size);
			// Where the stylesheet bends it: each stream at its own place.
			#[allow(clippy::cast_precision_loss)]
			let bend = 0.2 + 0.2 * stream as f64;
			let bends = if self.narrow() {
				let (from, to) = if wire.has_attribute("data-left") {
					(far.x, origin.x)
				} else {
					(origin.x, far.x)
				};
				let middle = origin.y + size.y * bend;
				[
					Pt::new(from, origin.y),
					Pt::new(from, middle),
					Pt::new(to, middle),
					Pt::new(to, far.y),
				]
			} else {
				let (from, to) = if wire.has_attribute("data-up") {
					(far.y, origin.y)
				} else {
					(origin.y, far.y)
				};
				let middle = origin.x + size.x * (bend - 0.04);
				[
					Pt::new(origin.x, from),
					Pt::new(middle, from),
					Pt::new(middle, to),
					Pt::new(far.x, to),
				]
			};
			let mut points = way.take().map(|line| line.points).unwrap_or_default();
			points.extend(bends);
			*way = Some(Line::from_points(points));
		}
		let mut switches = [Pt::default(); 4];
		let mut tokens: [Option<HtmlElement>; 4] = Default::default();
		let mut sparks: [Option<HtmlElement>; 4] = Default::default();
		let part = |stream: usize, name: &str| {
			self.doc
				.get_element_by_id(&share_id(stream, name))
				.and_then(|element| element.dyn_into::<HtmlElement>().ok())
		};
		for stream in 0..4 {
			switches[stream] = self.centre(&share_id(stream, "switch")).unwrap_or_default();
			tokens[stream] = part(stream, "token");
			sparks[stream] = part(stream, "spark");
		}
		self.tokens_shown = [true; 4];
		self.sparks_shown = [true; 4];
		let board = self
			.doc
			.get_element_by_id("agents-board")
			.map(|board| self.frame_of(&board).0)
			.unwrap_or_default();

		let night = match (
			mark_at(Mark::Night),
			mark_at(Mark::Wake),
			self.doc
				.get_element_by_id("night-wash")
				.and_then(|element| element.dyn_into::<HtmlElement>().ok()),
			self.doc.get_element_by_id("day-night-wrap"),
		) {
			(Some(falls), Some(lifts), Some(wash), Some(scene)) => {
				Some(Night {
					falls,
					lifts,
					wash,
					scene,
					shown: -1.0,
					dark: None,
				})
			}
			_ => None,
		};

		let sun = self.doc.get_element_by_id("start-mark").map(|mark| {
			let (_, size) = self.frame_of(&mark);
			let centre = line.points.last().copied().unwrap_or_default();
			(centre, (size.x * 62.0 / 512.0 / DOT).max(1.0))
		});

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
			agent,
			eyes,
			speaker,
			switches,
			through,
			tokens,
			board,
			fixes,
			sparks,
			night,
			sun,
			dot,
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

	/// The window's height, as last measured.
	fn height(&self) -> f64 {
		self.view.y
	}

	/// The window's width, as last measured.
	fn width(&self) -> f64 {
		self.view.x
	}

	/// Puts the paths on the page, in one small drawing for each stretch of
	/// it, replacing the last set.
	fn paint(&self, pending: Vec<Pending>) -> Vec<Piece> {
		if let Some(old) = self.doc.get_element_by_id("spine") {
			old.remove();
		}
		let Ok(holder) = self.doc.create_element("div") else {
			return Vec::new();
		};
		holder.set_id("spine");
		let _ = holder.set_attribute("aria-hidden", "true");
		// Which stretch of the page each path belongs to, by its middle.
		let stretch = |item: &Pending| -> usize {
			let middle = f64::midpoint(item.low.y, item.high.y).max(0.0) / STRETCH;
			#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
			let index = middle as usize;
			index
		};
		let count = pending
			.iter()
			.map(|item| stretch(item) + 1)
			.max()
			.unwrap_or(0);
		let mut boxes = vec![(Pt::new(f64::MAX, f64::MAX), Pt::new(f64::MIN, f64::MIN)); count];
		for item in &pending {
			let (low, high) = &mut boxes[stretch(item)];
			*low = Pt::new(low.x.min(item.low.x), low.y.min(item.low.y));
			*high = Pt::new(high.x.max(item.high.x), high.y.max(item.high.y));
		}
		let svgs = boxes
			.iter()
			.map(|(low, high)| {
				if low.x > high.x {
					return None;
				}
				let svg = self.svg("svg");
				let _ = svg.set_attribute("class", "spine-stretch");
				let (x, y) = (low.x - 12.0, low.y - 12.0);
				let (w, h) = (high.x - low.x + 24.0, high.y - low.y + 24.0);
				let mut sizes = [String::new(), String::new(), String::new(), String::new()];
				for (text, value) in sizes.iter_mut().zip([x, y, w, h]) {
					number(text, value);
				}
				let [x, y, w, h] = sizes;
				let _ = svg.set_attribute("width", &w);
				let _ = svg.set_attribute("height", &h);
				let _ = svg.set_attribute("viewBox", &[&x, " ", &y, " ", &w, " ", &h].concat());
				let _ = svg.set_attribute("style", &["left:", &x, "px;top:", &y, "px"].concat());
				let _ = holder.append_child(&svg);
				Some(svg)
			})
			.collect::<Vec<_>>();
		let mut pieces = Vec::with_capacity(pending.len());
		for item in pending {
			let Some(svg) = &svgs[stretch(&item)] else {
				continue;
			};
			let path = self.svg("path");
			let _ = path.set_attribute("d", &item.data);
			let _ = path.set_attribute("class", item.class);
			if let Some(id) = &item.id {
				path.set_id(id);
			}
			let _ = svg.append_child(&path);
			let piece = Piece {
				path,
				from: item.from,
				to: item.to,
				clock: item.clock,
				along: item.along,
				shown: -1.0,
				fix: item.fix,
			};
			dash(&piece.path, piece.length());
			pieces.push(piece);
		}
		let _ = self.home.prepend_with_node_1(&holder);
		pieces
	}

	/// Everything marked to appear as the dot passes, and where along the
	/// line it does. Scenery (`data-pencil`) never waits for the dot in
	/// view: it inks in as it comes up into the window, whichever is first.
	fn pops(&self, line: &Line, keys: &[f64]) -> Vec<Pop> {
		let height = self.height();
		let mut pops = Vec::new();
		let Ok(found) = self.home.query_selector_all("[data-pop]") else {
			return pops;
		};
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
			// Left out of this layout: held finished, out of sight.
			if size.x <= 0.0 {
				pops.push(Pop {
					element,
					at: 0.0,
					on: None,
				});
				continue;
			}
			let (point, _) = Self::place(origin, size, &way);
			// It grows from where it sits, not from the middle of its sheet.
			if let Some(style) = element.dyn_ref::<HtmlElement>().map(HtmlElement::style) {
				let mut origin = String::new();
				number(&mut origin, f64::from(way.x) / 10.0);
				origin.push_str("% ");
				number(&mut origin, f64::from(way.y) / 10.0);
				origin.push('%');
				let _ = style.set_property("transform-origin", &origin);
			}
			let mut nearest = 0;
			let mut best = f64::MAX;
			for (index, at) in line.points.iter().enumerate().step_by(3) {
				let distance = at.minus(point).length();
				if distance < best {
					best = distance;
					nearest = index;
				}
			}
			let mut at = line.along.get(nearest).copied().unwrap_or(0.0);
			if element.has_attribute("data-pencil") {
				// The scroll key at which its top is `ENTER` of the window up
				// from the bottom (see `aim`), as a distance along the line.
				let riding = origin.y - height * (1.0 - ENTER - RIDE);
				let index = keys.partition_point(|&key| key < riding);
				if let Some(&entered) = line
					.along
					.get(index.min(line.along.len().saturating_sub(1)))
				{
					at = at.min(entered);
				}
			}
			pops.push(Pop {
				element,
				at,
				on: None,
			});
		}
		pops
	}

	fn svg(&self, tag: &str) -> Element {
		let Ok(element) = self.doc.create_element_ns(Some(SVG), tag) else {
			unreachable!();
		};
		element
	}

	/// The dot: two circles on a clear sheet the size of the page, which
	/// rides on a layer of its own and never moves. Moving the dot changes
	/// only the circles' centres, so a frame redraws a few pixels of that
	/// sheet and never rebuilds the page's layers, as moving a layer would.
	fn dot(&self) -> Option<Dot> {
		if let Some(old) = self.doc.get_element_by_id("spine-ride") {
			old.remove();
		}
		let sheet = self.svg("svg");
		sheet.set_id("spine-ride");
		let _ = sheet.set_attribute("aria-hidden", "true");
		let _ = sheet.set_attribute("focusable", "false");
		let group = self.svg("g");
		group.set_id("spine-dot");
		let circle = |class: &str| {
			let circle = self.svg("circle");
			let _ = circle.set_attribute("class", class);
			let _ = group.append_child(&circle);
			circle
		};
		let dot = Dot {
			halo: circle("spine-halo"),
			you: circle("spine-you"),
			shown: (Pt::new(f64::MAX, f64::MAX), 0.0),
		};
		let _ = sheet.append_child(&group);
		let _ = self.home.prepend_with_node_1(&sheet);
		Some(dot)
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
		let height = self.height();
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
		// Where the line climbs faster than the page scrolls, the point the
		// scroll asks for can sit above the window: aim instead at the next
		// point of the line inside it.
		let line = &self.drawing.line;
		let here = line.index_at(self.aim);
		if !line.points.is_empty() && self.in_view(here, true, 0).is_none() {
			let reach = line.points.len();
			if let Some(index) = self
				.in_view(here, true, reach)
				.or_else(|| self.in_view(here, false, reach))
			{
				self.aim = self.drawing.line.along[index];
			}
		}
	}

	/// Marks the page as at rest, or not. The line boil breathes only at
	/// rest, so no frame of a scroll pays for it.
	fn resting(&self, rest: bool) {
		if let Some(root) = self.doc.document_element() {
			let _ = if rest {
				root.remove_attribute("data-run")
			} else {
				root.set_attribute("data-run", "")
			};
		}
	}

	/// One frame: re-measure if the layout changed, ease the dot toward its
	/// aim, draw. Returns whether another frame is needed.
	fn step(&mut self, now: f64) -> bool {
		self.now = now;
		if self.stale {
			self.measure();
		}
		self.aim();
		// The ease counts time, not frames, so slow frames close more of
		// the gap.
		let elapsed = self
			.last
			.map_or(16.0, |last| within(now - last, 0.0, 250.0));
		self.last = Some(now);
		let gap = self.aim - self.at;
		if gap.abs() > SNAP || self.still {
			self.at = self.aim;
		} else {
			self.at += gap * elapsed / (EASE + elapsed);
			if (self.aim - self.at).abs() < 0.3 {
				self.at = self.aim;
			}
			self.keep_in_view();
		}
		let mut busy = false;
		for flip in &mut self.flips {
			if flip.live && flip.start.is_none() {
				flip.start = Some(now);
			}
			if flip.live
				&& flip
					.start
					.is_some_and(|start| now - start > flip.lead + MOOD.max(HAND + REDRAW))
			{
				flip.live = false;
			}
			busy |= flip.live;
		}
		self.draw();
		busy || (self.aim - self.at).abs() > 0.0
	}

	/// The index of the first point of the line in the window, looking
	/// from `from` forward (or back) along it, within `steps` points.
	fn in_view(&self, from: usize, forward: bool, steps: usize) -> Option<usize> {
		let line = &self.drawing.line;
		let scrolled = self.window.scroll_y().unwrap_or(0.0);
		let (height, width) = (self.height(), self.width());
		let (top, margin) = (self.drawing.top, DOT * 2.0);
		let seen = |index: usize| {
			let point = line.points[index];
			let y = point.y + top - scrolled;
			y >= margin && y <= height - margin && point.x >= 0.0 && point.x <= width
		};
		let last = line.points.len().checked_sub(1)?;
		let from = from.min(last);
		if forward {
			(from..=last.min(from + steps)).find(|&index| seen(index))
		} else {
			(from.saturating_sub(steps)..=from)
				.rev()
				.find(|&index| seen(index))
		}
	}

	/// However slow the frames, the dot is in the window on every frame it
	/// paints: if easing would leave it outside, it moves on along the line,
	/// towards where it is going, to the first point inside.
	fn keep_in_view(&mut self) {
		let line = &self.drawing.line;
		if line.points.is_empty() {
			return;
		}
		let (from, to) = (line.index_at(self.at), line.index_at(self.aim));
		if self.in_view(from, true, 0).is_some() {
			return;
		}
		let forward = to >= from;
		let steps = from.abs_diff(to);
		if let Some(index) = self.in_view(from, forward, steps) {
			self.at = self.drawing.line.along[index];
		} else {
			self.at = self.aim;
		}
	}

	/// How far through its journey the stream's drawing is, if it is
	/// travelling, and which way.
	fn travel(&self, stream: usize) -> Option<(f64, bool)> {
		let flip = self.flips[stream];
		let start = flip.start?;
		(flip.live && flip.lead > PICKED && self.now - start < flip.lead)
			.then(|| (ease((self.now - start) / flip.lead), flip.on))
	}

	/// How long ago the stream's switch flipped, and which way, while its
	/// flip plays.
	fn since(&self, stream: usize) -> Option<(f64, bool)> {
		let flip = self.flips[stream];
		let start = flip.start?;
		flip.live.then_some((self.now - start, flip.on))
	}

	/// How long since the agent sent the stream's spark into tomorrow, in
	/// ms, while it flies or bursts.
	fn hand(&self, stream: usize) -> Option<f64> {
		let (since, on) = self.since(stream)?;
		let lead = self.flips[stream].lead;
		(on && (lead..lead + HAND + BURST).contains(&since)).then_some(since - lead)
	}

	/// How much of the stream's stretch of tomorrow is drawn again after a
	/// flip, if it is still being drawn: once the spark lands, or at once
	/// when the stream is taken back.
	fn redraw(&self, stream: usize) -> Option<f64> {
		let (since, on) = self.since(stream)?;
		let begin = if on {
			self.flips[stream].lead + HAND
		} else {
			0.0
		};
		(since < begin + REDRAW).then(|| ease((since - begin) / REDRAW))
	}

	/// Draws everything as far as the dot has come.
	fn draw(&mut self) {
		let at = self.at;
		let still = self.still;
		let travels = [0, 1, 2, 3].map(|stream| self.travel(stream));
		let redraws = [0, 1, 2, 3].map(|stream| self.redraw(stream));
		let hands = [0, 1, 2, 3].map(|stream| self.hand(stream));
		let drawing = &mut self.drawing;
		let hop = drawing.hop;
		for piece in &mut drawing.pieces {
			let mut drawn = piece.reach(if piece.clock.is_empty() {
				at.min(hop)
			} else {
				at
			});
			// A changed stretch of tomorrow draws itself again from its start.
			if let Some(stream) = piece.fix
				&& let (Some(progress), Some((from, to))) = (redraws[stream], drawing.fixes[stream])
			{
				drawn = drawn.min((from + (to - from) * progress - piece.from).max(0.0));
			}
			piece.set(drawn);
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
		if let Some(dot) = &mut drawing.dot {
			dot.show(place, scale);
		}
		let lit = at >= drawing.line.total() - 0.5;
		if let Some((mark, shown)) = &mut drawing.mark
			&& *shown != Some(lit)
		{
			*shown = Some(lit);
			flag(mark, "data-lit", lit);
		}

		for pop in &mut drawing.pops {
			let on = still || at >= pop.at;
			if pop.on != Some(on) {
				pop.on = Some(on);
				flag(&pop.element, "data-on", on);
			}
		}

		if let Some(night) = &mut drawing.night {
			let dark = if still {
				1.0
			} else {
				ease((at - night.falls + 80.0) / 220.0)
					* (1.0 - ease((at - night.lifts + 40.0) / 220.0))
			};
			if (dark - night.shown).abs() > 0.01 {
				night.shown = dark;
				let mut text = String::new();
				number_fine(&mut text, dark);
				let _ = night.wash.style().set_property("opacity", &text);
				let after = dark > 0.5;
				if night.dark != Some(after) {
					night.dark = Some(after);
					flag(&night.scene, "data-night", after);
					// The line lightens at night: one flag on the root, not a
					// `:has()` over the page.
					if let Some(root) = self.doc.document_element() {
						flag(&root, "data-night", after);
					}
				}
			}
		}

		if let Some(book) = &mut drawing.book {
			let shut = if still {
				1.0
			} else {
				within((at - book.from) / (book.to - book.from), 0.0, 1.0)
			};
			if (shut - book.shown).abs() > 0.001 {
				book.shown = shut;
				let cover = 1.0 - 2.0 * ease(shut / 0.5);
				let strap = ease((shut - 0.5) / 0.2);
				let lock = ease((shut - 0.66) / 0.2);
				let click = ease((shut - 0.86) / 0.14);
				let mut turn = String::from("scaleX(");
				number_fine(&mut turn, cover);
				turn.push(')');
				let _ = book.cover.style().set_property("transform", &turn);
				flag(&book.cover, "data-face", cover < 0.0);
				let mut drop = String::from("scaleX(");
				number_fine(&mut drop, strap);
				drop.push(')');
				let _ = book.strap.style().set_property("transform", &drop);
				let _ = book
					.lock
					.style()
					.set_property("transform", &translate(0.0, (1.0 - lock) * -30.0));
				let mut seen = String::new();
				number_fine(&mut seen, lock);
				let _ = book.lock.style().set_property("opacity", &seen);
				if let Some(shackle) = &book.shackle {
					let _ = shackle
						.style()
						.set_property("transform", &translate(0.0, (1.0 - click) * -12.0));
				}
				flag(&book.lock, "data-shut", shut >= 0.999);
			}
		}

		// The drawings sent along their strands.
		let board = drawing.board;
		for stream in 0..4 {
			let (Some(token), Some(way)) = (&drawing.tokens[stream], &drawing.through[stream])
			else {
				continue;
			};
			match travels[stream] {
				Some((progress, on)) => {
					let along = way.total() * if on { progress } else { 1.0 - progress };
					let spot = way.at(along).minus(board);
					let style = token.style();
					let _ =
						style.set_property("transform", &translate(spot.x - 24.0, spot.y - 24.0));
					let fade = within(progress / 0.1, 0.0, 1.0)
						* within((1.0 - progress) / 0.15, 0.0, 1.0);
					let mut seen = String::new();
					number_fine(&mut seen, fade);
					let _ = style.set_property("opacity", &seen);
					self.tokens_shown[stream] = true;
				}
				None if self.tokens_shown[stream] => {
					let _ = token.style().set_property("opacity", "0");
					self.tokens_shown[stream] = false;
				}
				None => {}
			}
		}

		// The agent's sparks, on their way into tomorrow: from the agent
		// speaking down to the start of the stretch that changes, then along
		// the line to its middle, where each bursts as it lands.
		for stream in 0..4 {
			let (Some(spark), Some((from, to))) = (&drawing.sparks[stream], drawing.fixes[stream])
			else {
				continue;
			};
			match hands[stream] {
				Some(since) => {
					let progress = within(since / HAND, 0.0, 1.0);
					let burst = within((since - HAND) / BURST, 0.0, 1.0);
					let flown = ease(progress);
					let spot = if flown < FLY {
						drawing.speaker.lerp(drawing.line.at(from), flown / FLY)
					} else {
						let along = (flown - FLY) / (1.0 - FLY);
						drawing
							.line
							.at(from + (f64::midpoint(from, to) - from) * along)
					}
					.minus(board);
					let mut motion = translate(spot.x - 32.0, spot.y - 32.0);
					motion.push_str(" rotate(");
					number(&mut motion, progress * 240.0);
					motion.push_str("deg) scale(");
					number_fine(&mut motion, 1.0 + 1.1 * burst);
					motion.push(')');
					let style = spark.style();
					let _ = style.set_property("transform", &motion);
					let mut seen = String::new();
					number_fine(&mut seen, within(progress / 0.1, 0.0, 1.0) * (1.0 - burst));
					let _ = style.set_property("opacity", &seen);
					self.sparks_shown[stream] = true;
				}
				None if self.sparks_shown[stream] => {
					let _ = spark.style().set_property("opacity", "0");
					self.sparks_shown[stream] = false;
				}
				None => {}
			}
		}

		// The agent: it watches the dot, or a drawing coming in along its
		// strand; it lights up when one arrives, and frowns when one is
		// taken back.
		let latest = (0..4)
			.filter_map(|stream| {
				let flip = self.flips[stream];
				Some((stream, flip.start?, flip.on)).filter(|_| flip.live && flip.lead > PICKED)
			})
			.max_by(|a, b| a.1.total_cmp(&b.1));
		let (mut mood, mut look) = ("", place);
		if let Some((stream, start, on)) = latest {
			let since = self.now - start;
			look = drawing.switches[stream];
			if on && since < TRAVEL {
				if let Some(way) = &drawing.through[stream] {
					look = way.at(way.total() * ease(since / TRAVEL));
				}
			} else if on {
				mood = "happy";
			} else if since < MOOD {
				mood = "frown";
			}
		}
		if let Some(agent) = &drawing.agent {
			if mood != self.mood {
				if mood == "happy" {
					self.gulp = !self.gulp;
					let _ = agent.set_attribute("data-gulp", if self.gulp { "a" } else { "b" });
				}
				self.mood = mood;
				let _ = agent.set_attribute("data-mood", mood);
			}
		}
		if let Some((pupils, centre)) = &drawing.eyes {
			let toward = look.minus(*centre);
			let reach = (toward.length() / 50.0).min(7.0);
			let look = toward.unit().times(reach);
			// Written only when the eyes move a visible amount.
			if (look.x - self.pupils.x).abs() + (look.y - self.pupils.y).abs() > 0.25 {
				self.pupils = look;
				let _ = pupils
					.style()
					.set_property("transform", &translate(look.x, look.y));
			}
		}
	}
}

/// The box around `points`.
fn bounds(points: &[Pt]) -> (Pt, Pt) {
	let mut low = Pt::new(f64::MAX, f64::MAX);
	let mut high = Pt::new(f64::MIN, f64::MIN);
	for point in points {
		low = Pt::new(low.x.min(point.x), low.y.min(point.y));
		high = Pt::new(high.x.max(point.x), high.y.max(point.y));
	}
	(low, high)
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
///
/// Beside the line, a strand keeps pace with the dot. Its own way, from
/// where it leaves the notebook to the suggestion, is drawn in the stretch
/// of line just before `ready`, so the switches are live, their strands
/// already at the agent, by the time the board is in view.
#[allow(clippy::too_many_arguments)]
fn strand(
	line: &Line,
	flow: &[Pt],
	first: usize,
	last: usize,
	beside: f64,
	(merge, emerge): (Option<f64>, Option<f64>),
	tail: &[Placed],
	(ready, arrive): (Option<f64>, Option<f64>),
	stream: u8,
) -> [(Vec<Pt>, Vec<f64>); 3] {
	let start = line.along[first];
	let from = line.along[last];
	// When its own way starts and ends.
	let until = ready.or(arrive).unwrap_or(from + 400.0);
	let begin = (until - LEAD)
		.max(merge.unwrap_or(0.0) + 40.0)
		.min(until - 1.0);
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
		// Hidden inside the notebook from there on, so drawn early.
		clock.push(line.along[index].min(begin));
	}

	// Its own way: to the switch, through it to where it fans out, then,
	// if it has one, braided.
	let gate = tail.iter().position(|way| way.mark == Mark::Gate);
	let braid = tail.iter().position(|way| way.mark == Mark::Braid);
	let Some(gate) = gate else {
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
	let (through, mut braided) = match braid {
		Some(braid) => {
			(
				smooth(places(&tail[gate..braid])),
				smooth(places(&tail[braid..])),
			)
		}
		None => (smooth(places(&tail[gate..])), Vec::new()),
	};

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
		*point = point.plus(side.times(7.0 * swell * swing));
	}

	let lengths = [&to_switch, &through, &braided].map(|points| Line::from_points(points.clone()));
	let whole: f64 = lengths.iter().map(Line::total).sum::<f64>().max(1.0);
	let mut gone = 0.0;
	let mut timed = lengths.map(|part| {
		let clock = part
			.along
			.iter()
			.map(|&a| begin + (until - begin) * (gone + a) / whole)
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
