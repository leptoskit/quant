//! Lightweight browser hydrator for the server-rendered Quant landing page.
//!
//! All page markup, hand-drawn Skribble SVGs, and appearance-scoped CSS rules
//! (`data-lk-appearance="light"|"dark"`) are pre-rendered by SSR. In the
//! browser this module attaches only the interactive behaviors — theme cycling
//! and persistence, mobile navigation toggle, FAQ disclosures, and the memory
//! claim correction demo — without shipping `skribble_rough`, `leptoskit_web`,
//! `leptoskit_native`, or duplicated static copy in Wasm.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use web_sys::Document;
use web_sys::Element;
use web_sys::Event;
use web_sys::HtmlInputElement;
use web_sys::Window;

const STORAGE_KEY: &str = "quant-landing-appearance";
const REPOSITORY: &str = "https://github.com/leptoskit/quant";
const HELD_CLAIM: &str = "Prefers tea when travelling";

const QUESTIONS: [(&str, &str); 5] = [
	(
		"Is Quant open source?",
		"Yes. The vault, the daemon, the CLI, the MCP server, the relay and this site are all in \
		 one repository, released under the Unlicense: public domain, no strings.",
	),
	(
		"Does any server ever hold my key?",
		"No. The vault key is 256 random bits, stored only wrapped: under your passphrase with \
		 Argon2id, and in your OS keychain so the daemon can start at login. The relay only joins \
		 two encrypted connections and never holds a key.",
	),
	(
		"Can I get my data out, and delete it?",
		"Nothing is held anywhere but your vault. You can read it back through the CLI (quant \
		 search, quant series, quant overview), and save audio as an .m4a with quant rewind \
		 export. quant purge deletes records by stream and time range, with their derived \
		 records, claims and embeddings, and secure_delete overwrites the pages. Purging needs \
		 your passphrase.",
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

	fn label(self) -> &'static str {
		match self {
			Self::System => "Auto",
			Self::Light => "Paper",
			Self::Dark => "Chalk",
		}
	}

	fn aria_label(self) -> &'static str {
		match self {
			Self::System => "Colour theme: following your system. Press to use paper.",
			Self::Light => "Colour theme: paper. Press to use chalk.",
			Self::Dark => "Colour theme: chalk. Press to follow your system.",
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
	wire_memory(&doc, &mut listeners);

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
	button.set_text_content(Some(appearance.label()));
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
				("How it works", "/#how-it-works"),
				("Privacy", "/privacy"),
				("Open source", REPOSITORY),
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

fn wire_memory(doc: &Document, listeners: &mut Vec<Closure<dyn FnMut(Event)>>) {
	let Some(buttons_wrap) = doc.get_element_by_id("claim-buttons") else {
		return;
	};
	let Ok(buttons) = buttons_wrap.query_selector_all("button") else {
		return;
	};
	let Some(correct_btn) = buttons.item(0).and_then(|n| n.dyn_into::<Element>().ok()) else {
		return;
	};
	let Some(approve_btn) = buttons.item(1).and_then(|n| n.dyn_into::<Element>().ok()) else {
		return;
	};

	// Correct this
	{
		let doc = doc.clone();
		let cb = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
			let Some(field) = doc.get_element_by_id("claim-field") else {
				return;
			};
			let Ok(Some(input_el)) = field.query_selector("input") else {
				return;
			};
			let Ok(input) = input_el.dyn_into::<HtmlInputElement>() else {
				return;
			};
			let draft = input.value();
			if draft.trim().is_empty() {
				return;
			}
			if let Some(state_el) = doc.get_element_by_id("claim-held-state") {
				state_el.set_text_content(Some("retired. Your word now outranks it."));
			}
			if let Some(actions) = doc.get_element_by_id("claim-actions") {
				actions.remove();
			}
			if let Some(held_text) = doc.get_element_by_id("claim-held-text")
				&& let Some(parent) = held_text.parent_node()
			{
				let fixed = el(&doc, "div");
				fixed.set_id("claim-fixed");
				let _ = fixed.set_attribute("role", "group");
				let _ = fixed.set_attribute("aria-label", "Your correction");

				let badge_wrap = el(&doc, "div");
				badge_wrap.set_id("claim-fixed-badge");
				if let Some(owner_badge) = doc.get_element_by_id("claim-owner-badge")
					&& let Some(first_child) = owner_badge.first_element_child()
					&& let Ok(cloned) = first_child.clone_node_with_deep(true)
				{
					let _ = badge_wrap.append_child(&cloned);
				}
				let fixed_text = el(&doc, "span");
				fixed_text.set_id("claim-fixed-text");
				fixed_text.set_text_content(Some(&draft));
				let _ = fixed.append_child(&badge_wrap);
				let _ = fixed.append_child(&fixed_text);
				let _ = parent.insert_before(&fixed, Some(&held_text));

				let struck = el(&doc, "div");
				struck.set_id("claim-held-struck");
				let struck_text = el(&doc, "span");
				struck_text.set_id("claim-held-text-struck");
				struck_text.set_text_content(Some(HELD_CLAIM));
				let _ = struck.append_child(&struck_text);
				let _ = parent.replace_child(&struck, &held_text);
			}
		});
		let _ = correct_btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
		listeners.push(cb);
	}

	// Approve
	{
		let doc = doc.clone();
		let cb = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
			if let Some(state_el) = doc.get_element_by_id("claim-held-state") {
				state_el.set_text_content(Some("approved. It stays marked as inferred."));
			}
			if let Some(actions) = doc.get_element_by_id("claim-actions") {
				actions.remove();
			}
		});
		let _ = approve_btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
		listeners.push(cb);
	}
}

fn el(doc: &Document, tag: &str) -> Element {
	let Ok(node) = doc.create_element(tag) else {
		unreachable!();
	};
	let _ = node.set_attribute("data-lk-style", "");
	node
}
