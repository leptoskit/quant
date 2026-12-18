//! The hero: the headline, one line, the actions, and the film.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::HighlightKind;
use leptoskit_skribble::WiredHighlight;

use crate::components::REPOSITORY;
use crate::components::film::Film;
use crate::components::install::install_copy;
use crate::spine;
use crate::spine::Way;
use crate::theme;

/// The one line under the headline.
const LEDE: &str = "Your days, kept on your own devices. Agents see only what you share.";

/// The hero: what whelmo is, in one breath, then the film, large.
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
					Heading::builder()
						.aria_level(1)
						.id("hero-title")
						// On phones the dot waits in the margin, beside the headline.
						.data("spine", "")
						.data("spine-narrow", spine::write(&[Way::at(0, 300).by(-26, 0)]))
						.child(Text("Make sense of ").id("hero-line-1"))
						.child(
							WiredHighlight::builder()
								.kind(HighlightKind::Marker)
								.seed(9)
								.theme(ink.skribble)
								.children(
									Fragment::new().with(
										Text("your life.")
											.id("hero-line-2")
											// The dot starts as the headline's last mark.
											.data(
												"spine",
												// then it drops below the line before turning for
												// the film
												spine::write(&[
													Way::at(1000, 560).by(30, 0),
													Way::at(1000, 1000).by(24, 36),
												]),
											)
											.data("spine-narrow", ""),
									),
								)
								.build(),
						),
				)
				.child(
					View()
						.id("hero-aside")
						.child(
							View()
								.id("hero-lede")
								.role(Role::Paragraph)
								.child(Text(LEDE)),
						)
						.child(
							View()
								.id("hero-actions")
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
						),
				),
		)
		.child(Film())
}
