//! Lightweight browser hydrator for the server-rendered whelmo landing page.
//!
//! All page markup, hand-drawn Skribble SVGs, and appearance-scoped CSS rules
//! (`data-lk-appearance="light"|"dark"`) are pre-rendered by SSR. In the
//! browser this module attaches only the interactive behaviors — theme cycling
//! and persistence, mobile navigation toggle, FAQ disclosures, and the film —
//! without shipping `skribble_rough`, `leptoskit_web`, `leptoskit_native`, or
//! duplicated static copy in Wasm. The home page's question picker and agent
//! switches are native inputs the stylesheet follows, so they need nothing
//! here.

mod journey;

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use web_sys::Document;
use web_sys::Element;
use web_sys::Event;
use web_sys::HtmlImageElement;
use web_sys::HtmlVideoElement;
use web_sys::IntersectionObserver;
use web_sys::IntersectionObserverEntry;
use web_sys::IntersectionObserverInit;
use web_sys::Window;

const STORAGE_KEY: &str = "quant-landing-appearance";
const REPOSITORY: &str = "https://github.com/leptoskit/whelmo";

/// The share of the film that must be on screen before it plays by itself.
const PLAY_RATIO: f64 = 0.6;

/// Below this share on screen, the film pauses.
const PAUSE_RATIO: f64 = 0.25;

const QUESTIONS: [(&str, &str); 5] = [
	(
		"Is whelmo open source?",
		"Yes. The vault, the daemon, the CLI, the MCP server, the relay and this site live in one \
		 repository under the Unlicense: public domain, no strings.",
	),
	(
		"Does any server ever hold my key?",
		"No. The vault key is 256 random bits, stored only wrapped: under your passphrase with \
		 Argon2id, and in your OS keychain so the daemon can start at login. The relay only joins \
		 two encrypted connections and never holds a key.",
	),
	(
		"Can I get my data out, and delete it?",
		"Nothing is held anywhere but your vault. You can read your history back with quant \
		 search, quant series and quant overview, save audio as an .m4a with quant rewind export, \
		 or delete records by stream and time range with quant purge, along with their derived \
		 records, claims and embeddings; secure_delete overwrites the pages. Purging needs your \
		 passphrase.",
	),
	(
		"What if an agent has a shell on my machine?",
		"It still cannot approve itself. Approving a grant, purging data, changing or pausing \
		 capture, and reading the full audit log need an owner session: your passphrase, or Touch \
		 ID on a device you enrolled.",
	),
	(
		"Does it work without the internet?",
		"Yes. Capture, the vault and search run on your Mac. The only network paths are the ones \
		 you switch on: a link for your phone on the local network, and an optional relay. \
		 Learning models are only ever reached on loopback addresses, so vault text cannot leave \
		 through a changed DNS name or a proxy.",
	),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Appearance {
	System,
	Light,
	Dark,
}

impl Appearance {
	fn next(self) -> Self {
		match self {
			Self::System => Self::Light,
			Self::Light => Self::Dark,
			Self::Dark => Self::System,
		}
	}

	fn attr(self) -> Option<&'static str> {
		match self {
			Self::System => None,
			Self::Light => Some("light"),
			Self::Dark => Some("dark"),
		}
	}

	fn aria_label(self) -> &'static str {
		match self {
			Self::System => "Colour theme: system. Press to use light mode.",
			Self::Light => "Colour theme: light. Press to use dark mode.",
			Self::Dark => "Colour theme: dark. Press to follow your system.",
		}
	}
}

/// Hydrates server markup when the document's hydration script calls it.
#[wasm_bindgen]
pub fn hydrate() {
	let Some(window) = web_sys::window() else {
		return;
	};
	let Some(doc) = window.document() else {
		return;
	};

	let mut listeners: Vec<Closure<dyn FnMut(Event)>> = Vec::new();
	wire_theme(&window, &doc, &mut listeners);
	wire_nav_menu(&doc, &mut listeners);
	wire_faq(&doc, &mut listeners);
	wire_film(&window, &doc, &mut listeners);
	journey::wire(&window, &doc);

	if let Some(root) = doc.document_element() {
		let _ = root.set_attribute("data-hydrated", "true");
	}
	// Listeners live for the lifetime of the document.
	std::mem::forget(listeners);
}

