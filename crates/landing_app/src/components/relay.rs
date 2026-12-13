//! "Reach it from anywhere, safely": the blind relay, drawn as a diagram.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::FillStyle;
use leptoskit_skribble::RoughPen;
use leptoskit_skribble::Shape;
use leptoskit_skribble::Sketch;
use leptoskit_skribble::WiredBox;

use crate::components::Para;
use crate::components::Section;
use crate::theme;

/// What the relay learns and what it never does, from `docs/hosting.md`.
const KNOWS: [&str; 3] = [
	"a rendezvous id, which is a hash of a key your vault derives",
	"the IP addresses that connect, and when",
	"how many bytes flow",
];

/// What stays out of its reach.
const NEVER: [&str; 4] = [
	"a request or a response",
	"a key",
	"a pairing code",
	"a way to alter traffic undetected: a changed TLS record fails",
];

/// The relay section: a phone, the relay, and your Mac, with the lock end to
/// end and the relay seeing only noise.
#[component]
pub fn Relay() -> Element {
	let knows = KNOWS
		.iter()
		.map(|line| View().role(Role::ListItem).child(Text(*line)))
		.collect::<Vec<_>>();
	let never = NEVER
		.iter()
		.map(|line| View().role(Role::ListItem).child(Text(*line)))
		.collect::<Vec<_>>();

	Section::builder()
		.id("relay")
		.number("04")
		.kicker("away from home")
		.heading("Reach it from anywhere, safely.")
		.seed(91)
		.children(
			Fragment::new()
				.with(View().id("relay-intro").child(Para(
					"Your vault stays on your Mac. Off your home network, a phone, a sensor \
					 bridge or an MCP server on another computer reaches it through a relay: your \
					 Mac keeps one outbound connection open, the relay joins the two ends and \
					 copies bytes. TLS runs end to end inside that pipe, from the client to your \
					 Mac, with the certificate pinned from the pairing link.",
				)))
				.with(Diagram())
				.with(
					View()
						.id("relay-facts")
						.child(
							View()
								.id("relay-knows")
								.role(Role::Group)
								.aria_label("What the relay knows")
								.child(Heading(3, "What the relay sees"))
								.child(View().role(Role::List).children(knows)),
						)
						.child(
							View()
								.id("relay-never")
								.role(Role::Group)
								.aria_label("What the relay never sees")
								.child(Heading(3, "What it never has"))
								.child(View().role(Role::List).children(never)),
						),
				)
				.with(View().id("relay-outro").child(Para(
					"A relay can drop or delay traffic. It cannot read the contents or change \
					 them without detection, and a fake daemon fails the pinned fingerprint. \
					 Because it never holds a key, anyone can run one. A hosted vault in an \
					 attested enclave is designed in the docs, but it is not offered.",
				))),
		)
		.build()
}

