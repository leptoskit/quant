//! The Quant landing page: the screens the SSR server and the browser share.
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
		meta.set_title("Quant: quantify your life, and decide who reads it");
		meta.set_meta(
			"description",
			"Quant quietly records the shape of your days into an encrypted vault only you can \
			 open. Your AI agents ask; you decide what they see.",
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
		assert!(privacy.contains("What Quant records"));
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
		assert!(support.contains("https://github.com/leptoskit/quant/issues"));
		assert!(support.contains("href=\"/privacy\""));
		assert!(!support.contains("id=\"hero-title\""));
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
