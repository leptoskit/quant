//! The whelmo landing page: the screens the SSR server and the browser share.
//!
//! Routes live in `routes/` (the file router writes `routes.rs`), the drawn
//! interface in `components/`, and the page's state in one Leptoskit store.

#[cfg(not(target_arch = "wasm32"))]
pub mod components;
// The file router emits compatibility conversions redundant with this SDK.
#[cfg(not(target_arch = "wasm32"))]
#[allow(missing_docs, clippy::useless_conversion)]
pub mod routes;
#[cfg(not(target_arch = "wasm32"))]
pub mod store;
#[cfg(not(target_arch = "wasm32"))]
pub mod theme;

#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
mod hydrate;

#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
pub use hydrate::hydrate;
#[cfg(not(target_arch = "wasm32"))]
use leptoskit::prelude::Element;
#[cfg(not(target_arch = "wasm32"))]
use leptoskit_router::Routable;

/// Whether `path` is a page of this site, as opposed to the not-found page.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn is_page(path: &str) -> bool {
	matches!(routes::Route::parse(path), Ok(route) if !matches!(route, routes::Route::NotFound(_)))
}

/// Renders the portable application tree for any host.
#[cfg(not(target_arch = "wasm32"))]
pub fn screen(route: routes::Route) -> Element {
	if leptoskit::reactive::use_context::<store::Store>().is_none() {
		leptoskit::reactive::provide_context(store::Store::default());
	}
	routes::Navigation::new(route).render()
}

/// The router a fresh render starts from on the server.
#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
fn boot_navigation() -> routes::Navigation {
	leptoskit_router::ssr::navigation_from_request::<routes::Route>()
		.unwrap_or_else(|_| routes::Navigation::new(routes::Route::Home))
}

/// Builds the reactive root `Element` for SSR.
#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
fn app_element() -> Element {
	let store = leptoskit::reactive::use_context::<store::Store>().unwrap_or_default();
	let navigation = boot_navigation();
	leptoskit::reactive::provide_context(store);
	leptoskit::reactive::provide_context(navigation.clone());
	navigation.render()
}

/// The server adapter for the application tree.
#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
#[allow(non_snake_case)]
pub fn App() -> leptoskit::web::HtmlNode {
	leptoskit::web::screen(app_element)
}

/// The complete HTML document sent by the SSR server.
#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
pub fn shell() -> leptoskit::web::HtmlNode {
	use leptoskit::web::RawHtml;
	use leptoskit::web::html;

	if let Some(meta) = leptoskit::web::MetaContext::current() {
		meta.set_title("whelmo — Make sense of your life.");
		meta.set_meta(
			"description",
			"whelmo turns overwhelming streams of daily data into a private, searchable history \
			 on your own devices. You choose, grant by grant, what your AI can read.",
		);
		meta.set_meta("color-scheme", "light dark");
		meta.add_head_node(
			html::meta()
				.attr("name", "theme-color")
				.attr("content", "#fbf6ea")
				.attr("media", "(prefers-color-scheme: light)"),
		);
		meta.add_head_node(
			html::meta()
				.attr("name", "theme-color")
				.attr("content", "#1b1a17")
				.attr("media", "(prefers-color-scheme: dark)"),
		);
		meta.add_link(
			html::link()
				.attr("rel", "icon")
				.attr("href", "/assets/favicon.svg")
				.attr("type", "image/svg+xml"),
		);
		meta.add_link(
			html::link()
				.attr("rel", "preload")
				.attr("href", "/assets/fonts/SkribbleNotoSketch-Regular.woff2")
				.attr("as", "font")
				.attr("type", "font/woff2")
				.attr("crossorigin", "anonymous"),
		);
		meta.add_head_node(
			html::style().raw_html(RawHtml::trusted(include_str!(concat!(
				env!("OUT_DIR"),
				"/app.min.css"
			)))),
		);
	}

	App()
}

