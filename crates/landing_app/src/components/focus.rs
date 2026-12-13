//! Keeps the keyboard where it was when a control is drawn again.

/// Puts focus back on the element with `id` once the page has settled.
///
/// A control whose accessible state changes (a menu button, a question) is
/// drawn again under its new state, and the browser drops focus with the old
/// node. Calling this from the press handler returns it to the new one, so a
/// keyboard visitor stays where they were.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub fn restore_focus(id: String) {
	use std::time::Duration;

	use wasm_bindgen::JsCast;

	leptoskit::web::browser::set_timeout(
		move || {
			let Some(document) = web_sys::window().and_then(|window| window.document()) else {
				return;
			};
			// A visitor may already have moved to another control. Restore
			// focus only when the old node lost it, never steal
			// their new focus.
			if document.active_element().is_some_and(|active| {
				active.tag_name() != "BODY" && active.tag_name() != "HTML" && active.id() != id
			}) {
				return;
			}
			if let Some(element) = document.get_element_by_id(&id)
				&& let Ok(element) = element.dyn_into::<web_sys::HtmlElement>()
			{
				let _ = element.focus();
			}
		},
		Duration::ZERO,
	);
}

/// On the server there is no focus to restore.
#[cfg(not(all(target_arch = "wasm32", feature = "web")))]
pub fn restore_focus(_id: String) {}
