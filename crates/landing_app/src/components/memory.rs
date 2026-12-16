//! "Memory you can correct": claims about you, ranked by authority, with
//! the correction you can make yourself on the page.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::ButtonVariant;
use leptoskit_skribble::FillStyle;
use leptoskit_skribble::HighlightKind;
use leptoskit_skribble::WiredBadge;
use leptoskit_skribble::WiredButton;
use leptoskit_skribble::WiredCard;
use leptoskit_skribble::WiredHighlight;
use leptoskit_skribble::WiredInput;

use crate::components::Para;
use crate::components::Section;
use crate::store::Store;
use crate::theme;

/// The proposal the section lets the visitor approve or correct: a claim an
/// agent made, held until the owner decides.
const HELD_CLAIM: &str = "Prefers tea when travelling";

/// The authority ladder, top first.
const LADDER: [(&str, &str); 4] = [
	("Owner", "what you state, and your corrections"),
	("Owner-authored", "what you write yourself"),
	("Observed", "what whelmo derives, grounded in your records"),
	("Inferred", "what an agent proposes, held until you approve"),
];

/// The memory section: a mock profile of claims with their authority, and
/// one held proposal the visitor can approve or correct for real.
#[component]
pub fn Memory() -> Element {
	Section::builder()
		.id("memory")
		.number("03")
		.kicker("what it believes about you")
		.heading("Memory you can correct.")
		.seed(61)
		.children(
			Fragment::new()
				.with(
					View()
						.id("memory-intro")
						.child(Para(
							"whelmo keeps a small profile of claims about you: preferences, \
							 routines, values, goals. Every claim links to the records behind it \
							 and carries an authority. Your correction outranks what you wrote, \
							 which outranks what whelmo observed, which outranks what an agent \
							 proposed.",
						))
						.child(Para(
							"Agents can learn who you are, but they can only propose. A proposal \
							 stays held, seen by no one but you, until you approve it. Nothing \
							 reaches another tool unless a grant you approved allows it.",
						)),
				)
				.with(View().id("memory-cards").child(Profile()).child(Ladder())),
		)
		.build()
}

/// A small badge naming a claim's authority.
fn authority(label: &'static str, seed: i64, solid: bool) -> Element {
	let ink = theme::ink();

	WiredBadge::builder()
		.seed(seed)
		.theme(ink.skribble)
		.fill_style(if solid {
			FillStyle::Solid
		} else {
			FillStyle::None
		})
		.children(Fragment::new().with(Text(label)))
		.build()
}

/// The mock profile: the owner's own word above an observed claim, and one
/// held proposal the visitor can approve or correct.
#[component]
fn Profile() -> Element {
	let ink = theme::ink();

	View()
		.id("profile")
		.role(Role::Group)
		.aria_label("An example profile of claims")
		.child(
			WiredCard::builder()
				.seed(62)
				.theme(ink.skribble)
				.children(
					Fragment::new()
						.with(
							View()
								.id("profile-head")
								.child(Heading(3, "Profile"))
								.child(Text("claims about you · an example").id("profile-sub")),
						)
						.with(
							View()
								.id("claim-owner")
								.role(Role::Group)
								.aria_label("Owner claim")
								.child(
									View()
										.id("claim-owner-badge")
										.child(authority("owner", 63, true)),
								)
								.child(
									Text("Espresso, but never after 16:00").id("claim-owner-text"),
								)
								.child(
									Text("your correction. It replaced an observed claim.")
										.id("claim-owner-why"),
								),
						)
						.with(
							View()
								.id("claim-observed")
								.role(Role::Group)
								.aria_label("Observed claim")
								.child(
									View()
										.id("claim-observed-badge")
										.child(authority("observed", 66, false)),
								)
								.child(
									Text("Focuses best between 9 and 12").id("claim-observed-text"),
								)
								.child(
									Text("grounded, word for word, in the records behind it")
										.id("claim-observed-why"),
								),
						)
						.with(HeldClaim()),
				)
				.build(),
		)
}

