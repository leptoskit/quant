//! The owner console, mounted only by the browser build.
//!
//! The page is the Leptoskit web runtime: `html` builders for the document,
//! and two listeners on the window for the places a person acts, so a redraw
//! never has to hand a control a new closure. The session handle stays in
//! this module's page memory; neither the passphrase nor the handle is
//! stored in browser storage, a URL, or a cookie.

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use leptoskit::reactive::GetValue;
use leptoskit::reactive::RwSignal;
use leptoskit::reactive::Set;
use leptoskit::reactive::StoredValue;
use leptoskit::reactive::UpdateValue;
use leptoskit::reactive::With;
use leptoskit::reactive::WithUntracked;
use leptoskit::reactive::spawn_local;
use leptoskit::web::HtmlElement;
use leptoskit::web::HtmlNode;
use leptoskit::web::html;
use wasm_bindgen::prelude::wasm_bindgen;
use zeroize::Zeroizing;

mod api;

use api::Paused;
use api::Status;

const EXPIRED: &str = "Your session ended. Enter your vault passphrase to sign in again.";

const SIGN_IN_ID: &str = "sign-in";
const PASSPHRASE_ID: &str = "passphrase";
const REFRESH_ID: &str = "refresh-status";
const SIGN_OUT_ID: &str = "sign-out";

type Handle = Arc<Zeroizing<String>>;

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

#[derive(Clone, Copy)]
struct Console {
	phase: RwSignal<Phase>,
	generation: StoredValue<u64>,
	expiry: StoredValue<u64>,
}

impl Console {
	fn new() -> Self {
		Self {
			phase: RwSignal::new(Phase::SignedOut(None)),
			generation: StoredValue::new(0),
			expiry: StoredValue::new(0),
		}
	}

	// Discard any result still in flight when the document leaves or a
	// session ends. A history restoration starts at the sign-in screen.
	fn end(self, notice: Option<&'static str>) {
		self.generation.update_value(|generation| *generation += 1);
		self.clear_expiry();
		self.phase.set(Phase::SignedOut(notice));
	}

	// The runtime's one-shot timer cannot be cancelled, so an epoch retires a
	// timer that a new session, a refresh, or a departure has overtaken.
	fn clear_expiry(self) {
		self.expiry.update_value(|epoch| *epoch += 1);
	}

	fn arm_expiry(self, remaining: Duration) {
		self.clear_expiry();
		let epoch = self.expiry.get_value();
		leptoskit::web::set_timeout(
			move || {
				if self.expiry.get_value() == epoch {
					self.end(Some(EXPIRED));
				}
			},
			remaining,
		);
	}

	fn sign_in(self, passphrase: Zeroizing<String>) {
		if passphrase.is_empty()
			|| !self
				.phase
				.with_untracked(|phase| matches!(phase, Phase::SignedOut(_)))
		{
			return;
		}

		let generation = self.generation.get_value();
		self.phase.set(Phase::SigningIn);
		spawn_local(async move {
			let result = api::login(passphrase).await;
			if self.generation.get_value() != generation {
				return;
			}

			match result {
				Ok(handle) => {
					let handle = Arc::new(handle);
					self.phase
						.set(Phase::Owner(Arc::clone(&handle), StatusView::Loading));
					self.load_status(&handle, generation).await;
				}
				Err(problem) => self.end(Some(problem.login_notice())),
			}
		});
	}

	/// Signs in with what the passphrase field holds, then discards it.
	fn submit(self) {
		let Some(input) = passphrase_field() else {
			return;
		};

		let passphrase = Zeroizing::new(input.value());
		input.set_value("");
		self.sign_in(passphrase);
	}

	fn refresh(self) {
		let handle = self.phase.with_untracked(|phase| {
			match phase {
				Phase::Owner(handle, StatusView::Ready(_) | StatusView::Unavailable(_)) => {
					Some(Arc::clone(handle))
				}
				_ => None,
			}
		});
		let Some(handle) = handle else { return };

		let generation = self.generation.get_value();
		self.phase
			.set(Phase::Owner(Arc::clone(&handle), StatusView::Loading));
		spawn_local(async move { self.load_status(&handle, generation).await });
	}