#[cfg(all(test, feature = "ssr"))]
mod tests {
	use leptoskit_router::Routable;

	use super::*;
	use crate::components::Closing;
	use crate::components::Hero;
	use crate::components::MACOS_DOWNLOAD;
	use crate::components::MACOS_RELEASE_AVAILABLE;
	use crate::components::REPOSITORY;
	use crate::components::SOURCE_GUIDE;
	use crate::components::install_copy;

	#[test]
	fn routes_render_the_requested_page() {
		assert!(is_page("/"));
		assert!(is_page("/privacy"));
		assert!(is_page("/support"));
		assert!(matches!(
			routes::Route::parse("/support"),
			Ok(routes::Route::Support)
		));
		assert!(!is_page("/not-a-real-page"));
		let privacy = render_page(routes::Route::Privacy);
		assert!(privacy.contains("What whelmo records"));
		assert!(privacy.contains("Where it lives"));
		assert!(!privacy.contains("id=\"hero-title\""));
	}

	#[test]
	fn support_route_renders_and_is_linked_from_footer() {
		let privacy = render_page(routes::Route::Privacy);
		assert!(privacy.contains("href=\"/support\""));

		let support = render_page(routes::Route::Support);
		assert!(support.contains("Where to ask"));
		assert!(support.contains("id=\"support-title\""));
		assert!(support.contains("whelmo vault"));
		assert!(support.contains("https://github.com/leptoskit/whelmo/issues"));
		assert!(!support.contains("github.com/leptoskit/quant"));
		assert!(support.contains("quant:// link with quant link"));
		assert!(support.contains("href=\"/privacy\""));
		assert!(!support.contains("id=\"hero-title\""));
	}

	#[test]
	fn brand_links_point_to_whelmo_and_keep_archive_name() {
		for url in [SOURCE_GUIDE, MACOS_DOWNLOAD] {
			assert!(
				url.starts_with("https://github.com/leptoskit/whelmo/"),
				"{url} points to the whelmo repository"
			);
		}
		assert_eq!(REPOSITORY, "https://github.com/leptoskit/whelmo");
		assert!(MACOS_DOWNLOAD.ends_with("/Quant-macos-arm64.zip"));
		assert!(
			render_page(routes::Route::Privacy)
				.contains("https://github.com/leptoskit/whelmo/blob/main/docs/architecture.md")
		);
	}

	#[test]
	fn home_explains_the_whelmo_promise() {
		let home = render_page(routes::Route::Home);
		assert!(home.contains("whelmo turns those streams"));
		assert!(home.contains("Make sense of "));
		assert!(home.contains("your life."));
		assert!(home.contains("private, searchable history on your own devices"));
		assert!(home.contains("explicit grant you approve"));
		assert!(home.contains("https://github.com/leptoskit/whelmo"));
		assert!(!home.contains("https://github.com/leptoskit/quant"));
		assert!(home.contains("keeps its original name, quant"));
		assert!(!home.contains(MACOS_DOWNLOAD));
	}

	#[test]
	fn source_install_state_renders_the_source_guide_and_capture_warning() {
		let hero = render_hero(false);
		let closing = render_closing(false);
		let source_href = format!("href=\"{SOURCE_GUIDE}\"");
		for html in [&hero, &closing] {
			assert!(html.contains(&source_href));
			assert!(html.contains("Install from source"));
			assert!(!html.contains(MACOS_DOWNLOAD));
			assert!(!html.contains("releases/latest/download"));
		}
		assert!(hero.contains("no signed download yet"));
		assert!(closing.contains("There is no signed download yet"));
		assert!(closing.contains("Build it, then open your vault"));
		assert!(closing.contains(
			"Before quant service install: it starts the daemon and capture immediately and at \
			 every login"
		));
		assert!(closing.contains("Rewind"));
		assert!(closing.contains("24-hour microphone and system-audio buffer"));
		assert!(closing.contains("cargo install --path crates/quant_cli"));
		assert!(closing.contains("quant init"));
		assert!(closing.contains("quant daemon --no-capture"));
		assert!(closing.contains("quant capture pause"));
		assert!(closing.contains("quant capture resume"));
		let warning = closing
			.find("Before quant service install")
			.expect("capture warning is rendered");
		let service_step = closing
			.find("When ready, run quant service install")
			.expect("service install step is rendered");
		assert!(
			warning < service_step,
			"the capture warning must precede the service install step"
		);
		assert!(!closing.contains("Capture is opt-in"));
		assert!(!closing.contains("capture set --audio on"));
		assert!(!closing.contains("/Applications/Quant.app"));
	}

