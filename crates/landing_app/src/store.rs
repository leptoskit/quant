//! The landing page's state, in a Leptoskit store.
//!
//! [`Store::current`] hands any screen a cheap clone of the same handle.
//! Each field has its own signal. The app also reads the appearance so the
//! hand-drawn ink is rebuilt when the palette changes. The home page's
//! question picker and agent switches keep their state in their own native
//! inputs, so they need nothing here.

use leptoskit::prelude::Update;
use leptoskit::prelude::With;
use leptoskit::store::ArcField;
use leptoskit::store::ArcStore;

/// Which palette the page wears.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum Appearance {
	/// Follow the system preference: warm paper or chalk on charcoal, live.
	#[default]
	System,
	/// Warm paper and dark ink, whatever the system says.
	Light,
	/// Chalk on charcoal, whatever the system says.
	Dark,
}

/// How many answers the FAQ section holds; [`State::faq_open`] tracks one
/// flag per answer.
pub const FAQ_COUNT: usize = 5;

/// Everything the screens show beyond their static copy.
#[derive(Clone, Debug, PartialEq, leptoskit::store::Store)]
#[store(crate = "leptoskit::store")]
pub struct State {
	/// The palette the page wears.
	pub appearance: Appearance,
	/// Whether the small-screen navigation menu is unfolded.
	pub nav_open: bool,
	/// Which FAQ answers are unfolded, one flag per answer.
	pub faq_open: Vec<bool>,
}

impl Default for State {
	fn default() -> Self {
		Self {
			appearance: Appearance::default(),
			nav_open: false,
			faq_open: vec![false; FAQ_COUNT],
		}
	}
}

/// A handle on the state. It is cheap to clone, and every clone is the same
/// state.
#[derive(Clone, Default)]
pub struct Store {
	state: ArcStore<State>,
}

impl Store {
	/// The app's store.
	#[must_use]
	pub fn current() -> Self {
		leptoskit::reactive::use_context::<Self>()
			.expect("the landing App provides a store for this render")
	}

	/// The palette the page wears.
	pub fn appearance(&self) -> ArcField<Appearance> {
		self.state.clone().appearance().into()
	}

	/// Whether the small-screen navigation menu is unfolded.
	pub fn nav_open(&self) -> ArcField<bool> {
		self.state.clone().nav_open().into()
	}

	/// Whether the FAQ answer at `index` is unfolded.
	#[must_use]
	pub fn faq(&self, index: usize) -> bool {
		self.state
			.clone()
			.faq_open()
			.with(|open| open.get(index).copied().unwrap_or(false))
	}

	/// Moves to the next palette: system, light, dark, system.
	pub fn cycle_appearance(&self) {
		self.appearance().update(|appearance| {
			*appearance = match *appearance {
				Appearance::System => Appearance::Light,
				Appearance::Light => Appearance::Dark,
				Appearance::Dark => Appearance::System,
			};
		});
	}

	/// Folds or unfolds the small-screen navigation menu.
	pub fn toggle_nav(&self) {
		self.nav_open().update(|open| *open = !*open);
	}

	/// Folds or unfolds the FAQ answer at `index`.
	pub fn toggle_faq(&self, index: usize) {
		self.state.clone().faq_open().update(|open| {
			if let Some(flag) = open.get_mut(index) {
				*flag = !*flag;
			}
		});
	}
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	use leptoskit::reactive::Get;
	use leptoskit::reactive::Owner;

	use super::*;

	#[test]
	fn appearance_changes_rerun_a_render_effect() {
		let store = Store::default();
		let runs = Arc::new(AtomicUsize::new(0));
		let watched = store.clone();
		let counter = Arc::clone(&runs);
		Owner::new().with(|| {
			leptoskit::reactive::RenderEffect::new(move |_previous: Option<()>| {
				let _ = watched.appearance().get();
				counter.fetch_add(1, Ordering::SeqCst);
			});
			assert_eq!(runs.load(Ordering::SeqCst), 1);
			store.cycle_appearance();
			assert_eq!(runs.load(Ordering::SeqCst), 2);
			store.toggle_faq(0);
		});
	}

	#[test]
	fn server_render_owners_do_not_share_visitor_state() {
		let first = Owner::new();
		let second = Owner::new();
		first.with(|| {
			leptoskit::reactive::provide_context(Store::default());
			Store::current().toggle_faq(0);
			Store::current().toggle_nav();
		});
		second.with(|| {
			leptoskit::reactive::provide_context(Store::default());
			assert!(!Store::current().faq(0));
			assert!(!Store::current().nav_open().get());
		});
		first.with(|| {
			assert!(Store::current().faq(0));
		});
	}
}