	async fn load_status(self, handle: &Handle, generation: u64) {
		let result = api::status(handle).await;
		if self.generation.get_value() != generation {
			return;
		}

		let status = match result {
			Ok(snapshot) => {
				let remaining = snapshot.expires_at.duration_since(Timestamp::now());
				if !remaining.is_positive() {
					self.end(Some(EXPIRED));
					return;
				}

				self.arm_expiry(remaining.unsigned_abs());
				StatusView::Ready(snapshot)
			}
			Err(api::Problem::Unauthorized) => {
				self.end(Some(EXPIRED));
				return;
			}
			Err(problem) => StatusView::Unavailable(problem.recovery_notice()),
		};

		self.phase.set(Phase::Owner(Arc::clone(handle), status));
	}

	fn sign_out(self) {
		let handle = self.phase.with_untracked(|phase| {
			match phase {
				Phase::Owner(handle, _) => Some(Arc::clone(handle)),
				_ => None,
			}
		});
		let Some(handle) = handle else { return };

		self.clear_expiry();
		self.generation.update_value(|generation| *generation += 1);
		let generation = self.generation.get_value();
		self.phase.set(Phase::SigningOut);
		spawn_local(async move {
			let result = api::logout(&handle).await;
			if self.generation.get_value() == generation {
				let notice = match result {
					Ok(()) | Err(api::Problem::Unauthorized) => "Signed out.",
					Err(_) => "Signed out of this page. The gateway could not confirm revocation.",
				};
				self.end(Some(notice));
			}
		});
	}

	/// Signs in when the console's own form submits, whether from Enter in
	/// the passphrase field or from its button.
	fn accept_submit(self, event: &web_sys::Event) {
		if !hit(event, SIGN_IN_ID) {
			return;
		}

		event.prevent_default();
		self.submit();
	}

	/// The toolbar's two actions, wherever inside a button the click landed.
	fn accept_click(self, event: &web_sys::Event) {
		if hit(event, REFRESH_ID) {
			self.refresh();
		} else if hit(event, SIGN_OUT_ID) {
			self.sign_out();
		}
	}

	/// The whole page for the current phase.
	fn page(self) -> HtmlNode {
		let content = self.phase.with(|phase| {
			match phase {
				Phase::Owner(_, status) => dashboard(status),
				phase => access(phase),
			}
		});

		html::main()
			.class("console")
			.child(masthead())
			.child(content)
			.into()
	}
}

/// Mount the owner console when the browser loads the Wasm module.
#[wasm_bindgen(start)]
pub fn start() {
	let console = Console::new();
	// The window listeners live as long as the document. Their cleanup is
	// registered on this owner, so it is kept for the same span: dropping it
	// would drop the closures and leave dead listeners attached to the page.
	let listeners = leptoskit::reactive::Owner::new_root(None);
	listeners.with(|| {
		leptoskit::web::window_event_listener("pagehide", move |_| {
			clear_passphrase();
			console.end(None);
		});
		leptoskit::web::window_event_listener("submit", move |event| {
			console.accept_submit(&event);
		});
		leptoskit::web::window_event_listener("click", move |event| {
			console.accept_click(&event);
		});
	});
	std::mem::forget(listeners);

	leptoskit::web::mount_html_to_body(move || console.page()).forget();
}

/// Whether the event's target is, or sits inside, the element with `id`.
fn hit(event: &web_sys::Event, id: &str) -> bool {
	use wasm_bindgen::JsCast as _;

	event
		.target()
		.and_then(|target| target.dyn_into::<web_sys::Element>().ok())
		.and_then(|element| element.closest(&format!("#{id}")).ok().flatten())
		.is_some()
}

/// The `#passphrase` field, which holds the passphrase until submit discards
/// it.
fn passphrase_field() -> Option<web_sys::HtmlInputElement> {
	use wasm_bindgen::JsCast as _;

	web_sys::window()?
		.document()?
		.get_element_by_id(PASSPHRASE_ID)?
		.dyn_into()
		.ok()
}

fn clear_passphrase() {
	if let Some(input) = passphrase_field() {
		input.set_value("");
	}
}

fn masthead() -> HtmlElement {
	html::header()
		.class("masthead")
		.child(
			html::div()
				.class("brand")
				.child(
					html::img()
						.attr("src", "/assets/splash.svg")
						.attr("alt", "")
						.attr("width", "48")
						.attr("height", "48"),
				)
				.child(html::span().text("Quant")),
		)
		.child(html::span().class("local").text("Local vault"))
}

fn access(phase: &Phase) -> HtmlNode {
	html::section()
		.class("access")
		.child(
			html::div()
				.class("intro")
				.child(html::h1().text("Open your vault."))
				.child(html::p().text(
					"Use your vault passphrase to see what Quant is recording on this machine.",
				)),
		)
		.child(sign_in(phase))
		.into()
}