fn wire_theme(window: &Window, doc: &Document, listeners: &mut Vec<Closure<dyn FnMut(Event)>>) {
	let saved = window
		.local_storage()
		.ok()
		.flatten()
		.and_then(|storage| storage.get_item(STORAGE_KEY).ok().flatten());
	let initial = match saved.as_deref() {
		Some("light") => Appearance::Light,
		Some("dark") => Appearance::Dark,
		_ => Appearance::System,
	};
	let state = Rc::new(Cell::new(initial));
	apply_appearance(window, doc, initial, false);

	let Some(button) = doc.get_element_by_id("theme-toggle") else {
		return;
	};
	update_theme_button(&button, initial);

	let window = window.clone();
	let doc = doc.clone();
	let btn = button.clone();
	let cb = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
		let next = state.get().next();
		state.set(next);
		apply_appearance(&window, &doc, next, true);
		update_theme_button(&btn, next);
	});
	let _ = button.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
	listeners.push(cb);
}

fn apply_appearance(window: &Window, doc: &Document, appearance: Appearance, persist: bool) {
	if let Some(root) = doc.document_element() {
		if let Some(value) = appearance.attr() {
			let _ = root.set_attribute("data-theme", value);
			let _ = root.set_attribute("data-lk-appearance", value);
		} else {
			let _ = root.remove_attribute("data-theme");
			let _ = root.remove_attribute("data-lk-appearance");
		}
	}
	if persist && let Some(storage) = window.local_storage().ok().flatten() {
		let _ = if let Some(value) = appearance.attr() {
			storage.set_item(STORAGE_KEY, value)
		} else {
			storage.remove_item(STORAGE_KEY)
		};
	}
}

fn update_theme_button(button: &Element, appearance: Appearance) {
	// The page selects the matching vector from data-theme, including system
	// mode.
	let _ = button.set_attribute("aria-label", appearance.aria_label());
}

fn wire_nav_menu(doc: &Document, listeners: &mut Vec<Closure<dyn FnMut(Event)>>) {
	let Some(button) = doc.get_element_by_id("menu-toggle") else {
		return;
	};
	let Some(nav) = doc.get_element_by_id("nav") else {
		return;
	};
	let open = Rc::new(Cell::new(false));
	let doc = doc.clone();
	let btn = button.clone();
	let cb = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
		let next = !open.get();
		open.set(next);
		btn.set_text_content(Some(if next { "Close" } else { "Menu" }));
		let _ = btn.set_attribute("aria-expanded", if next { "true" } else { "false" });
		if let Some(existing) = doc.get_element_by_id("nav-menu") {
			existing.remove();
		}
		if next {
			let menu = el(&doc, "div");
			menu.set_id("nav-menu");
			let _ = menu.set_attribute("role", "navigation");
			let _ = menu.set_attribute("aria-label", "Sections");
			for (label, href) in [
				("Your day", "/#day"),
				("Agents", "/#agents"),
				("Privacy", "/privacy"),
				("Start", "/#start"),
				("GitHub", REPOSITORY),
			] {
				let link = el(&doc, "a");
				let _ = link.set_attribute("href", href);
				let _ = link.set_attribute("aria-label", label);
				let span = el(&doc, "span");
				span.set_text_content(Some(label));
				let _ = link.append_child(&span);
				let _ = menu.append_child(&link);
			}
			let _ = nav.append_child(&menu);
		}
	});
	let _ = button.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
	listeners.push(cb);
}

