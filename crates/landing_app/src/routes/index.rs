//! `/`: the landing page.

use leptoskit::prelude::*;
use leptoskit_router::Route;

use crate::components::Agents;
use crate::components::Capture;
use crate::components::Hero;
use crate::components::MACOS_RELEASE_AVAILABLE;
use crate::components::Payoff;
use crate::components::Start;
use crate::components::Vault;

/// Names the route `Home`.
#[derive(Route, Clone, Debug, PartialEq)]
pub struct Home;

/// The landing page: one journey along one line, from the headline and the
/// film through a day, into the vault, past the switches to an agent, to a
/// better day and the way to start. The hydrator draws the line as the page
/// scrolls; every scene is complete without it.
#[component]
pub fn Page() -> Element {
	View()
		.id("home")
		.child(Hero(MACOS_RELEASE_AVAILABLE))
		.child(Capture())
		.child(Vault())
		.child(Agents())
		.child(Payoff())
		.child(Start(MACOS_RELEASE_AVAILABLE))
}