fn sign_in(phase: &Phase) -> HtmlElement {
	let busy = !matches!(phase, Phase::SignedOut(_));
	let notice = match phase {
		Phase::SignedOut(notice) => *notice,
		_ => None,
	};
	let label = match phase {
		Phase::SigningIn => "Signing in…",
		Phase::SigningOut => "Signing out…",
		_ => "Sign in",
	};

	html::form()
		.id(SIGN_IN_ID)
		.class("sign-in")
		.attr("autocomplete", "off")
		.child(
			html::label()
				.attr("for", PASSPHRASE_ID)
				.text("Vault passphrase"),
		)
		.child(
			html::input()
				.id(PASSPHRASE_ID)
				.attr("type", "password")
				.attr("autocomplete", "off")
				.bool_attr("required", true)
				.bool_attr("disabled", busy),
		)
		.child(
			html::button()
				.class("primary")
				.attr("type", "submit")
				.bool_attr("disabled", busy)
				.text(label),
		)
		.child(
			html::p()
				.class("notice")
				.attr("role", "status")
				.text(notice.unwrap_or("")),
		)
}

fn dashboard(status: &StatusView) -> HtmlNode {
	let checking = matches!(status, StatusView::Loading);
	let details = match status {
		StatusView::Ready(snapshot) => status_details(snapshot),
		StatusView::Unavailable(notice) => status_message(notice),
		StatusView::Loading => status_message("Checking the vault…"),
	};

	html::section()
		.class("dashboard")
		.child(
			html::header()
				.class("toolbar")
				.child(html::h1().text("Vault status"))
				.child(
					html::div()
						.class("actions")
						.child(
							html::button()
								.id(REFRESH_ID)
								.bool_attr("disabled", checking)
								.text("Refresh status"),
						)
						.child(html::button().id(SIGN_OUT_ID).text("Sign out")),
				),
		)
		.child(details)
		.into()
}

fn status_message(message: &'static str) -> HtmlNode {
	html::p()
		.class("status-message")
		.attr("role", "status")
		.text(message)
		.into()
}

fn status_details(snapshot: &api::Snapshot) -> HtmlNode {
	let Status {
		capture,
		paused,
		pending_clients,
		active_grants,
		version,
		vault_id,
		..
	} = &snapshot.status;
	let capture_summary = match paused {
		Some(Paused::UntilResumed) => "Capture is paused.".to_owned(),
		Some(Paused::Until(until)) => format!("Capture is paused until {}.", local_time(*until)),
		None if capture.is_empty() => "The daemon reports no capture sources.".to_owned(),
		None => "Sources reported by the daemon.".to_owned(),
	};
	let sources = capture
		.iter()
		.map(|source| {
			let activity = if source.running { "Running" } else { "Stopped" };
			html::li()
				.child(
					html::div()
						.child(html::strong().text(source.source.clone()))
						.child(html::p().child_opt(source.detail.clone())),
				)
				.child(
					html::span()
						.class("source-count")
						.text(format!("{activity} · {} records", source.captured)),
				)
		})
		.collect::<Vec<_>>();

	html::div()
		.class("overview")
		.child(
			html::dl()
				.class("metrics")
				.child(stat("Active grants", *active_grants))
				.child(stat("Pending approvals", *pending_clients)),
		)
		.child(
			html::section()
				.class("sources")
				.child(html::h2().text("Capture"))
				.child(html::p().text(capture_summary))
				.child(html::ul().children(sources)),
		)
		.child(
			html::dl()
				.class("metadata")
				.child(
					html::div()
						.child(html::dt().text("Vault ID"))
						.child(html::dd().text(vault_id.clone())),
				)
				.child(
					html::div()
						.child(html::dt().text("Daemon version"))
						.child(html::dd().text(version.clone())),
				)
				.child(
					html::div().child(html::dt().text("Session expires")).child(
						html::dd().child(
							html::time()
								.attr("datetime", snapshot.expires_at.to_string())
								.text(local_time(snapshot.expires_at)),
						),
					),
				),
		)
		.into()
}

fn stat(label: &'static str, count: usize) -> HtmlElement {
	html::div()
		.child(html::dt().text(label))
		.child(html::dd().text(count.to_string()))
}

fn local_time(time: Timestamp) -> String {
	web_sys::js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(
		time.as_millisecond() as f64
	))
	.to_locale_string("default", &wasm_bindgen::JsValue::UNDEFINED)
	.into()
}
