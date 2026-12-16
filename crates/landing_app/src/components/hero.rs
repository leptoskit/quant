//! The hero: the headline, the calls to action, and a hand-drawn day page.

use std::time::Duration;

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::FillStyle;
use leptoskit_skribble::HighlightKind;
use leptoskit_skribble::RoughPen;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Sketch;
use leptoskit_skribble::WiredHighlight;

use crate::components::REPOSITORY;
use crate::components::install::install_copy;
use crate::theme;

/// Rises into place as the page loads. Only the position moves: the copy is
/// readable from the first paint, so the largest text never waits on motion.
fn rise(delay: u64) -> Motion {
	Motion::enter(Pose::new().y(18.0))
		.spring(Spring::GENTLE)
		.delay(Duration::from_millis(delay))
}

/// The hero: what whelmo is, in one breath, with the day page beside it.
#[component]
pub fn Hero(release_available: bool) -> Element {
	let ink = theme::ink();
	let copy = install_copy(release_available);

	View()
		.id("hero")
		.role(Role::Region)
		.aria_label("whelmo")
		.child(
			View()
				.id("hero-head")
				.child(
					Text("a field notebook for your life")
						.id("hero-eyebrow")
						.motion(rise(0)),
				)
				.child(
					Heading::builder()
						.aria_level(1)
						.id("hero-title")
						.motion(rise(60))
						.child(Text("Make sense of ").id("hero-line-1"))
						.child(
							WiredHighlight::builder()
								.kind(HighlightKind::Marker)
								.seed(9)
								.theme(ink.skribble)
								.children(
									Fragment::new().with(Text("your life.").id("hero-line-2")),
								)
								.build(),
						),
				),
		)
		.child(
			View()
				.id("hero-body")
				.child(
					View()
						.id("hero-lede")
						.role(Role::Paragraph)
						.motion(rise(140))
						.child(Text(
							"The day arrives as a stream of tabs, messages, calls, readings and \
							 half-remembered details. whelmo turns those streams into a private, \
							 searchable history on your own devices, with every AI tool held to \
							 an explicit grant you approve.",
						)),
				)
				.child(
					View()
						.id("hero-actions")
						.motion(rise(220))
						.child(
							Pressable(copy.primary.label)
								.id("hero-primary")
								.accessibility_label(copy.primary.accessibility_label)
								.href(copy.primary.href)
								.child(Text(copy.primary.label)),
						)
						.child(
							Pressable("Read the source")
								.id("hero-secondary")
								.accessibility_label("Read the source")
								.href(REPOSITORY)
								.child(Text("Read the source"))
								.child(Text(" ↗").aria_hidden(true)),
						),
				)
				.child(
					View()
						.id("hero-trust")
						.role(Role::List)
						.aria_label("Built around your privacy")
						.child(Text("On your own devices").role(Role::ListItem))
						.child(Text("Searchable history").role(Role::ListItem))
						.child(Text("Explicit AI grants").role(Role::ListItem)),
				)
				.child(Text(copy.hero_note).id("hero-note").motion(rise(300))),
		)
		.child(DayPage())
}

/// One annotated note on the day page: an arrow in the second pen, and what
/// it points at, in the notebook's hand.
fn note(index: usize, seed: i64, text: &'static str) -> Element {
	let ink = theme::ink();

	View()
		.id(format!("day-note-{index}"))
		.child(
			View().aria_hidden(true).child(
				Sketch::builder()
					.width(44.0)
					.height(30.0)
					.seed(seed)
					.pen(RoughPen::UNIFORM)
					.theme(ink.skribble)
					.stroke(ink.violet)
					.shapes(vec![
						Shape::curve([(4.0, 24.0), (16.0, 8.0), (30.0, 12.0), (40.0, 6.0)])
							.with_arrowhead(),
					])
					.build(),
			),
		)
		.child(Text(text))
}

/// The day page: a page from the notebook, drawn rather than photographed:
/// a heart-rate line, a night of sleep, and a few annotated notes. Every
/// number on it is an illustration, not a claim.
#[component]
fn DayPage() -> Element {
	let ink = theme::ink();

	View()
		.id("daypage")
		.role(Role::Figure)
		.aria_label(
			"An illustrated page from the notebook for a single day: a heart-rate line, a night's \
			 sleep, and notes about coffee and a call.",
		)
		.child(View().id("daypage-tape").aria_hidden(true))
		.child(
			View()
				.id("daypage-head")
				.child(Text("Tuesday").id("daypage-day"))
				.child(Text("a day you can search").id("daypage-sub")),
		)
		.child(
			View()
				.id("daypage-heart")
				.aria_hidden(true)
				.child(Text("heart rate").id("daypage-heart-label"))
				.child(
					Sketch::builder()
						.width(300.0)
						.height(64.0)
						.seed(21)
						.pen(RoughPen::UNIFORM)
						.theme(ink.skribble)
						.stroke(ink.coral)
						.shapes(vec![Shape::curve([
							(6.0, 40.0),
							(30.0, 36.0),
							(52.0, 42.0),
							(70.0, 20.0),
							(88.0, 52.0),
							(106.0, 32.0),
							(130.0, 38.0),
							(152.0, 14.0),
							(172.0, 50.0),
							(196.0, 34.0),
							(222.0, 40.0),
							(246.0, 24.0),
							(270.0, 38.0),
							(294.0, 34.0),
						])])
						.build(),
				),
		)
		.child(
			View()
				.id("daypage-sleep")
				.aria_hidden(true)
				.child(Text("sleep").id("daypage-sleep-label"))
				.child(
					Sketch::builder()
						.width(300.0)
						.height(30.0)
						.seed(22)
						.pen(RoughPen::UNIFORM)
						.theme(ink.skribble)
						.fill(ink.wash)
						.fill_style(FillStyle::Solid)
						.shapes(vec![
							Shape::rounded_rectangle(4.0, 5.0, 292.0, 20.0, 10.0),
							Shape::line((104.0, 5.0), (104.0, 25.0)),
							Shape::line((196.0, 5.0), (196.0, 25.0)),
						])
						.build(),
				),
		)
		.child(
			View()
				.id("daypage-notes")
				.child(note(1, 24, "espresso, 13:40"))
				.child(note(2, 25, "call with Ada, 10 min saved"))
				.child(note(3, 26, "focused best, 9 to 12")),
		)
		.child(
			Text("illustration: drawn, not measured")
				.id("daypage-foot")
				.aria_hidden(true),
		)
}