	#[test]
	fn published_release_state_renders_the_apple_silicon_download() {
		let hero = render_hero(true);
		let closing = render_closing(true);
		let download_href = format!("href=\"{MACOS_DOWNLOAD}\"");
		let source_href = format!("href=\"{SOURCE_GUIDE}\"");
		for html in [&hero, &closing] {
			assert!(html.contains(&download_href));
			assert!(html.contains("Download for Mac"));
			assert!(!html.contains("no signed download"));
		}
		assert!(hero.contains("Download for Apple silicon Macs"));
		assert!(closing.contains("Apple silicon Macs (M-series)"));
		assert!(closing.contains(&source_href));
		assert!(closing.contains("Install from source"));
		assert!(closing.contains("Download whelmo for Apple silicon Macs"));
		assert!(closing.contains("Quant-macos-arm64.zip"));
		assert!(closing.contains("/Applications/Quant.app/Contents/MacOS/quant init"));
		assert!(
			closing.contains("/Applications/Quant.app/Contents/MacOS/quant daemon --no-capture")
		);
		assert!(closing.contains("/Applications/Quant.app/Contents/MacOS/quant service install"));
		assert!(closing.contains(
			"Before quant service install: it starts the daemon and capture immediately and at \
			 every login"
		));
		assert!(closing.contains("quant capture pause"));
		assert!(closing.contains("quant capture resume"));
		let warning = closing
			.find("Before quant service install")
			.expect("capture warning is rendered");
		let service_step = closing
			.find("When ready, run /Applications/Quant.app/Contents/MacOS/quant service install")
			.expect("service install step is rendered");
		assert!(
			warning < service_step,
			"the capture warning must precede the service install step"
		);
		assert!(!closing.contains("Build it"));
		assert!(!closing.contains("cargo install --path"));
	}

	#[test]
	fn home_renders_the_checked_in_install_gate() {
		let home = render_page(routes::Route::Home);
		let copy = install_copy(MACOS_RELEASE_AVAILABLE);
		let primary_href = format!("href=\"{}\"", copy.primary.href);
		assert!(home.matches(&primary_href).count() >= 2);
		assert!(home.contains(copy.hero_note));
		assert!(home.contains(copy.lede));
		assert!(home.contains(copy.steps_title));
		assert!(home.contains("Before quant service install: it starts the daemon and capture"));
	}

	fn render_hero(release_available: bool) -> String {
		leptoskit::web::render_document_sync(
			&leptoskit::web::SsrOptions::default(),
			|| {},
			move || {
				leptoskit::reactive::provide_context(store::Store::default());
				leptoskit::web::render(Hero(release_available))
			},
		)
		.html
	}

	fn render_closing(release_available: bool) -> String {
		leptoskit::web::render_document_sync(
			&leptoskit::web::SsrOptions::default(),
			|| {},
			move || leptoskit::web::render(Closing(release_available)),
		)
		.html
	}

	fn render_page(route: routes::Route) -> String {
		leptoskit::web::render_document_sync(
			&leptoskit::web::SsrOptions::default(),
			|| {},
			move || leptoskit::web::render(screen(route)),
		)
		.html
	}
}
