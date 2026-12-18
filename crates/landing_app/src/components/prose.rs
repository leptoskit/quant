//! Body copy shared by every page.

use leptoskit::native::Role;
use leptoskit::prelude::*;

/// A paragraph in the page's body copy: a real paragraph element, on a
/// measure near sixty-five characters and sized inside the 17–19px band by
/// the stylesheet.
#[component]
pub fn Para(
	/// The paragraph's text.
	text: impl Into<String>,
) -> Element {
	View().role(Role::Paragraph).child(Text(text.into()))
}