/// The diagram: three drawn nodes along a wire, with the end-to-end lock
/// spanning all of them.
#[component]
fn Diagram() -> Element {
	let ink = theme::ink();

	View()
		.id("relay-diagram")
		.role(Role::Figure)
		.aria_label(
			"A phone connects to a relay, and the relay connects to your Mac. An encrypted \
			 channel runs from the phone to the Mac, straight through the relay, which sees only \
			 noise.",
		)
		.child(
			View()
				.id("relay-nodes")
				.child(
					View()
						.id("node-phone")
						.child(
							View().aria_hidden(true).child(
								Sketch::builder()
									.width(64.0)
									.height(96.0)
									.seed(92)
									.pen(RoughPen::UNIFORM)
									.theme(ink.skribble)
									.shapes(vec![
										Shape::rounded_rectangle(6.0, 4.0, 52.0, 88.0, 10.0),
										Shape::line((24.0, 14.0), (40.0, 14.0)),
										Shape::circle(32.0, 80.0, 6.0),
									])
									.build(),
							),
						)
						.child(Text("your phone")),
				)
				.child(Wire(1, 93))
				.child(
					View()
						.id("node-relay")
						.child(
							WiredBox::builder()
								.seed(94)
								.theme(ink.skribble)
								.children(
									Fragment::new()
										.with(
											View().aria_hidden(true).child(
												Sketch::builder()
													.width(96.0)
													.height(34.0)
													.seed(95)
													.pen(RoughPen::UNIFORM)
													.theme(ink.skribble)
													.stroke(ink.coral)
													.shapes(vec![Shape::curve([
														(4.0, 18.0),
														(12.0, 6.0),
														(20.0, 28.0),
														(28.0, 8.0),
														(36.0, 26.0),
														(44.0, 10.0),
														(52.0, 28.0),
														(60.0, 6.0),
														(68.0, 24.0),
														(76.0, 10.0),
														(84.0, 22.0),
														(92.0, 16.0),
													])])
													.build(),
											),
										)
										.with(Text("the relay")),
								)
								.build(),
						)
						.child(Text("sees only noise").id("node-relay-note")),
				)
				.child(Wire(2, 96))
				.child(
					View()
						.id("node-mac")
						.child(
							View().aria_hidden(true).child(
								Sketch::builder()
									.width(104.0)
									.height(84.0)
									.seed(97)
									.pen(RoughPen::UNIFORM)
									.theme(ink.skribble)
									.shapes(vec![
										Shape::rounded_rectangle(10.0, 6.0, 84.0, 54.0, 6.0),
										Shape::line((2.0, 70.0), (102.0, 70.0)),
										Shape::line((2.0, 70.0), (12.0, 62.0)),
										Shape::line((102.0, 70.0), (92.0, 62.0)),
									])
									.build(),
							),
						)
						.child(Text("your Mac, with the vault")),
				),
		)
		.child(
			View()
				.id("relay-tunnel")
				.aria_hidden(true)
				.child(View().id("relay-tunnel-line"))
				.child(
					View()
						.id("relay-tunnel-lock")
						.child(
							Sketch::builder()
								.width(40.0)
								.height(46.0)
								.seed(98)
								.pen(RoughPen::UNIFORM)
								.theme(ink.skribble)
								.stroke(ink.violet)
								.fill(ink.violet)
								.fill_style(FillStyle::Solid)
								.shapes(vec![Shape::rounded_rectangle(6.0, 20.0, 28.0, 22.0, 4.0)])
								.build(),
						)
						.child(
							Sketch::builder()
								.class("absolute left-0 top-0")
								.width(40.0)
								.height(46.0)
								.seed(99)
								.pen(RoughPen::UNIFORM)
								.theme(ink.skribble)
								.stroke(ink.violet)
								.shapes(vec![Shape::curve([
									(12.0, 22.0),
									(11.0, 12.0),
									(20.0, 5.0),
									(29.0, 12.0),
									(28.0, 22.0),
								])])
								.build(),
						),
				)
				.child(Text("end-to-end TLS, from the phone to your Mac").id("relay-tunnel-label")),
		)
}

/// A two-headed arrow between nodes: across on wide screens, down on narrow
/// ones.
#[component]
fn Wire(index: usize, seed: i64) -> Element {
	let ink = theme::ink();

	View()
		.id(format!("wire-{index}"))
		.aria_hidden(true)
		.child(
			View().id(format!("wire-{index}-across")).child(
				Sketch::builder()
					.width(84.0)
					.height(36.0)
					.seed(seed)
					.pen(RoughPen::UNIFORM)
					.theme(ink.skribble)
					.shapes(vec![
						Shape::curve([(6.0, 10.0), (30.0, 6.0), (54.0, 12.0), (78.0, 9.0)])
							.with_arrowhead(),
						Shape::curve([(78.0, 28.0), (54.0, 31.0), (30.0, 25.0), (6.0, 28.0)])
							.with_arrowhead(),
					])
					.build(),
			),
		)
		.child(
			View().id(format!("wire-{index}-down")).child(
				Sketch::builder()
					.width(40.0)
					.height(60.0)
					.seed(seed + 40)
					.pen(RoughPen::UNIFORM)
					.theme(ink.skribble)
					.shapes(vec![
						Shape::curve([(10.0, 6.0), (13.0, 20.0), (8.0, 36.0), (11.0, 54.0)])
							.with_arrowhead(),
						Shape::curve([(29.0, 54.0), (32.0, 38.0), (27.0, 22.0), (30.0, 6.0)])
							.with_arrowhead(),
					])
					.build(),
			),
		)
}
