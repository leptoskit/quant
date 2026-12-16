//! The owner console, mounted only by the browser build.
//!
//! Renders directly with `web_sys` DOM APIs (styled by `/owner.css`) so the
//! console ships as a minimal CSP-clean Wasm module without pulling any UI
//! framework, timezone database, or JSON parser into the browser.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::Date;
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen_futures::spawn_local;
use web_sys::Document;
use web_sys::Element;
use web_sys::Event;
use web_sys::HtmlButtonElement;
use web_sys::HtmlInputElement;
use web_sys::Window;
use zeroize::Zeroizing;

mod api;

use api::Paused;
use api::Status;

const EXPIRED: &str = "Your session ended. Enter your vault passphrase to sign in again.";

type Handle = Rc<Zeroizing<String>>;

enum Phase {
	SignedOut(Option<&'static str>),
	SigningIn,
	Owner(Handle, StatusView),
	SigningOut,
}

enum StatusView {
	Loading,
	Ready(api::Snapshot),
	Unavailable(&'static str),
}

struct SignInDom {
	root: Element,
	input: HtmlInputElement,
	submit: HtmlButtonElement,
	notice: Element,
}

struct DashboardDom {
	root: Element,
	refresh: HtmlButtonElement,
	body: Element,
}

struct Inner {
	window: Window,
	doc: Document,
	slot: Element,
	phase: Phase,
	generation: u64,
	expiry_timer: Option<(i32, Closure<dyn FnMut()>)>,
	sign_in_dom: SignInDom,
	dashboard_dom: DashboardDom,
	showing_dashboard: bool,
}

#[derive(Clone)]
struct Console(Rc<RefCell<Inner>>);

impl Console {
	fn mount(window: &Window, doc: Document) {
		let Some(body) = doc.body() else { return };

		let main = el(&doc, "main", Some("console"));
		let masthead = el(&doc, "header", Some("masthead"));
		let brand = el(&doc, "div", Some("brand"));
		let logo = el(&doc, "img", None);
		let _ = logo.set_attribute("src", "/assets/splash.svg");
		let _ = logo.set_attribute("alt", "");
		let _ = logo.set_attribute("width", "48");
		let _ = logo.set_attribute("height", "48");
		let brand_name = el_text(&doc, "span", None, "whelmo");
		append(&brand, &[&logo, &brand_name]);
		let local = el_text(&doc, "span", Some("local"), "Local vault");
		append(&masthead, &[&brand, &local]);

		let slot = el(&doc, "div", None);
		append(&main, &[&masthead, &slot]);
		let _ = body.append_child(&main);

		// Build sign-in view once and reuse its nodes across transitions.
		let access = el(&doc, "section", Some("access"));
		let intro = el(&doc, "div", Some("intro"));
		let h1 = el_text(&doc, "h1", None, "Open your vault.");
		let intro_p = el_text(
			&doc,
			"p",
			None,
			"Use your vault passphrase to see what whelmo is recording on this machine.",
		);
		append(&intro, &[&h1, &intro_p]);

		let form = el(&doc, "form", Some("sign-in"));
		let _ = form.set_attribute("autocomplete", "off");
		let label = el_text(&doc, "label", None, "Vault passphrase");
		let _ = label.set_attribute("for", "passphrase");

		let Ok(input) = el(&doc, "input", None).dyn_into::<HtmlInputElement>() else {
			return;
		};
		input.set_id("passphrase");
		input.set_type("password");
		input.set_autocomplete("off");
		input.set_required(true);

		let Ok(submit) =
			el_text(&doc, "button", Some("primary"), "Sign in").dyn_into::<HtmlButtonElement>()
		else {
			return;
		};
		submit.set_type("submit");

		let notice = el(&doc, "p", Some("notice"));
		let _ = notice.set_attribute("role", "status");

		append(&form, &[&label, &input, &submit, &notice]);
		append(&access, &[&intro, &form]);

		// Build dashboard chrome once; only its status body swaps on snapshot
		// updates.
		let dashboard = el(&doc, "section", Some("dashboard"));
		let toolbar = el(&doc, "header", Some("toolbar"));
		let dash_h1 = el_text(&doc, "h1", None, "Vault status");
		let actions = el(&doc, "div", Some("actions"));
		let Ok(refresh) =
			el_text(&doc, "button", None, "Refresh status").dyn_into::<HtmlButtonElement>()
		else {
			return;
		};
		let Ok(sign_out) =
			el_text(&doc, "button", None, "Sign out").dyn_into::<HtmlButtonElement>()
		else {
			return;
		};
		append(&actions, &[&refresh, &sign_out]);
		append(&toolbar, &[&dash_h1, &actions]);
		let dash_body = el(&doc, "div", None);
		append(&dashboard, &[&toolbar, &dash_body]);

		let _ = slot.append_child(&access);

		let console = Self(Rc::new(RefCell::new(Inner {
			window: window.clone(),
			doc,
			slot,
			phase: Phase::SignedOut(None),
			generation: 0,
			expiry_timer: None,
			sign_in_dom: SignInDom {
				root: access,
				input: input.clone(),
				submit,
				notice,
			},
			dashboard_dom: DashboardDom {
				root: dashboard,
				refresh: refresh.clone(),
				body: dash_body,
			},
			showing_dashboard: false,
		})));

		let mut listeners = Vec::with_capacity(4);

		// Form submit
		{
			let console = console.clone();
			let input = input.clone();
			let cb = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
				event.prevent_default();
				let passphrase = Zeroizing::new(input.value());
				input.set_value("");
				console.sign_in(passphrase);
			});
			let _ = form.add_event_listener_with_callback("submit", cb.as_ref().unchecked_ref());
			listeners.push(cb);
		}

