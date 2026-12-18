//! The whelmo landing page: the screens the SSR server and the browser share.
//!
//! Routes live in `routes/` (the file router writes `routes.rs`), the drawn
//! interface in `components/`, and the page's state in one Leptoskit store.

#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
pub mod compact;
#[cfg(not(target_arch = "wasm32"))]
pub mod components;
// The file router emits compatibility conversions redundant with this SDK.
#[cfg(not(target_arch = "wasm32"))]
#[allow(missing_docs, clippy::useless_conversion)]
pub mod routes;
pub mod spine;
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
///
/// The home page is compiled here and written small (see [`compact`]), with
/// its scoped stylesheet added to the head where the renderer would put it;
/// every other page is left to the renderer.
#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
#[allow(non_snake_case)]
pub fn App() -> leptoskit::web::HtmlNode {
	use leptoskit::web::RawHtml;
	use leptoskit::web::html;

	let home = matches!(boot_navigation().current(), routes::Route::Home);
	let meta = leptoskit::web::MetaContext::current();
	match meta {
		Some(meta) if home => {
			let page = compact::home(app_element());
			if !page.stylesheet.is_empty() {
				meta.add_head_node(
					html::style()
						.bool_attr("data-lk-styles", true)
						.raw_html(RawHtml::trusted(page.stylesheet)),
				);
			}
			leptoskit::web::HtmlNode::raw(RawHtml::trusted(page.body))
		}
		_ => leptoskit::web::screen(app_element),
	}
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
			"whelmo keeps your days on your own devices, encrypted and searchable. You choose, \
			 grant by grant, what each AI agent can read.",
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
	use crate::components::CAPTURE_WARNING;
	use crate::components::FILM_BASE;
	use crate::components::FILM_CUT;
	use crate::components::FILM_MP4;
	use crate::components::FILM_POSTER;
	use crate::components::FILM_WEBM;
	use crate::components::Hero;
	use crate::components::MACOS_DOWNLOAD;
	use crate::components::MACOS_RELEASE_AVAILABLE;
	use crate::components::REPOSITORY;
	use crate::components::SOURCE_GUIDE;
	use crate::components::Start;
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
	fn the_questions_live_on_support_folded_shut() {
		let support = render_page(routes::Route::Support);
		for question in [
			"Is whelmo open source?",
			"Does any server ever hold my key?",
			"Can I get my data out, and delete it?",
			"What if an agent has a shell on my machine?",
			"Does it work without the internet?",
		] {
			assert!(support.contains(question), "{question} is on /support");
		}
		assert!(support.contains("id=\"faq-4-button\""));
		assert!(
			!support.contains("id=\"faq-0-answer\""),
			"answers start folded"
		);
		assert!(!render_page(routes::Route::Home).contains("id=\"faq\""));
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
	fn home_shows_the_promise_in_drawings() {
		let home = render_page(routes::Route::Home);
		assert!(home.contains("Make sense of "));
		assert!(home.contains("your life."));
		assert!(home.contains("Agents see only what you share."));
		for heading in [
			"Your day leaves a trail.",
			"Locked, on your devices.",
			"You choose what each one sees.",
			"Better decisions, from your own life.",
			"Start on your Mac.",
		] {
			assert!(home.contains(heading), "{heading}");
		}
		for question in [
			"Where was I yesterday?",
			"Who did I talk to?",
			"Could I say it better?",
			"How did I sleep?",
		] {
			assert!(home.contains(question), "{question}");
		}
		assert_eq!(
			home.matches("illustrated examples").count(),
			1,
			"labelled once"
		);
		assert!(home.contains("https://github.com/leptoskit/whelmo"));
		assert!(!home.contains("https://github.com/leptoskit/quant"));
		assert!(!home.contains(MACOS_DOWNLOAD));
		assert!(home.contains("href=\"/privacy\""));
	}

	#[test]
	fn each_agent_starts_with_grants_of_its_own() {
		let home = render_page(routes::Route::Home);
		// The coach reads places and sleep, the planner calls, the writer
		// nothing, and the coach is picked.
		for (agent, grants) in [
			[true, false, false, true],
			[false, true, false, false],
			[false; 4],
		]
		.into_iter()
		.enumerate()
		{
			for (stream, on) in grants.into_iter().enumerate() {
				let id = format!("grant-{agent}-{stream}");
				assert_eq!(checked(&home, &id), Some(on), "{id}");
				assert!(
					tag(&home, &id).is_some_and(|tag| tag.contains("aria-label=")),
					"{id} names its agent and stream"
				);
			}
			let pick = format!("pick-{agent}");
			assert_eq!(checked(&home, &pick), Some(agent == 0), "{pick}");
			let radio = tag(&home, &pick).expect("a radio for each agent");
			assert!(radio.contains("type=\"radio\"") && radio.contains("name=\"agent\""));
			assert!(home.contains(&format!("for=\"{pick}\"")), "{pick} is named");
		}
		assert_eq!(home.matches("role=\"switch\"").count(), 12);
		assert_eq!(home.matches("type=\"radio\"").count(), 3);
		// An agent's radio comes before its switches, its wires and its
		// drawing, so the stylesheet reads its grants with `~`.
		let order = ["pick-1", "grant-1-0", "grant-1-3", "wire-1-0", "agent-1"]
			.map(|id| home.find(&format!("id=\"{id}\"")).expect(id));
		assert!(order.is_sorted(), "{order:?}");
	}

	#[test]
	fn the_line_is_written_into_every_scene_in_order() {
		let home = render_page(routes::Route::Home);
		let mut last = 0;
		for id in [
			"hero-line-2",
			"film-frame",
			"day-head",
			"day-street-sheet",
			"day-calls-sheet",
			"day-say-sheet",
			"day-screen-sheet",
			"day-night-sheet",
			"vault-book",
			"agents-head",
			"agents-book",
			"say-bubble",
			"tomorrow-sheet",
			"payoff-head",
			"start-title",
			"start-consent",
			"start-mark",
		] {
			let at = home
				.find(&format!("id=\"{id}\""))
				.unwrap_or_else(|| panic!("{id}"));
			assert!(at > last, "{id} follows the scene before it");
			last = at;
			assert!(
				tag(&home, id).is_some_and(|tag| tag.contains("data-spine")),
				"{id}"
			);
		}
		// The day leaves four strands, night falls and lifts, the notebook
		// takes them in and lets them out, they reach the agent before the
		// board is in view, each peels off to its switch, and the line ends in
		// a hop.
		for mark in [
			":s0", ":s1", ":s2", ":s3", ":n", ":w", ":m", ":e", ":k", ":p0", ":p3", ":a", ":h",
		] {
			assert!(home.contains(mark), "{mark}");
		}
		assert!(
			tag(&home, "share-2-switch")
				.is_some_and(|tag| tag.contains("data-tail=\"2=500,500:g\""))
		);
		// On phones each strand runs in along the top of its switch and out
		// underneath it to the fan.
		assert!(
			tag(&home, "share-2-out")
				.is_some_and(|tag| tag.contains("data-tail-narrow=\"2=500,1000\""))
		);
		// Tomorrow goes each stream's way both as today and changed, and
		// draws both, for the stylesheet to choose between.
		let tomorrow = tag(&home, "tomorrow-sheet").expect("tomorrow");
		for stream in 0..4 {
			for held in [format!("?{stream}"), format!("!{stream}")] {
				assert!(tomorrow.contains(&held), "{held}");
			}
			for way in ["was", "will"] {
				assert!(
					home.contains(&format!("data-{way}=\"{stream}\"")),
					"{way} {stream}"
				);
			}
		}
	}

	#[test]
	fn every_choice_of_streams_gets_one_suggestion() {
		use crate::components::ADVICE;
		let given = |shared: [bool; 4]| {
			ADVICE
				.iter()
				.position(|(needs, _)| needs.iter().all(|&stream| shared[stream]))
				.expect("the last advice needs nothing")
		};
		for choice in 0..16u8 {
			let shared = [0, 1, 2, 3].map(|stream| choice & (1 << stream) != 0);
			let advice = ADVICE[given(shared)].1;
			assert_eq!(
				advice == "Nothing shared. Nothing seen.",
				choice == 0,
				"{shared:?}"
			);
		}
		assert_eq!(
			ADVICE[given([false, true, false, true])].1,
			"Late calls cost you 40 min of sleep."
		);
		assert_eq!(
			ADVICE[given([false, false, false, true])].1,
			"Lights out by 11 suits you."
		);
		// Every flip of any one switch, from any choice, changes the advice.
		for choice in 0..16u8 {
			let shared = [0, 1, 2, 3].map(|stream| choice & (1 << stream) != 0);
			for stream in 0..4 {
				let mut flipped = shared;
				flipped[stream] = !flipped[stream];
				assert_ne!(
					given(shared),
					given(flipped),
					"{shared:?} flipping {stream}"
				);
			}
		}
		let home = render_page(routes::Route::Home);
		for (index, (_, advice)) in ADVICE.iter().enumerate() {
			assert!(tag(&home, &format!("say-{index}")).is_some(), "{advice}");
		}
		assert!(tag(&home, "say-live").is_some_and(|tag| tag.contains("aria-live=\"polite\"")));
	}

	#[test]
	fn the_film_works_without_script_and_never_asks_for_captions_cross_origin() {
		let home = render_page(routes::Route::Home);
		for file in [FILM_WEBM, FILM_MP4, FILM_POSTER] {
			assert!(
				file.starts_with(FILM_CUT),
				"{file} is built from the cut's name"
			);
		}
		let poster = format!("src=\"{FILM_BASE}{FILM_POSTER}\"");
		let play = format!("href=\"{FILM_BASE}{FILM_MP4}\"");
		assert!(home.contains(&poster));
		assert!(home.contains(&play), "Play with sound links to the MP4");
		assert!(home.contains(&format!("data-webm=\"{FILM_BASE}{FILM_WEBM}\"")));
		let video = tag(&home, "film-video").expect("the film's video surface");
		assert!(video.starts_with("<video"));
		assert!(video.contains("playsinline"));
		assert!(!video.contains("crossorigin"));
		assert!(
			!video.contains("autoplay"),
			"playback waits for the hydrator"
		);
		assert!(!home.contains("<track"));
	}

	#[test]
	fn source_install_state_renders_the_source_guide_and_capture_warning() {
		let hero = render_hero(false);
		let start = render_start(false);
		let source_href = format!("href=\"{SOURCE_GUIDE}\"");
		for html in [&hero, &start] {
			assert!(html.contains(&source_href));
			assert!(html.contains("Install from source"));
			assert!(!html.contains(MACOS_DOWNLOAD));
			assert!(!html.contains("releases/latest/download"));
		}
		assert!(start.contains("No signed download yet"));
		assert!(start.contains("released"));
		assert!(start.contains(CAPTURE_WARNING));
		assert!(CAPTURE_WARNING.contains("starts recording immediately"));
		assert!(CAPTURE_WARNING.contains("microphone and call audio"));
		assert!(start.contains("Read the source guide first."));
	}

	#[test]
	fn published_release_state_renders_the_apple_silicon_download() {
		let hero = render_hero(true);
		let start = render_start(true);
		let download_href = format!("href=\"{MACOS_DOWNLOAD}\"");
		let source_href = format!("href=\"{SOURCE_GUIDE}\"");
		for html in [&hero, &start] {
			assert!(html.contains(&download_href));
			assert!(html.contains("Download for Mac"));
			assert!(!html.contains("no signed download"));
		}
		assert!(start.contains("Apple silicon Macs"));
		assert!(start.contains(&source_href));
		assert!(start.contains("Install from source"));
		assert!(start.contains(CAPTURE_WARNING));
	}

	#[test]
	fn home_renders_the_checked_in_install_gate() {
		let home = render_page(routes::Route::Home);
		let copy = install_copy(MACOS_RELEASE_AVAILABLE);
		let primary_href = format!("href=\"{}\"", copy.primary.href);
		assert!(home.matches(&primary_href).count() >= 2);
		assert!(home.contains(CAPTURE_WARNING));
	}

	/// The opening tag of the element with `id`, if it is rendered.
	fn tag<'a>(html: &'a str, id: &str) -> Option<&'a str> {
		let at = html.find(&format!("id=\"{id}\""))?;
		let start = html[..at].rfind('<')?;
		let end = at + html[at..].find('>')?;
		Some(&html[start..end])
	}

	/// Whether the input with `id` is rendered checked, if it is rendered.
	fn checked(html: &str, id: &str) -> Option<bool> {
		tag(html, id).map(|input| input.contains(" checked"))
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

	fn render_start(release_available: bool) -> String {
		leptoskit::web::render_document_sync(
			&leptoskit::web::SsrOptions::default(),
			|| {},
			move || {
				leptoskit::reactive::provide_context(store::Store::default());
				leptoskit::web::render(Start(release_available))
			},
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
