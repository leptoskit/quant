//! The owner console, mounted only by the browser build.

use std::sync::Arc;

use jiff::Timestamp;
use leptos::either::Either;
use leptos::ev;
use leptos::html;
use leptos::leptos_dom::helpers;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::prelude::wasm_bindgen;
use zeroize::Zeroizing;

mod api;

use api::Paused;
use api::Status;

const EXPIRED: &str = "Your session ended. Enter your vault passphrase to sign in again.";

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
	expiry: StoredValue<Option<helpers::TimeoutHandle>>,
}

impl Console {
	fn new() -> Self {
		Self {
			phase: RwSignal::new(Phase::SignedOut(None)),
			generation: StoredValue::new(0),
			expiry: StoredValue::new(None),
		}
	}

	// Discard any result still in flight when the document leaves or a
	// session ends. A history restoration starts at the sign-in screen.
	fn end(self, notice: Option<&'static str>) {
		self.generation.update_value(|generation| *generation += 1);
		self.clear_expiry();
		self.phase.set(Phase::SignedOut(notice));
	}

	fn clear_expiry(self) {
		self.expiry.update_value(|expiry| {
			if let Some(timer) = expiry.take() {
				timer.clear();
			}
		});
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

				self.clear_expiry();
				let timer =
					helpers::set_timeout(move || self.end(Some(EXPIRED)), remaining.unsigned_abs());
				let Ok(timer) = timer else {
					self.end(Some(
						"The browser could not track this session. Sign in again.",
					));
					return;
				};
				self.expiry.set_value(Some(timer));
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
}

/// Mount the owner console when the browser loads the Wasm module.
#[wasm_bindgen(start)]
pub fn start() {
	leptos::mount::mount_to_body(|| {
		let console = Console::new();
		let input = NodeRef::<html::Input>::new();
		let pagehide = helpers::window_event_listener_untyped("pagehide", move |_| {
			if let Some(input) = input.get_untracked() {
				input.set_value("");
			}
			console.end(None);
		});
		on_cleanup(move || pagehide.remove());

		let signed_in = Memo::new(move |_| {
			console
				.phase
				.with(|phase| matches!(phase, Phase::Owner(..)))
		});

		html::main().class("console").child((
			html::header().class("masthead").child((
				html::div().class("brand").child((
					html::img()
						.src("/assets/splash.svg")
						.alt("")
						.width("48")
						.height("48"),
					html::span().child("Quant"),
				)),
				html::span().class("local").child("Local vault"),
			)),
			move || {
				if signed_in.get() {
					Either::Left(dashboard(console))
				} else {
					Either::Right(sign_in(console, input))
				}
			},
		))
	});
}

fn sign_in(console: Console, input: NodeRef<html::Input>) -> impl IntoView {
	let busy = move || {
		!console
			.phase
			.with(|phase| matches!(phase, Phase::SignedOut(_)))
	};

	html::section().class("access").child((
		html::div().class("intro").child((
			html::h1().child("Open your vault."),
			html::p()
				.child("Use your vault passphrase to see what Quant is recording on this machine."),
		)),
		html::form()
			.class("sign-in")
			.autocomplete("off")
			.on(ev::submit, move |event| {
				event.prevent_default();
				if let Some(input) = input.get_untracked() {
					let passphrase = Zeroizing::new(input.value());
					input.set_value("");
					console.sign_in(passphrase);
				}
			})
			.child((
				html::label().r#for("passphrase").child("Vault passphrase"),
				html::input()
					.node_ref(input)
					.id("passphrase")
					.r#type("password")
					.autocomplete("off")
					.required(true)
					.disabled(busy),
				html::button()
					.class("primary")
					.r#type("submit")
					.disabled(busy)
					.child(move || {
						console.phase.with(|phase| {
							match phase {
								Phase::SigningIn => "Signing in…",
								Phase::SigningOut => "Signing out…",
								_ => "Sign in",
							}
						})
					}),
				html::p().class("notice").role("status").child(move || {
					console.phase.with(|phase| {
						match phase {
							Phase::SignedOut(notice) => *notice,
							_ => None,
						}
					})
				}),
			)),
	))
}

fn dashboard(console: Console) -> impl IntoView {
	html::section().class("dashboard").child((
		html::header().class("toolbar").child((
			html::h1().child("Vault status"),
			html::div().class("actions").child((
				html::button()
					.disabled(move || {
						console
							.phase
							.with(|phase| matches!(phase, Phase::Owner(_, StatusView::Loading)))
					})
					.on(ev::click, move |_| console.refresh())
					.child("Refresh status"),
				html::button()
					.on(ev::click, move |_| console.sign_out())
					.child("Sign out"),
			)),
		)),
		move || {
			console.phase.with(|phase| {
				match phase {
					Phase::Owner(_, StatusView::Ready(snapshot)) => {
						Either::Left(status_details(snapshot))
					}
					Phase::Owner(_, StatusView::Unavailable(notice)) => {
						Either::Right(status_message(notice))
					}
					_ => Either::Right(status_message("Checking the vault…")),
				}
			})
		},
	))
}

fn status_message(message: &'static str) -> impl IntoView {
	html::p()
		.class("status-message")
		.role("status")
		.child(message)
}

fn status_details(snapshot: &api::Snapshot) -> impl IntoView + use<> {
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
			html::li().child((
				html::div().child((
					html::strong().child(source.source.clone()),
					html::p().child(source.detail.clone()),
				)),
				html::span()
					.class("source-count")
					.child(format!("{activity} · {} records", source.captured)),
			))
		})
		.collect::<Vec<_>>();

	html::div().class("overview").child((
		html::dl().class("metrics").child((
			stat("Active grants", *active_grants),
			stat("Pending approvals", *pending_clients),
		)),
		html::section().class("sources").child((
			html::h2().child("Capture"),
			html::p().child(capture_summary),
			html::ul().child(sources),
		)),
		html::dl().class("metadata").child((
			html::div().child((
				html::dt().child("Vault ID"),
				html::dd().child(vault_id.clone()),
			)),
			html::div().child((
				html::dt().child("Daemon version"),
				html::dd().child(version.clone()),
			)),
			html::div().child((
				html::dt().child("Session expires"),
				html::dd().child(
					html::time()
						.datetime(snapshot.expires_at.to_string())
						.child(local_time(snapshot.expires_at)),
				),
			)),
		)),
	))
}

fn stat(label: &'static str, count: usize) -> impl IntoView {
	html::div().child((html::dt().child(label), html::dd().child(count.to_string())))
}

fn local_time(time: Timestamp) -> String {
	web_sys::js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(
		time.as_millisecond() as f64
	))
	.to_locale_string("default", &wasm_bindgen::JsValue::UNDEFINED)
	.into()
}
