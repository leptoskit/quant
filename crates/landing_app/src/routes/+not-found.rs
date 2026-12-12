//! Unmatched URLs.

use leptoskit::native::Role;
use leptoskit::prelude::*;

use crate::components::Para;
use crate::routes::Navigation;
use crate::routes::Route;

/// Anything the router does not match.
#[component]
pub fn Page(navigation: &Navigation) -> Element {
	View()
		.id("lost")
		.role(Role::Region)
		.aria_label("Page not found")
		.child(
			Text("a page torn out of the notebook")
				.id("lost-note")
				.aria_hidden(true),
		)
		.child(Heading(1, "Nothing written here.").id("lost-title"))
		.child(Para(
			"That address is not a page on this site. The way back is short.",
		))
		.child(
			navigation
				.link(Route::Home, "Back to the start")
				.id("lost-home")
				.child(Text("Back to the start")),
		)
}
