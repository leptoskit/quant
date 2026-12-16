//! Quant's screens, as a leptoskit guest.
//!
//! On a Mac the guest is the desktop window ([`ui`]). It shows what the
//! app's native service reports and sends it commands. It never talks to
//! the daemon and never sees a key or a session token; the passphrase passes
//! through it once, on its way to the service.
//!
//! On a phone (the `phone` feature, which `android` and `ios` turn on) the
//! guest is the collector's screen ([`phone`]). It pairs the phone with the
//! owner's vault, asks for the permissions the system grants only in
//! person, and drives the plugins that record location, app usage, battery
//! and thermal state.

#[cfg(any(
	not(target_arch = "wasm32"),
	all(feature = "desktop", not(feature = "phone"))
))]
pub mod bridge;
#[cfg(any(not(target_arch = "wasm32"), feature = "phone"))]
pub mod phone;
#[cfg(any(not(target_arch = "wasm32"), feature = "native"))]
pub(crate) mod slot;
#[cfg(any(not(target_arch = "wasm32"), feature = "native"))]
pub mod theme;
#[cfg(any(
	not(target_arch = "wasm32"),
	all(feature = "desktop", not(feature = "phone"))
))]
pub mod ui;
#[cfg(any(not(target_arch = "wasm32"), feature = "watch"))]
pub mod watch;

#[cfg(all(target_arch = "wasm32", target_os = "unknown", feature = "csr"))]
mod web;

#[cfg(all(
	feature = "ui-preview",
	target_arch = "wasm32",
	feature = "desktop",
	not(feature = "phone")
))]
mod preview;

#[cfg(any(
	not(target_arch = "wasm32"),
	all(feature = "desktop", not(feature = "phone"))
))]
pub use ui::State;

/// Follow the service's snapshots for as long as the guest runs.
#[cfg(any(
	not(target_arch = "wasm32"),
	all(feature = "desktop", not(feature = "phone"))
))]
pub async fn follow(state: State) {
	let mut seen = 0;
	loop {
		match bridge::watch(seen).await {
			Ok(snapshot) => {
				seen = snapshot.version;
				state.apply_snapshot(snapshot);
			}
			Err(error) => {
				leptoskit::prelude::Set::set(&state.problem, Some(error));
				return;
			}
		}
	}
}

/// The native Wasm runtime's entry points.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[allow(unsafe_code, reason = "the runtime calls these exported C names")]
mod entry {
	#[cfg(any(feature = "phone", not(feature = "ui-preview")))]
	use std::sync::Arc;

	/// Mounts the screen and starts following the service.
	#[unsafe(no_mangle)]
	pub extern "C" fn leptoskit_main() {
		#[cfg(feature = "phone")]
		phone();
		#[cfg(not(feature = "phone"))]
		desktop();
	}

	/// The phone or watch screen and its collector.
	#[cfg(feature = "phone")]
	fn phone() {
		use std::sync::OnceLock;

		#[cfg(not(feature = "watch"))]
		use leptoskit::prelude::Set;

		use super::phone::State;
		use super::phone::collect;

		// The screen's actions need the state they act on, and the state is
		// built around the action handler, so the handler finds it here.
		let slot: Arc<OnceLock<State>> = Arc::new(OnceLock::new());
		let found = Arc::clone(&slot);
		let state = State::new(Arc::new(move |action| {
			if let Some(state) = found.get() {
				#[cfg(companion_ui)]
				if state.in_sample_vault() {
					return;
				}
				collect::act(state, action);
			}
		}));
		let _ = slot.set(state.clone());
		collect::start(&state);

		#[cfg(feature = "watch")]
		leptoskit::guest::mount(move || super::watch::WatchScreen(state.clone()));
		#[cfg(not(feature = "watch"))]
		{
			// The phone is always night, so system controls such as the
			// collecting switch draw dark.
			leptoskit::appearance::set(leptoskit::appearance::Appearance::Dark);
			state.splash.set(true);
			let splash = state.splash;
			leptoskit::guest::spawn(async move {
				// A missing timer must never leave the overlay up.
				let _ = leptoskit::guest::sleep(std::time::Duration::from_millis(2200)).await;
				splash.set(false);
			});
			leptoskit::guest::mount(move || super::phone::Screen(state.clone()));
		}
	}

