//! The last word before the footer: how to start.

use leptoskit::native::Role;
use leptoskit::prelude::*;

use crate::components::QUICK_START;
use crate::components::REPOSITORY;

/// A closing call to action: install, choose a passphrase, and the notebook
/// starts being kept.
#[component]
pub fn Closing() -> Element {
	View()
		.id("closing")
		.role(Role::Region)
		.aria_label("Get started")
		.child(Text("turn the page").id("closing-note").aria_hidden(true))
		.child(Heading(2, "Start with your Mac.").id("closing-title"))
		.child(View().id("closing-copy").role(Role::Paragraph).child(Text(
			"Install the CLI, choose a passphrase, and the daemon starts keeping the notebook. \
			 Connect an agent when you are ready, and approve only what it needs.",
		)))
		.child(
			View()
				.id("closing-actions")
				.child(
					Pressable("Get Quant")
						.id("closing-primary")
						.accessibility_label("Get Quant")
						.href(QUICK_START)
						.child(Text("Get Quant")),
				)
				.child(
					Pressable("Read the source")
						.id("closing-secondary")
						.accessibility_label("Read the source")
						.href(REPOSITORY)
						.child(Text("Read the source"))
						.child(Text(" ↗").aria_hidden(true)),
				),
		)
}