/// The held proposal, which the visitor can approve or correct on the page.
#[component]
fn HeldClaim() -> Element {
	let ink = theme::ink();
	let store = Store::current();
	let approve = store.clone();
	let correct = store.clone();
	let typing = store.clone();
	let approved = store.clone();
	let corrected = store.clone();
	let struck = store.clone();
	let retired = store.clone();
	let actions = store.clone();
	let say = store.clone();
	let owner_line = store.clone();

	let corrected_line = {
		let store = store.clone();
		Show(
			move || owner_line.claim_correction().is_some(),
			move || {
				let store = store.clone();
				View()
					.id("claim-fixed")
					.role(Role::Group)
					.aria_label("Your correction")
					.child(
						View()
							.id("claim-fixed-badge")
							.child(authority("owner", 70, true)),
					)
					.child(
						Text(move || store.claim_correction().unwrap_or_default())
							.id("claim-fixed-text"),
					)
			},
		)
	};
	let held_text = Show(
		move || struck.claim_correction().is_none(),
		move || Text(HELD_CLAIM).id("claim-held-text"),
	);
	let struck_text = Show(
		move || retired.claim_correction().is_some(),
		move || {
			View().id("claim-held-struck").child(
				WiredHighlight::builder()
					.kind(HighlightKind::Strikethrough)
					.seed(69)
					.theme(ink.skribble)
					.color(ink.coral)
					.children(Fragment::new().with(Text(HELD_CLAIM).id("claim-held-text-struck")))
					.build(),
			)
		},
	);
	let actions_view = Show(
		move || !actions.claim_approved() && actions.claim_correction().is_none(),
		move || {
			let approve = approve.clone();
			let correct = correct.clone();
			let typing = typing.clone();
			let draft = say.claim_draft_untracked();
			View()
				.id("claim-actions")
				.child(Text("try it: say what is actually true").id("claim-hint"))
				.child(
					View().id("claim-field").child(
						WiredInput::builder()
							.label("Your correction to the held claim")
							.value(draft)
							.placeholder("Prefers tea only on trains")
							.seed(71)
							.theme(ink.skribble)
							.on_change(move |text: &str| {
								// The field keeps its node and caret while
								// typing, so no timer needs to restore them.
								typing.set_claim_draft(text.to_owned());
							})
							.build(),
					),
				)
				.child(
					View()
						.id("claim-buttons")
						.child(
							WiredButton::builder()
								.label("Correct this")
								.seed(72)
								.theme(ink.skribble)
								.on_press(move || correct.correct_claim())
								.build(),
						)
						.child(
							WiredButton::builder()
								.label("Approve")
								.variant(ButtonVariant::Secondary)
								.seed(73)
								.theme(ink.skribble)
								.on_press(move || approve.approve_claim())
								.build(),
						),
				)
		},
	);

	View()
		.id("claim-held")
		.role(Role::Group)
		.aria_label("Held proposal")
		.child(
			View()
				.id("claim-held-badge")
				.child(authority("inferred", 68, false))
				.child(
					Text(move || {
						if approved.claim_approved() {
							"approved. It stays marked as inferred.".to_owned()
						} else if corrected.claim_correction().is_some() {
							"retired. Your word now outranks it.".to_owned()
						} else {
							"proposed by an agent, held for you".to_owned()
						}
					})
					.id("claim-held-state"),
				),
		)
		.child(corrected_line)
		.child(held_text)
		.child(struck_text)
		.child(actions_view)
}

/// The authority ladder, one rung at a time.
#[component]
fn Ladder() -> Element {
	let ink = theme::ink();

	let rungs = LADDER
		.iter()
		.enumerate()
		.map(|(index, (name, meaning))| {
			View()
				.id(format!("rung-{index}"))
				.role(Role::ListItem)
				.child(
					WiredHighlight::builder()
						.kind(HighlightKind::Underline)
						.seed(80 + i64::try_from(index).expect("small fixed list"))
						.theme(ink.skribble)
						.color(ink.violet)
						.children(Fragment::new().with(Text(*name)))
						.build(),
				)
				.child(Text(*meaning))
		})
		.collect::<Vec<_>>();

	View()
		.id("ladder")
		.role(Role::Group)
		.aria_label("The authority ladder")
		.child(Heading(3, "The authority ladder"))
		.child(View().id("ladder-rungs").role(Role::List).children(rungs))
		.child(Para(
			"Purging the records behind a claim takes the observed and inferred ones with it. \
			 Claims you made yourself are never deleted by a purge.",
		))
}