		// Refresh button
		{
			let console = console.clone();
			let cb = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
				console.refresh();
			});
			let _ = refresh.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
			listeners.push(cb);
		}

		// Sign-out button
		{
			let console = console.clone();
			let cb = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
				console.sign_out();
			});
			let _ = sign_out.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
			listeners.push(cb);
		}

		// Clear credentials and session state when the document is
		// hidden/unloaded.
		{
			let console = console.clone();
			let cb = Closure::<dyn FnMut(Event)>::new(move |_event: Event| {
				input.set_value("");
				console.end(None);
			});
			let _ =
				window.add_event_listener_with_callback("pagehide", cb.as_ref().unchecked_ref());
			listeners.push(cb);
		}

		console.render();
		// Keep the console and its DOM listeners alive for the lifetime of the
		// page.
		std::mem::forget(listeners);
		std::mem::forget(console);
	}

	fn clear_expiry(&self) {
		let mut inner = self.0.borrow_mut();
		if let Some((id, _cb)) = inner.expiry_timer.take() {
			inner.window.clear_timeout_with_handle(id);
		}
	}

	// Discard any result still in flight when the document leaves or a
	// session ends. A history restoration starts at the sign-in screen.
	fn end(&self, notice: Option<&'static str>) {
		self.clear_expiry();
		{
			let mut inner = self.0.borrow_mut();
			inner.generation += 1;
			inner.phase = Phase::SignedOut(notice);
		}
		self.render();
	}

	fn sign_in(&self, passphrase: Zeroizing<String>) {
		let generation = {
			let mut inner = self.0.borrow_mut();
			if passphrase.is_empty() || !matches!(inner.phase, Phase::SignedOut(_)) {
				return;
			}
			inner.phase = Phase::SigningIn;
			inner.generation
		};
		self.render();

		let console = self.clone();
		spawn_local(async move {
			let result = api::login(passphrase).await;
			if console.0.borrow().generation != generation {
				return;
			}

			match result {
				Ok(handle) => {
					let handle = Rc::new(handle);
					console.0.borrow_mut().phase =
						Phase::Owner(Rc::clone(&handle), StatusView::Loading);
					console.render();
					console.load_status(&handle, generation).await;
				}
				Err(problem) => console.end(Some(problem.login_notice())),
			}
		});
	}

	fn refresh(&self) {
		let (handle, generation) = {
			let mut inner = self.0.borrow_mut();
			let handle = match &inner.phase {
				Phase::Owner(handle, StatusView::Ready(_) | StatusView::Unavailable(_)) => {
					Rc::clone(handle)
				}
				_ => return,
			};
			inner.phase = Phase::Owner(Rc::clone(&handle), StatusView::Loading);
			(handle, inner.generation)
		};
		self.render();

		let console = self.clone();
		spawn_local(async move { console.load_status(&handle, generation).await });
	}

	async fn load_status(&self, handle: &Handle, generation: u64) {
		let result = api::status(handle).await;
		if self.0.borrow().generation != generation {
			return;
		}

		let status = match result {
			Ok(snapshot) => {
				let remaining_ms = snapshot.expires_at_ms - Date::now();
				if !remaining_ms.is_finite() || remaining_ms <= 0.0 {
					self.end(Some(EXPIRED));
					return;
				}

				self.clear_expiry();
				#[allow(clippy::cast_possible_truncation)]
				let delay_ms = remaining_ms.ceil().min(f64::from(i32::MAX)) as i32;
				let console = self.clone();
				let cb = Closure::<dyn FnMut()>::new(move || {
					console.end(Some(EXPIRED));
				});
				let scheduled = self
					.0
					.borrow()
					.window
					.set_timeout_with_callback_and_timeout_and_arguments_0(
						cb.as_ref().unchecked_ref(),
						delay_ms,
					);
				let Ok(timer_id) = scheduled else {
					self.end(Some(
						"The browser could not track this session. Sign in again.",
					));
					return;
				};
				self.0.borrow_mut().expiry_timer = Some((timer_id, cb));
				StatusView::Ready(snapshot)
			}
			Err(api::Problem::Unauthorized) => {
				self.end(Some(EXPIRED));
				return;
			}
			Err(problem) => StatusView::Unavailable(problem.recovery_notice()),
		};

		self.0.borrow_mut().phase = Phase::Owner(Rc::clone(handle), status);
		self.render();
	}

	fn sign_out(&self) {
		let (handle, generation) = {
			let mut inner = self.0.borrow_mut();
			let handle = match &inner.phase {
				Phase::Owner(handle, _) => Rc::clone(handle),
				_ => return,
			};
			if let Some((id, _cb)) = inner.expiry_timer.take() {
				inner.window.clear_timeout_with_handle(id);
			}
			inner.generation += 1;
			inner.phase = Phase::SigningOut;
			(handle, inner.generation)
		};
		self.render();

		let console = self.clone();
		spawn_local(async move {
			let result = api::logout(&handle).await;
			if console.0.borrow().generation == generation {
				let notice = match result {
					Ok(()) | Err(api::Problem::Unauthorized) => "Signed out.",
					Err(_) => "Signed out of this page. The gateway could not confirm revocation.",
				};
				console.end(Some(notice));
			}
		});
	}

	fn render(&self) {
		let mut inner = self.0.borrow_mut();
		let want_dashboard = matches!(inner.phase, Phase::Owner(..));
		if want_dashboard != inner.showing_dashboard {
			inner.slot.set_text_content(None);
			let target = if want_dashboard {
				&inner.dashboard_dom.root
			} else {
				&inner.sign_in_dom.root
			};
			let _ = inner.slot.append_child(target);
			inner.showing_dashboard = want_dashboard;
		}

		match &inner.phase {
			Phase::SignedOut(notice) => {
				inner.sign_in_dom.input.set_disabled(false);
				inner.sign_in_dom.submit.set_disabled(false);
				inner.sign_in_dom.submit.set_text_content(Some("Sign in"));
				inner.sign_in_dom.notice.set_text_content(*notice);
			}
			Phase::SigningIn => {
				inner.sign_in_dom.input.set_disabled(true);
				inner.sign_in_dom.submit.set_disabled(true);
				inner
					.sign_in_dom
					.submit
					.set_text_content(Some("Signing in…"));
				inner.sign_in_dom.notice.set_text_content(None);
			}
			Phase::SigningOut => {
				inner.sign_in_dom.input.set_disabled(true);
				inner.sign_in_dom.submit.set_disabled(true);
				inner
					.sign_in_dom
					.submit
					.set_text_content(Some("Signing out…"));
				inner.sign_in_dom.notice.set_text_content(None);
			}
			Phase::Owner(_, status_view) => {
				inner
					.dashboard_dom
					.refresh
					.set_disabled(matches!(status_view, StatusView::Loading));
				inner.dashboard_dom.body.set_text_content(None);
				let content = match status_view {
					StatusView::Ready(snapshot) => build_status_details(&inner.doc, snapshot),
					StatusView::Unavailable(notice) => build_status_message(&inner.doc, notice),
					StatusView::Loading => build_status_message(&inner.doc, "Checking the vault…"),
				};
				let _ = inner.dashboard_dom.body.append_child(&content);
			}
		}
	}
}

