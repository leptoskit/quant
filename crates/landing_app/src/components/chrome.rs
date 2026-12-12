//! The chrome around every page: the navigation bar and the footer.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::HighlightKind;
use leptoskit_skribble::WiredHighlight;

use crate::components::Lockup;
use crate::components::restore_focus;
use crate::routes::Navigation;
use crate::routes::Route;
use crate::store::Store;
use crate::theme;

/// The repository: the source, the issues, and the releases.
pub const REPOSITORY: &str = "https://github.com/leptoskit/quant";

/// Where "Get Quant" points: the quick start, which installs the CLI and the
/// daemon.
pub const QUICK_START: &str = "https://github.com/leptoskit/quant#quick-start-macos";

/// The bar at the top of every page: the lockup, the section links, the
/// palette toggle, and GitHub. Under 860px the links fold into a menu.
#[component]
pub fn Nav(navigation: &Navigation) -> Element {
	let store = Store::current();
	let toggle_theme = store.clone();
	let ink = theme::ink();

	View()
		.id("nav")
		.role(Role::Banner)
		.child(
			View()
				.id("nav-bar")
				.child(home_link(navigation, "nav-home"))
				.child(
					View()
						.id("nav-links")
						.role(Role::Navigation)
						.aria_label("Primary")
						.child(section_link("How it works", "/#how-it-works"))
						.child(privacy_link(navigation))
						.child(source_link("Open source")),
				)
				.child(
					View()
						.id("nav-tools")
						.child(
							Button(theme::label())
								.id("theme-toggle")
								.accessibility_label(theme::name())
								.on_press(move || {
									toggle_theme.cycle_appearance();
									toggle_theme.apply_to_document();
									restore_focus("theme-toggle".to_owned());
								}),
						)
						.child(
							Pressable("Quant on GitHub")
								.id("nav-github")
								.accessibility_label("Quant on GitHub")
								.href(REPOSITORY)
								.child(
									WiredHighlight::builder()
										.kind(HighlightKind::Box)
										.seed(5)
										.theme(ink.skribble)
										.children(Fragment::new().with(Text("GitHub")))
										.build(),
								),
						)
						.child({
							let condition = store.clone();
							let render = store.clone();
							Show(
								move || !condition.nav_open().get(),
								move || menu_button(&render, false),
							)
						})
						.child({
							let condition = store.clone();
							let render = store.clone();
							Show(
								move || condition.nav_open().get(),
								move || menu_button(&render, true),
							)
						}),
				),
		)
		.child({
			let store = store.clone();
			Show(move || store.nav_open().get(), {
				let navigation = navigation.clone();
				move || {
					View()
						.id("nav-menu")
						.role(Role::Navigation)
						.aria_label("Sections")
						.child(section_link("How it works", "/#how-it-works"))
						.child(privacy_link(&navigation))
						.child(source_link("Open source"))
						.child(source_link("GitHub"))
				}
			})
		})
}

/// The menu button in one state. It is drawn again when the menu opens or
/// closes, because its `aria-expanded` is part of the element, and focus is
/// put back on it.
fn menu_button(store: &Store, open: bool) -> Element {
	let store = store.clone();

	Button(if open { "Close" } else { "Menu" })
		.id("menu-toggle")
		.accessibility_label("Menu")
		.aria_expanded(open)
		.on_press(move || {
			store.toggle_nav();
			restore_focus("menu-toggle".to_owned());
		})
}

/// The lockup, as a link back to the landing page.
fn home_link(navigation: &Navigation, id: &str) -> Element {
	navigation
		.link(Route::Home, "Quant home")
		.id(id)
		.child(Lockup(34.0, 2, format!("{id}-lockup")))
}

/// An in-page link to a section.
fn section_link(label: &str, href: &str) -> Element {
	Pressable(label)
		.accessibility_label(label)
		.href(href)
		.child(Text(label))
}

/// The link to the privacy page, which stays in the app.
fn privacy_link(navigation: &Navigation) -> Element {
	navigation
		.link(Route::Privacy, "Privacy")
		.child(Text("Privacy"))
}

/// A link to the repository.
fn source_link(label: &str) -> Element {
	Pressable(label)
		.accessibility_label(label)
		.href(REPOSITORY)
		.child(Text(label))
}

/// The footer: the lockup, the licence, and the same few links.
#[component]
pub fn Footer(navigation: &Navigation) -> Element {
	View().id("footer").role(Role::ContentInfo).child(
		View()
			.id("footer-inner")
			.child(
				View()
					.id("footer-brand")
					.child(home_link(navigation, "footer-home"))
					.child(
						Text("Quantify your life, and decide exactly which AI may read it.")
							.id("footer-tagline"),
					),
			)
			.child(
				View()
					.id("footer-links")
					.role(Role::Navigation)
					.aria_label("Footer")
					.child(privacy_link(navigation))
					.child(source_link("GitHub"))
					.child(section_link("How it works", "/#how-it-works")),
			)
			.child(
				Text(
					"Released under the Unlicense: public domain, no strings. Early days: the \
					 vault, access control, daemon, CLI, MCP server and macOS capture are tested \
					 end to end.",
				)
				.id("footer-licence"),
			),
	)
}
