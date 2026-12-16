//! The last word before the footer: how to start.

use leptoskit::native::Role;
use leptoskit::prelude::*;

use crate::components::Para;
use crate::components::install::install_copy;

/// A closing call to action: install, choose a passphrase, and the notebook
/// starts being kept.
///
/// `release_available` mirrors the checked-in macOS release flag: disabled
/// labels and links the working source instructions, enabled offers the
/// signed, notarized Apple silicon download.
#[component]
pub fn Closing(release_available: bool) -> Element {
	let copy = install_copy(release_available);

	View()
		.id("closing")
		.role(Role::Region)
		.aria_label("Get started")
		.child(Text("turn the page").id("closing-note").aria_hidden(true))
		.child(Heading(2, "Start with your Mac.").id("closing-title"))
		.child(
			View()
				.id("closing-copy")
				.role(Role::Paragraph)
				.child(Text(copy.lede)),
		)
		.child(
			View()
				.id("closing-actions")
				.child(
					Pressable(copy.primary.label)
						.id("closing-primary")
						.accessibility_label(copy.primary.accessibility_label)
						.href(copy.primary.href)
						.child(Text(copy.primary.label)),
				)
				.child(
					Pressable(copy.secondary.label)
						.id("closing-secondary")
						.accessibility_label(copy.secondary.accessibility_label)
						.href(copy.secondary.href)
						.child(Text(copy.secondary.label))
						.child(Text(" ↗").aria_hidden(true)),
				),
		)
		.child(Heading(3, copy.steps_title))
		.children(copy.setup_steps.into_iter().map(Para))
		.child(Para(copy.service_warning))
		.children(copy.start_steps.into_iter().map(Para))
}