/// Mount the owner console when the browser loads the Wasm module.
#[wasm_bindgen(start)]
pub fn start() {
	if let Some(window) = web_sys::window()
		&& let Some(doc) = window.document()
	{
		Console::mount(&window, doc);
	}
}

fn build_status_message(doc: &Document, message: &str) -> Element {
	let p = el_text(doc, "p", Some("status-message"), message);
	let _ = p.set_attribute("role", "status");
	p
}

fn build_status_details(doc: &Document, snapshot: &api::Snapshot) -> Element {
	let Status {
		capture,
		paused,
		pending_clients,
		active_grants,
		version,
		vault_id,
	} = &snapshot.status;

	let overview = el(doc, "div", Some("overview"));

	let metrics = el(doc, "dl", Some("metrics"));
	append(
		&metrics,
		&[
			&build_stat(doc, "Active grants", *active_grants),
			&build_stat(doc, "Pending approvals", *pending_clients),
		],
	);

	let sources_sec = el(doc, "section", Some("sources"));
	let sources_h2 = el_text(doc, "h2", None, "Capture");
	let capture_summary = match paused {
		Some(Paused::UntilResumed) => "Capture is paused.".to_owned(),
		Some(Paused::Until(until_ms)) => {
			let mut text = String::from("Capture is paused until ");
			text.push_str(&local_time(*until_ms));
			text.push('.');
			text
		}
		None if capture.is_empty() => "The daemon reports no capture sources.".to_owned(),
		None => "Sources reported by the daemon.".to_owned(),
	};
	let summary_p = el_text(doc, "p", None, &capture_summary);
	let ul = el(doc, "ul", None);
	for source in capture {
		let li = el(doc, "li", None);
		let info = el(doc, "div", None);
		let name = el_text(doc, "strong", None, &source.source);
		let detail = el_text(doc, "p", None, source.detail.as_deref().unwrap_or(""));
		append(&info, &[&name, &detail]);
		let activity = if source.running { "Running" } else { "Stopped" };
		let mut count_text = String::with_capacity(activity.len() + 24);
		count_text.push_str(activity);
		count_text.push_str(" · ");
		push_u64(&mut count_text, source.captured);
		count_text.push_str(" records");
		let count = el_text(doc, "span", Some("source-count"), &count_text);
		append(&li, &[&info, &count]);
		let _ = ul.append_child(&li);
	}
	append(&sources_sec, &[&sources_h2, &summary_p, &ul]);

	let metadata = el(doc, "dl", Some("metadata"));
	let vault_row = build_meta_row(doc, "Vault ID", &el_text(doc, "dd", None, vault_id));
	let ver_row = build_meta_row(doc, "Daemon version", &el_text(doc, "dd", None, version));
	let time_el = el_text(doc, "time", None, &local_time(snapshot.expires_at_ms));
	let _ = time_el.set_attribute("datetime", &snapshot.expires_at_iso);
	let exp_dd = el(doc, "dd", None);
	let _ = exp_dd.append_child(&time_el);
	let exp_row = build_meta_row(doc, "Session expires", &exp_dd);
	append(&metadata, &[&vault_row, &ver_row, &exp_row]);

	append(&overview, &[&metrics, &sources_sec, &metadata]);
	overview
}

