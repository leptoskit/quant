//! "How it works": capture, vault, and agents, as three numbered steps.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::RoughPen;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Sketch;
use leptoskit_skribble::WiredCircle;

use crate::components::Section;
use crate::theme;

/// One step of the flow: its number, name, and what happens.
struct Step {
	/// The step's number, drawn inside its circle.
	number: &'static str,
	/// The step's name.
	title: &'static str,
	/// What happens in this step.
	body: &'static str,
}

/// The three steps, in the order the data flows.
const STEPS: [Step; 3] = [
	Step {
		number: "1",
		title: "Capture",
		body: "whelmo gathers the streams you allow on your Mac: screen text, app activity, \
		       calls, and readings from devices you pair. Pause anytime or leave a source off.",
	},
	Step {
		number: "2",
		title: "Vault",
		body: "whelmo encrypts what it captures into one vault on your own devices. Search across \
		       hours, days or a single conversation, even offline.",
	},
	Step {
		number: "3",
		title: "Agents",
		body: "AI tools see nothing until you grant access. Choose the scopes, how far back they \
		       may look, and when the grant expires. whelmo logs every request, including \
		       refusals.",
	},
];

/// The how-it-works section: three steps in drawn circles, joined by
/// hand-drawn arrows that follow the data.
#[component]
pub fn HowItWorks() -> Element {
	Section::builder()
		.id("how-it-works")
		.number("01")
		.kicker("the shape of it")
		.heading("A day goes in. A searchable history comes out.")
		.seed(41)
		.children(
			Fragment::new().with(
				View()
					.id("steps")
					.role(Role::List)
					.child(step(0, 31))
					.child(step(1, 32))
					.child(step(2, 33)),
			),
		)
		.build()
}

/// One step: its number in a drawn circle, its name, and what happens.
fn step(index: usize, seed: i64) -> Element {
	let ink = theme::ink();
	let one = &STEPS[index];

	let item = View()
		.id(format!("step-{}", index + 1))
		.role(Role::ListItem)
		.child(
			View().id(format!("step-{}-mark", index + 1)).child(
				WiredCircle::builder()
					.seed(seed)
					.theme(ink.skribble)
					.children(Fragment::new().with(Text(one.number)))
					.build(),
			),
		)
		.child(Heading(3, one.title))
		.child(View().role(Role::Paragraph).child(Text(one.body)));

	if index + 1 < STEPS.len() {
		item.child(StepArrow(index + 1, seed + 3))
	} else {
		item
	}
}

/// The arrow between two steps: across on wide screens, down on narrow ones.
#[component]
fn StepArrow(index: usize, seed: i64) -> Element {
	let ink = theme::ink();

	View()
		.id(format!("step-arrow-{index}"))
		.aria_hidden(true)
		.child(
			View().id(format!("step-arrow-{index}-across")).child(
				Sketch::builder()
					.width(240.0)
					.height(40.0)
					.seed(seed)
					.pen(RoughPen::UNIFORM)
					.theme(ink.skribble)
					.stroke(ink.violet)
					.shapes(vec![
						Shape::curve([(4.0, 20.0), (74.0, 11.0), (158.0, 26.0), (235.0, 19.0)])
							.with_arrowhead(),
					])
					.build(),
			),
		)
		.child(
			View().id(format!("step-arrow-{index}-down")).child(
				Sketch::builder()
					.width(40.0)
					.height(120.0)
					.seed(seed + 50)
					.pen(RoughPen::UNIFORM)
					.theme(ink.skribble)
					.stroke(ink.violet)
					.shapes(vec![
						Shape::curve([(20.0, 4.0), (14.0, 42.0), (24.0, 78.0), (20.0, 115.0)])
							.with_arrowhead(),
					])
					.build(),
			),
		)
}