fn wire_faq(doc: &Document, listeners: &mut Vec<Closure<dyn FnMut(Event)>>) {
	const BUTTON_IDS: [&str; 5] = [
		"faq-0-button",
		"faq-1-button",
		"faq-2-button",
		"faq-3-button",
		"faq-4-button",
	];
	const MARKER_IDS: [&str; 5] = [
		"faq-0-marker",
		"faq-1-marker",
		"faq-2-marker",
		"faq-3-marker",
		"faq-4-marker",
	];
	const ITEM_IDS: [&str; 5] = ["faq-0", "faq-1", "faq-2", "faq-3", "faq-4"];
	const ANSWER_IDS: [&str; 5] = [
		"faq-0-answer",
		"faq-1-answer",
		"faq-2-answer",
		"faq-3-answer",
		"faq-4-answer",
	];

	for index in 0..QUESTIONS.len() {
		let Some(button) = doc.get_element_by_id(BUTTON_IDS[index]) else {
			continue;
		};
		let Some(item) = doc.get_element_by_id(ITEM_IDS[index]) else {
			continue;
		};
		let marker_paths = doc
			.get_element_by_id(MARKER_IDS[index])
			.and_then(|marker| marker.query_selector("path").ok().flatten())
			.and_then(|path| {
				let plus = path.get_attribute("d")?;
				let minus = strip_first_two_subpaths(&plus)?;
				Some((path, plus, minus))
			});
		let (question, answer) = QUESTIONS[index];
		let answer_id = ANSWER_IDS[index];
		let open = Rc::new(Cell::new(false));
		let doc = doc.clone();
		let btn = button.clone();

		let cb = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
			let next = !open.get();
			open.set(next);
			let _ = btn.set_attribute("aria-expanded", if next { "true" } else { "false" });
			if let Some((path, plus, minus)) = &marker_paths {
				let _ = path.set_attribute("d", if next { minus } else { plus });
			}
			if let Some(existing) = doc.get_element_by_id(answer_id) {
				existing.remove();
			}
			if next {
				let box_el = el(&doc, "div");
				box_el.set_id(answer_id);
				let _ = box_el.set_attribute("role", "region");
				let _ = box_el.set_attribute("aria-label", question);
				let text = el(&doc, "span");
				text.set_text_content(Some(answer));
				let _ = box_el.append_child(&text);
				let _ = item.append_child(&box_el);
			}
		});
		let _ = button.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
		listeners.push(cb);
	}
}

fn strip_first_two_subpaths(path: &str) -> Option<String> {
	let (_, after_first) = path.split_once('M')?;
	let (_, after_second) = after_first.split_once('M')?;
	let (_, after_third) = after_second.split_once('M')?;
	let mut minus = String::with_capacity(after_third.len() + 1);
	minus.push('M');
	minus.push_str(after_third);
	Some(minus)
}