fn build_stat(doc: &Document, label: &str, count: u64) -> Element {
	let row = el(doc, "div", None);
	let dt = el_text(doc, "dt", None, label);
	let mut buf = String::with_capacity(20);
	push_u64(&mut buf, count);
	let dd = el_text(doc, "dd", None, &buf);
	append(&row, &[&dt, &dd]);
	row
}

fn push_u64(out: &mut String, mut value: u64) {
	if value == 0 {
		out.push('0');
		return;
	}
	let mut digits = [0_u8; 20];
	let mut len = 0;
	while value > 0 {
		digits[len] = b'0' + (value % 10) as u8;
		value /= 10;
		len += 1;
	}
	while len > 0 {
		len -= 1;
		out.push(digits[len] as char);
	}
}

fn build_meta_row(doc: &Document, label: &str, dd: &Element) -> Element {
	let row = el(doc, "div", None);
	let dt = el_text(doc, "dt", None, label);
	append(&row, &[&dt, dd]);
	row
}

fn el(doc: &Document, tag: &str, class: Option<&str>) -> Element {
	let Ok(node) = doc.create_element(tag) else {
		unreachable!();
	};
	if let Some(class) = class {
		node.set_class_name(class);
	}
	node
}

fn el_text(doc: &Document, tag: &str, class: Option<&str>, text: &str) -> Element {
	let node = el(doc, tag, class);
	node.set_text_content(Some(text));
	node
}

fn append(parent: &Element, children: &[&Element]) {
	for child in children {
		let _ = parent.append_child(child);
	}
}

fn local_time(ms: f64) -> String {
	Date::new(&JsValue::from_f64(ms))
		.to_locale_string("default", &JsValue::UNDEFINED)
		.into()
}
