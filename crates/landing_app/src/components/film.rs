//! The film: the hero's main picture, in a drawn paper frame.
//!
//! The media lives on a separate host and never in this repository. The
//! server markup is complete without JavaScript: the poster shows at once,
//! and "Play with sound" is a plain link to the MP4, which every browser
//! plays with its own controls. The hydrator (`hydrate.rs`) then gives the
//! SDK's `Video` surface its sources and native controls, plays it muted and
//! looping while it is mostly in view, and turns the link into a button that
//! restarts it with sound.
//!
//! The captions track is left out on purpose: a `<track>` from another
//! origin needs `crossorigin` on the video, and a media host without the
//! matching CORS header would then fail the video itself. The film's
//! accessible description summarises it instead.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::Shape;

use crate::components::drawing::Canvas;
use crate::spine;
use crate::spine::Way;
use crate::theme;

/// Where the film's files are served from, ending in `/`: a public bucket
/// that answers range requests and caches each file for a year, so a new
/// cut gets new file names.
pub const FILM_BASE: &str = "https://f002.backblazeb2.com/file/slopper-media/whelmo/";

/// The cut on the media host. Every file name below is built from it, so
/// moving to a new cut is this one line.
macro_rules! cut {
	($suffix:literal) => {
		concat!("whelmo-film-v1.2", $suffix)
	};
}

/// The cut's name, the stem of each of its files.
pub const FILM_CUT: &str = cut!("");

/// The film as `WebM`, offered first.
pub const FILM_WEBM: &str = cut!(".webm");

/// The film as `MP4`, for browsers without `WebM` and for the no-script link.
pub const FILM_MP4: &str = cut!(".mp4");

/// The film's first frame, shown before and instead of playback.
pub const FILM_POSTER: &str = cut!("-poster.webp");

/// What the film shows, for anyone who cannot watch or hear it.
const SUMMARY: &str = "A hand-drawn film, about 52 seconds long, with sound. A coral dot, you, \
                       moves through a day, and the violet line it leaves becomes a route through \
                       town, a hop across a hand-drawn globe, a night's sleep, a conversation, \
                       and a notebook that locks.";

/// The full URL of one of the film's files.
fn media(file: &str) -> String {
	format!("{FILM_BASE}{file}")
}

/// The film, framed: a drawn stand-in underneath, the poster over it, and
/// the video over both, so any layer that fails leaves a finished picture.
#[component]
pub fn Film() -> Element {
	View()
		.id("film")
		.role(Role::Figure)
		.aria_label("The whelmo film")
		.child(View().id("film-tape").aria_hidden(true))
		.child(
			View()
				.id("film-frame")
				// The line drops from the headline and leaves down the frame's side.
				.data(
					"spine",
					spine::write(&[Way::at(0, 0).by(-40, 30), Way::at(0, 1000).by(-40, 10)]),
				)
				.data(
					"spine-narrow",
					spine::write(&[Way::at(0, 0).by(-26, -10), Way::at(0, 1000).by(-26, 10)]),
				)
				.child(StandIn())
				.child(
					Image(media(FILM_POSTER))
						.id("film-poster")
						.aria_hidden(true),
				)
				.child(
					Video(1)
						.id("film-video")
						.aria_label("whelmo, a short film")
						.aria_described_by(["film-summary"])
						.data("webm", media(FILM_WEBM))
						.data("mp4", media(FILM_MP4)),
				)
				.child(
					Pressable("Play with sound")
						.id("film-play")
						.accessibility_label("Play the film with sound")
						.href(media(FILM_MP4))
						.child(PlayMark())
						.child(Text("Play with sound")),
				),
		)
		.child(Text(SUMMARY).id("film-summary"))
}

/// What the frame shows when neither the film nor its poster loads: the
/// page's one idea, a violet line left behind by a coral dot.
#[component]
fn StandIn() -> Element {
	let ink = theme::ink();
	let canvas = Canvas::new(480.0, 270.0);

	View()
		.id("film-standin")
		.aria_hidden(true)
		.child(canvas.ink(
			301,
			ink.violet,
			vec![Shape::curve([
				(40.0, 190.0),
				(110.0, 120.0),
				(170.0, 170.0),
				(230.0, 96.0),
				(300.0, 150.0),
				(360.0, 92.0),
				(412.0, 118.0),
			])],
		))
		.child(canvas.solid(302, ink.coral, vec![Shape::circle(420.0, 114.0, 22.0)]))
}

/// The drawn play triangle and sound waves on the button.
#[component]
fn PlayMark() -> Element {
	let ink = theme::ink();
	let canvas = Canvas::new(40.0, 32.0);

	View()
		.id("film-play-mark")
		.aria_hidden(true)
		.child(canvas.solid(
			311,
			ink.coral,
			vec![Shape::polygon([(6.0, 6.0), (24.0, 16.0), (6.0, 26.0)])],
		))
		.child(canvas.ink(
			312,
			ink.skribble.ink(),
			vec![
				Shape::arc(26.0, 16.0, 12.0, 14.0, -0.9, 0.9),
				Shape::arc(28.0, 16.0, 22.0, 24.0, -0.9, 0.9),
			],
		))
}
