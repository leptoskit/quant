//! The chrome around every page: the navigation bar and the footer.

use leptoskit::native::Paint;
use leptoskit::native::PathData;
use leptoskit::native::Role;
use leptoskit::native::Stroke;
use leptoskit::native::VectorPath;
use leptoskit::native::ViewBox;
use leptoskit::prelude::*;
use leptoskit_skribble::HighlightKind;
use leptoskit_skribble::WiredHighlight;

use crate::components::Lockup;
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
/// palette toggle, and GitHub. Under 880px the links fold into a menu.
#[component]
pub fn Nav(navigation: &Navigation) -> Element {
	let store = Store::current();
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
						.child(theme_button(store.clone()))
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

/// Keep all three drawings in the server markup so cycling preserves focus.
fn theme_button(store: Store) -> Element {
	Pressable(theme::name())
		.id("theme-toggle")
		.on_press(move || store.cycle_appearance())
		.child(theme_icon(
			"theme-system",
			"M4 4H20Q22 4 22 6V15Q22 17 20 17H4Q2 17 2 15V6Q2 4 4 4ZM12 17V21M8 21H16",
		))
		.child(theme_icon(
			"theme-light",
			"M17 12a5 5 0 1 1-10 0a5 5 0 1 1 10 0ZM12 2V4M12 20V22M2 12H4M20 12H22M5 5L6.5 \
			 6.5M17.5 17.5L19 19M5 19L6.5 17.5M17.5 6.5L19 5",
		))
		.child(theme_icon(
			"theme-dark",
			"M21 14A9.3 9.3 0 0 1 10 3A9.3 9.3 0 1 0 21 14Z",
		))
}

/// The button names its mode and next action, so its icon is decorative.
fn theme_icon(id: &str, path: &str) -> Element {
	Vector(ViewBox::new(0.0, 0.0, 24.0, 24.0).expect("a positive size"))
		.id(id)
		.aria_hidden(true)
		.path(
			VectorPath::new(PathData::parse(path).expect("a valid theme icon")).stroke(
				Stroke::new(Paint::CurrentColor, 1.8)
					.expect("a positive width")
					.round(),
			),
		)
}

/// The menu button in one state.
fn menu_button(store: &Store, open: bool) -> Element {
	let store = store.clone();

	Button(if open { "Close" } else { "Menu" })
		.id("menu-toggle")
		.accessibility_label("Menu")
		.aria_expanded(open)
		.on_press(move || {
			store.toggle_nav();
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

/// The link to the support page, which stays in the app.
fn support_link(navigation: &Navigation) -> Element {
	navigation
		.link(Route::Support, "Support")
		.child(Text("Support"))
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
					.child(support_link(navigation))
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
