//! The Quant landing page: the screens the SSR server and the browser share.
//!
//! Routes live in `routes/` (the file router writes `routes.rs`), the drawn
//! interface in `components/`, and the page's state in one Leptoskit store.

pub mod components;
// The file router emits compatibility conversions redundant with this SDK.
#[allow(missing_docs, clippy::useless_conversion)]
pub mod routes;
pub mod store;
pub mod theme;

pub use landing_shared::Health;
use leptoskit::prelude::Element;
use leptoskit_router::Routable;

/// Whether `path` is a page of this site, as opposed to the not-found page.
#[must_use]
pub fn is_page(path: &str) -> bool {
	matches!(routes::Route::parse(path), Ok(route) if !matches!(route, routes::Route::NotFound(_)))
}

/// Renders the portable application tree for any host.
pub fn screen(route: routes::Route) -> Element {
	if leptoskit::reactive::use_context::<store::Store>().is_none() {
		leptoskit::reactive::provide_context(store::Store::default());
	}
	routes::Navigation::new(route).render()
}

/// The router a fresh render starts from: the browser's address, or on the
/// server the path the request asked for.
#[cfg(feature = "web")]
fn boot_navigation() -> routes::Navigation {
	#[cfg(all(target_arch = "wasm32", feature = "web"))]
	{
		thread_local! {
			static BOOT_NAVIGATION: std::cell::RefCell<Option<routes::Navigation>> =
				const { std::cell::RefCell::new(None) };
		}
		BOOT_NAVIGATION.with(|slot| {
			slot.borrow_mut()
				.get_or_insert_with(|| {
					routes::Navigation::from_browser()
						.unwrap_or_else(|_| routes::Navigation::new(routes::Route::Home))
				})
				.clone()
		})
	}
	#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
	{
		#[cfg(feature = "ssr")]
		{
			leptoskit_router::ssr::navigation_from_request::<routes::Route>()
				.unwrap_or_else(|_| routes::Navigation::new(routes::Route::Home))
		}
		#[cfg(not(feature = "ssr"))]
		{
			routes::Navigation::new(routes::Route::Home)
		}
	}
}

/// The browser and server adapter for the same application tree.
///
/// Palette changes rebuild the hand-drawn ink with its new colours. The
/// same store holds the menu, FAQ, and memory demo state across redraws.
#[cfg(feature = "web")]
#[allow(non_snake_case)]
pub fn App() -> leptoskit::web::HtmlNode {
	use leptoskit::prelude::Get;

	let store = boot_store();
	let navigation = boot_navigation();
	// Every render pass gets its own owner inside the web renderer, so the
	// contexts are provided again for each one. Regions expanded during the
	// pass look them up from the same owner.
	leptoskit::reactive::provide_context(store.clone());
	leptoskit::reactive::provide_context(navigation.clone());

	let appearance = store.appearance();
	leptoskit::web::screen(move || {
		// Subscribe this render pass to the palette, so a new appearance
		// rebuilds the page's ink.
		appearance.get();
		navigation.render()
	})
}

/// The store one browser page keeps for its whole lifetime, so a redraw
/// keeps the menu, FAQ answers, and the correction the visitor typed.
#[cfg(feature = "web")]
fn boot_store() -> store::Store {
	#[cfg(all(target_arch = "wasm32", feature = "web"))]
	{
		thread_local! {
			static BOOT_STORE: std::cell::RefCell<Option<store::Store>> =
				const { std::cell::RefCell::new(None) };
		}
		BOOT_STORE.with(|slot| {
			slot.borrow_mut()
				.get_or_insert_with(store::Store::default)
				.clone()
		})
	}
	#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
	{
		leptoskit::reactive::use_context::<store::Store>().unwrap_or_default()
	}
}

/// The complete HTML document sent by the SSR server.
#[cfg(feature = "web")]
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

/// Installs the one-time browser state after hydration: the saved palette,
/// and the listener that closes the small-screen menu on a route change.
///
/// It runs after hydration rather than during the first render, so the
/// browser's first tree matches the server's; restoring a saved palette then
/// redraws the ink through the ordinary reactive path.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub fn install_browser_state() {
	thread_local! {
		static BROWSER_OWNER: std::cell::RefCell<Option<leptoskit::reactive::Owner>> =
			const { std::cell::RefCell::new(None) };
	}

	let store = boot_store();
	let navigation = boot_navigation();
	BROWSER_OWNER.with(|slot| {
		let mut slot = slot.borrow_mut();
		let owner = slot.get_or_insert_with(|| leptoskit::reactive::Owner::new_root(None));
		owner.with(|| store.install_browser_state(&navigation));
	});
}

/// Hydrates the server-rendered document when its bootstrap script calls it.
#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn hydrate() {
	#[cfg(feature = "devtools")]
	leptoskit::devtools::install(env!("CARGO_PKG_NAME"));
	leptoskit::web::hydrate_html_body(App).forget();
	install_browser_state();
	if let Some(root) = web_sys::window()
		.and_then(|window| window.document())
		.and_then(|document| document.document_element())
	{
		let _ = root.set_attribute("data-hydrated", "true");
	}
}

/// Mounts the CSR application when the browser loads its Wasm module.
#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "hydrate")))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start_csr() {
	#[cfg(feature = "devtools")]
	leptoskit::devtools::install(env!("CARGO_PKG_NAME"));
	leptoskit::web::mount_html_to_body(App).forget();
	install_browser_state();
}

#[cfg(all(test, feature = "ssr"))]
mod tests {
	use super::*;

	#[test]
	fn routes_render_the_requested_page() {
		assert!(is_page("/"));
		assert!(is_page("/privacy"));
		assert!(!is_page("/not-a-real-page"));
		let privacy = render_page(routes::Route::Privacy);
		assert!(privacy.contains("What Quant records"));
		assert!(privacy.contains("Where it lives"));
		assert!(!privacy.contains("id=\"hero-title\""));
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