	/// The desktop window.
	#[cfg(all(not(feature = "phone"), not(feature = "ui-preview")))]
	fn desktop() {
		use std::sync::atomic::AtomicU64;
		use std::sync::atomic::Ordering;

		use leptoskit::prelude::RwSignal;
		use leptoskit::prelude::Set;
		use quant_model::Command;

		use super::State;
		use super::bridge;
		use super::follow;
		use super::ui;

		let problem: RwSignal<Option<String>> = RwSignal::new(None);
		let phone: RwSignal<ui::PhonePanel> = RwSignal::new(ui::PhonePanel::Closed);
		let phone_generation = Arc::new(AtomicU64::new(0));
		let phone_gen = Arc::clone(&phone_generation);
		let calls = RwSignal::new(ui::CallPanel::default());
		let history: RwSignal<ui::HistoryPanel> = RwSignal::new(ui::HistoryPanel::default());
		let capture: RwSignal<ui::CapturePanel> = RwSignal::new(ui::CapturePanel::default());
		let send: ui::Send = Arc::new(move |command| {
			if matches!(
				command,
				Command::CaptureSettings | Command::ChangeCapture(_)
			) {
				leptoskit::guest::spawn(async move {
					let reply = bridge::send(&command).await;
					ui::finish_capture(capture, reply);
				});
				return;
			}
			if matches!(command, Command::Calls | Command::CallNotes { .. }) {
				let generation = ui::CallPanel::generation(calls);
				leptoskit::guest::spawn(async move {
					let reply = bridge::send(&command).await;
					ui::finish_calls(calls, generation, reply);
				});
				return;
			}
			if matches!(command, Command::History(_)) {
				leptoskit::guest::spawn(async move {
					let reply = bridge::send(&command).await;
					ui::finish_history(history, reply);
				});
				return;
			}
			if matches!(command, Command::Forget { .. } | Command::ForgetSpan(_)) {
				// Show what remains once the delete is done.
				leptoskit::guest::spawn(async move {
					let reply = bridge::send(&command).await;
					if !reply.ok {
						problem.set(reply.error);
					}
					let query = leptoskit::prelude::GetUntracked::get_untracked(&history).query;
					let reply = bridge::send(&Command::History(query)).await;
					ui::finish_history(history, reply);
				});
				return;
			}
			if matches!(command, Command::PhoneLink) {
				let generation = phone_gen.load(Ordering::SeqCst);
				let phone_gen = Arc::clone(&phone_gen);
				leptoskit::guest::spawn(async move {
					let reply = bridge::send(&Command::PhoneLink).await;
					ui::finish_phone_link(phone, &phone_gen, generation, reply);
				});
				return;
			}
			leptoskit::guest::spawn(async move {
				let reply = bridge::send(&command).await;
				if !reply.ok {
					problem.set(reply.error);
				}
			});
		});
		let mut state = State::new(send);
		state.problem = problem;
		state.phone = phone;
		state.calls = calls;
		state.history = history;
		state.capture = capture;
		state.set_phone_generation(phone_generation);
		leptoskit::guest::spawn(follow(state.clone()));
		#[cfg(feature = "macos")]
		leptoskit::guest::spawn(ui::touch_id::check(state.clone()));
		// The window is always night, so system controls draw dark too.
		leptoskit::appearance::set(leptoskit::appearance::Appearance::Dark);
		leptoskit::guest::mount(move || ui::Screen(state.clone()));
	}

	#[cfg(all(not(feature = "phone"), feature = "ui-preview"))]
	fn desktop() {
		let state = super::preview::state();
		leptoskit::appearance::set(leptoskit::appearance::Appearance::Dark);
		leptoskit::guest::mount(move || super::ui::Screen(state.clone()));
	}

	/// Forwards platform-neutral events to the tree's handlers.
	#[unsafe(no_mangle)]
	pub extern "C" fn leptoskit_event(node: i64, kind: i32, ptr: i32, len: i32) -> i32 {
		leptoskit::guest::dispatch(node, kind, ptr, len)
	}

	/// Settles the values application state bound, after a turn.
	#[unsafe(no_mangle)]
	pub extern "C" fn leptoskit_flush() {
		leptoskit::guest::flush();
	}

	/// Runs queued tasks, then settles what they wrote. The host calls this
	/// after a service reply.
	#[unsafe(no_mangle)]
	pub extern "C" fn leptoskit_poll() {
		leptoskit::guest::poll();
	}

	/// Allocates the native runtime's event payload buffer.
	#[unsafe(no_mangle)]
	pub extern "C" fn leptoskit_alloc(len: i32) -> i32 {
		leptoskit::guest::alloc(len)
	}

	/// Reports the native UI bridge ABI this guest implements.
	#[unsafe(no_mangle)]
	pub extern "C" fn leptoskit_abi_version() -> i32 {
		leptoskit::guest::ABI_VERSION.cast_signed()
	}
}
