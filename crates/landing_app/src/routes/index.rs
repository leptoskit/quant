//! `/`: the landing page.

use leptoskit::prelude::*;
use leptoskit_router::Route;

use crate::components::Agents;
use crate::components::Closing;
use crate::components::Faq;
use crate::components::Hero;
use crate::components::HowItWorks;
use crate::components::MACOS_RELEASE_AVAILABLE;
use crate::components::Memory;
use crate::components::Platforms;
use crate::components::Relay;

/// Names the route `Home`.
#[derive(Route, Clone, Debug, PartialEq)]
pub struct Home;

/// The landing page: the hero, then each section in the notebook's order.
#[component]
pub fn Page() -> Element {
	View()
		.id("home")
		.child(Hero(MACOS_RELEASE_AVAILABLE))
		.child(HowItWorks())
		.child(Agents())
		.child(Memory())
		.child(Relay())
		.child(Platforms())
		.child(Faq())
		.child(Closing(MACOS_RELEASE_AVAILABLE))
}
