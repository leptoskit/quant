//! The last word before the footer: the line folds into whelmo's mark and
//! the dot hops up to become its sun; beside it, how to start, and what that
//! starts.

use leptoskit::native::Role;
use leptoskit::prelude::*;

use crate::components::Mark;
use crate::components::SOURCE_GUIDE;
use crate::components::install::CAPTURE_WARNING;
use crate::components::install::install_copy;
use crate::spine;
use crate::spine::Mark as Meaning;
use crate::spine::Way;

/// A point on the mark's own 512-unit square.
fn on(x: f64, y: f64) -> Way {
	Way::on(512.0, 512.0, x, y)
}

/// The mark's wave, left tip to right tip.
const WAVE: [(f64, f64); 11] = [
	(36.0, 116.0),
	(112.0, 186.0),
	(160.0, 300.0),
	(196.0, 396.0),
	(228.0, 320.0),
	(256.0, 262.0),
	(284.0, 320.0),
	(316.0, 396.0),
	(352.0, 300.0),
	(400.0, 186.0),
	(476.0, 116.0),
];

/// The line's last waypoints: down the right-hand edge, `right` units
/// along from the mark, past the words; then in from the right through the
/// room a wordmark could take, down the mark's wave from its right tip, and
/// the dot's hop up to the sun.
fn route(right: f64) -> Vec<Way> {
	let mut ways = vec![
		on(right, 30.0),
		on(right - 300.0, 112.0),
		on(right.min(1200.0) - 150.0, 112.0),
		on(640.0, 112.0),
	];
	ways.extend(WAVE.iter().rev().map(|&(x, y)| on(x, y)));
	if let Some(last) = ways.last_mut() {
		*last = last.mark(Meaning::Hop);
	}
	ways.extend([on(90.0, 30.0), on(256.0, 114.0)]);
	ways
}

/// The install actions, where whelmo stands, and what installing the service
/// records.
///
/// `release_available` mirrors the checked-in macOS release flag: disabled
/// labels and links the working source instructions, enabled offers the
/// signed, notarized Apple silicon download.
#[component]
pub fn Start(release_available: bool) -> Element {
	let copy = install_copy(release_available);

	View()
		.id("start")
		.role(Role::Region)
		.aria_label("Start on your Mac.")
		// On a phone the line runs down the rail beside the words and folds into
		// the mark under them, so its last stroke is in view at the page's end.
		.child(
			Heading(2, "Start on your Mac.")
				.id("start-title")
				.data("spine", "")
				.data("spine-narrow", spine::write(&[Way::at(0, 0).by(-26, 0)])),
		)
		.child(
			View()
				.id("start-actions")
				.child(
					Pressable(copy.primary.label)
						.id("start-primary")
						.accessibility_label(copy.primary.accessibility_label)
						.href(copy.primary.href)
						.child(Text(copy.primary.label)),
				)
				.child(
					Pressable(copy.secondary.label)
						.id("start-secondary")
						.accessibility_label(copy.secondary.accessibility_label)
						.href(copy.secondary.href)
						.child(Text(copy.secondary.label))
						.child(Text(" ↗").aria_hidden(true)),
				),
		)
		.child(
			View()
				.id("start-status")
				.role(Role::Paragraph)
				.child(Text(copy.status)),
		)
		.child(
			View()
				.id("start-consent")
				.role(Role::Paragraph)
				.data("spine", "")
				.data("spine-narrow", spine::write(&[Way::at(0, 1000).by(-26, 0)]))
				.child(Text(CAPTURE_WARNING))
				.child(Text(" "))
				.child(
					Pressable("Read the source guide first.")
						.id("start-guide")
						.accessibility_label("Read the source guide first.")
						.href(SOURCE_GUIDE)
						.child(Text("Read the source guide first.")),
				),
		)
		.child(
			View()
				.id("start-mark")
				.data("spine", spine::write(&route(2950.0)))
				.data("spine-narrow", spine::write(&route(1460.0)))
				.child(Mark(240.0, 0)),
		)
}