/// The film: sources and native controls, muted looping playback while it
/// is mostly in view (never under reduced motion or Save-Data), a pause when
/// it leaves, and "Play with sound" restarting it from the beginning. The
/// figure's `data-film` tells the stylesheet what state it is in.
fn wire_film(window: &Window, doc: &Document, listeners: &mut Vec<Closure<dyn FnMut(Event)>>) {
	let Some(figure) = doc.get_element_by_id("film") else {
		return;
	};
	let Some(video) = doc
		.get_element_by_id("film-video")
		.and_then(|node| node.dyn_into::<HtmlVideoElement>().ok())
	else {
		return;
	};
	let quiet = media_matches(window, "(prefers-reduced-motion: reduce)") || saves_data(window);
	let with_sound = Rc::new(Cell::new(false));

	// Without script the surface is a picture, named as one; once it can play,
	// its own controls speak for it. They appear with the first metadata, so
	// a slow or failed load never shows an empty player.
	let _ = video.remove_attribute("role");
	video.set_muted(true);
	video.set_default_muted(true);
	video.set_loop(true);
	video.set_preload(if quiet { "none" } else { "metadata" });
	if let Some(poster) = doc
		.get_element_by_id("film-poster")
		.and_then(|poster| poster.get_attribute("src"))
	{
		video.set_poster(&poster);
	}
	{
		let player = video.clone();
		listen(&video, "loadedmetadata", listeners, move |_| {
			player.set_controls(true);
		});
	}

	let fail = {
		let figure = figure.clone();
		move || {
			let _ = figure.set_attribute("data-film", "failed");
		}
	};
	// A source the browser cannot play is skipped without an error, so the
	// film has failed once a source errors and none is left to try.
	for (attr, kind) in [("data-webm", "video/webm"), ("data-mp4", "video/mp4")] {
		let Some(url) = video.get_attribute(attr) else {
			continue;
		};
		let source = el(doc, "source");
		let _ = source.set_attribute("src", &url);
		let _ = source.set_attribute("type", kind);
		let player = video.clone();
		let fail = fail.clone();
		let last = kind == "video/mp4";
		listen(&source, "error", listeners, move |_| {
			if last || player.network_state() == web_sys::HtmlMediaElement::NETWORK_NO_SOURCE {
				fail();
			}
		});
		let _ = video.append_child(&source);
	}
	{
		let fail = fail.clone();
		listen(&video, "error", listeners, move |_| fail());
	}

	if let Some(poster) = doc
		.get_element_by_id("film-poster")
		.and_then(|node| node.dyn_into::<HtmlImageElement>().ok())
	{
		let missing = {
			let poster = poster.clone();
			move || {
				let _ = poster.set_attribute("data-missing", "true");
			}
		};
		if poster.complete() && poster.natural_width() == 0 {
			missing();
		}
		listen(&poster, "error", listeners, move |_| missing());
	}

	// A play() the next pause() interrupts rejects; that is expected.
	let settle = Rc::new(Closure::<dyn FnMut(wasm_bindgen::JsValue)>::new(|_| {}));
	let play = {
		let video = video.clone();
		move || {
			if let Ok(promise) = video.play() {
				let _ = promise.catch(&settle);
			}
		}
	};

	if let Some(button) = doc.get_element_by_id("film-play") {
		let video = video.clone();
		let figure = figure.clone();
		let with_sound = with_sound.clone();
		let play = play.clone();
		listen(&button, "click", listeners, move |event| {
			event.prevent_default();
			with_sound.set(true);
			video.set_loop(false);
			video.set_muted(false);
			video.set_current_time(0.0);
			let _ = figure.set_attribute("data-film", "sound");
			play();
		});
	}
	{
		let figure = figure.clone();
		let with_sound = with_sound.clone();
		listen(&video, "ended", listeners, move |_| {
			with_sound.set(false);
			let _ = figure.set_attribute("data-film", "ready");
		});
	}

	let observed = {
		let video = video.clone();
		Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
			let Some(entry) = entries
				.iter()
				.last()
				.and_then(|entry| entry.dyn_into::<IntersectionObserverEntry>().ok())
			else {
				return;
			};
			let ratio = entry.intersection_ratio();
			if ratio < PAUSE_RATIO {
				let _ = video.pause();
			} else if ratio >= PLAY_RATIO && !quiet && !with_sound.get() && video.paused() {
				play();
			}
		})
	};
	let options = IntersectionObserverInit::new();
	options.set_threshold(&js_sys::Array::of2(&PAUSE_RATIO.into(), &PLAY_RATIO.into()));
	if let Ok(observer) =
		IntersectionObserver::new_with_options(observed.as_ref().unchecked_ref(), &options)
	{
		observer.observe(&figure);
	}
	observed.forget();

	if figure.get_attribute("data-film").as_deref() != Some("failed") {
		let _ = figure.set_attribute("data-film", "ready");
	}
}

/// Whether the media query `query` matches now.
fn media_matches(window: &Window, query: &str) -> bool {
	window
		.match_media(query)
		.ok()
		.flatten()
		.is_some_and(|list| list.matches())
}

/// Whether the visitor asked the browser to save data.
fn saves_data(window: &Window) -> bool {
	let navigator = window.navigator();
	js_sys::Reflect::get(&navigator, &"connection".into())
		.ok()
		.filter(wasm_bindgen::JsValue::is_object)
		.and_then(|connection| js_sys::Reflect::get(&connection, &"saveData".into()).ok())
		.is_some_and(|save| save.is_truthy())
}

/// Calls `handler` on each `kind` event at `target`, for the page's life.
fn listen(
	target: &web_sys::EventTarget,
	kind: &str,
	listeners: &mut Vec<Closure<dyn FnMut(Event)>>,
	handler: impl FnMut(Event) + 'static,
) {
	let callback = Closure::<dyn FnMut(Event)>::new(handler);
	let _ = target.add_event_listener_with_callback(kind, callback.as_ref().unchecked_ref());
	listeners.push(callback);
}

fn el(doc: &Document, tag: &str) -> Element {
	let Ok(node) = doc.create_element(tag) else {
		unreachable!();
	};
	let _ = node.set_attribute("data-lk-style", "");
	node
}
