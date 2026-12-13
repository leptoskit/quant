//! Lightweight reactive single-child region helpers shared across desktop,
//! phone, and watch screens.
//!
//! Using a type-erased `dyn Fn` boundary collapses dozens of monomorphized
//! `For<HugeTuple, HugeTuple, Clone::clone, …>` instantiations into a single
//! `For`/`Show` instance per helper and lets callers read signals by reference
//! (`Signal::with`) instead of cloning whole `Vec`s twice per render.

use leptoskit::native::reactive::For;
use leptoskit::native::reactive::Show;
use leptoskit::prelude::Element;
use leptoskit::prelude::RwSignal;
use leptoskit::prelude::Set;
use leptoskit::prelude::WithUntracked;

/// Renders one reactive child element, reusing the child node across updates.
#[allow(
	dead_code,
	reason = "used selectively across desktop/phone/watch targets"
)]
pub(crate) fn dyn_view(view: impl Fn() -> Element + Send + Sync + 'static) -> Element {
	dyn_view_boxed(Box::new(view))
}

#[allow(
	dead_code,
	reason = "used selectively across desktop/phone/watch targets"
)]
fn dyn_view_boxed(view: Box<dyn Fn() -> Element + Send + Sync>) -> Element {
	Show(|| true, view)
}

/// Renders zero or one reactive child element keyed by a lightweight `u64`.
///
/// Keeping the same `u64` key reuses the native node in place; changing the key
/// replaces the subtree cleanly (for example when switching screens or tabs).
#[allow(
	dead_code,
	reason = "used selectively across desktop/phone/watch targets"
)]
pub(crate) fn dyn_keyed(
	view: impl Fn() -> Option<(u64, Element)> + Send + Sync + 'static,
) -> Element {
	dyn_keyed_boxed(Box::new(view))
}

#[allow(
	dead_code,
	reason = "used selectively across desktop/phone/watch targets"
)]
fn dyn_keyed_boxed(view: Box<dyn Fn() -> Option<(u64, Element)> + Send + Sync>) -> Element {
	For(
		move || view().into_iter().collect::<Vec<_>>(),
		|(key, _)| *key,
		|(_, el)| el,
	)
}

/// Updates `signal` only when `next` differs from its current value.
///
/// In `LeptosKit` 0.5, any write to a signal notifies dependent `RegionSlot`s,
/// so guarding writes with equality prevents redundant UI rebuilds.
#[allow(
	dead_code,
	reason = "used selectively across desktop/phone/watch targets"
)]
pub(crate) fn set_if_changed<T: PartialEq + Send + Sync + 'static>(signal: RwSignal<T>, next: T) {
	if signal.with_untracked(|current| *current != next) {
		signal.set(next);
	}
}
