//! The first frame matches the system launch image. The sun then rises a
//! little above the wave and settles as the wordmark appears.

use leptoskit::native::Transform;
use leptoskit::native::animation::Keyframe;
use leptoskit::native::animation::Keyframes;
use leptoskit::native::animation::Presence;
use leptoskit::native::animation::Spring;
use leptoskit::prelude::Element;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;

use crate::theme;

/// The full-screen splash, over the screen until
/// [`crate::phone::State::splash`] clears.
pub fn splash() -> Element {
	View()
		.class("absolute inset-0 items-center justify-center bg-[#0E0C24]")
		.test_id("splash")
		.exiting(Presence::fade().scale(1.04).duration(360.0))
		.child(
			View()
				.class("relative w-[100px] h-[100px]")
				.aria_hidden(true)
				.child(theme::mark_wave())
				.child(theme::mark_sun().keyframes(sunrise())),
		)
		.child(
			View()
				.class("absolute bottom-0 left-0 right-0 items-center gap-3 pb-safe-offset-12")
				.child(
					theme::wordmark("w-[150px] h-[53px]").entering(
						Presence::fade()
							.slide_by(0.0, 14.0)
							.spring(Spring::GENTLE)
							.delay(450.0),
					),
				)
				.child(
					Text("Your life, measured. Yours alone.")
						.class(theme::MUTED)
						.entering(
							Presence::fade()
								.slide_by(0.0, 14.0)
								.spring(Spring::GENTLE)
								.delay(600.0),
						),
				),
		)
}

/// Lift the sun by half its radius, keeping it inside the launch frame.
fn sunrise() -> Keyframes {
	Keyframes::new(
		900.0,
		[
			Keyframe::at(0.0).transform(Transform::IDENTITY),
			Keyframe::at(0.45).transform(Transform::translate(0.0, -6.0)),
			Keyframe::at(1.0).transform(Transform::IDENTITY),
		],
	)
	.delay(150.0)
}
