//! The permission model, made visible: a mock grant beside a mock audit log.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::FillStyle;
use leptoskit_skribble::HighlightKind;
use leptoskit_skribble::WiredBadge;
use leptoskit_skribble::WiredCard;
use leptoskit_skribble::WiredHighlight;

use crate::components::Para;
use crate::components::Section;
use crate::theme;

/// The scopes the mock grant allows, and what each one really permits.
const SCOPES: [(&str, &str); 3] = [
	(
		"health:summary",
		"average heart rate per hour, never a raw sample",
	),
	(
		"apps:summary",
		"how long each app had focus, never a window title",
	),
	(
		"memory.profile:summary",
		"your own words about you, nothing inferred",
	),
];

/// The sensitivity classes the mock grant denies outright.
const DENIED: [&str; 4] = ["location", "intimate", "others", "financial"];

/// One line of the mock audit log.
struct Entry {
	/// When it happened.
	time: &'static str,
	/// Who did what.
	action: &'static str,
	/// What came back.
	result: &'static str,
	/// The entry's hash, which covers the one before it.
	hash: &'static str,
	/// Whether the request was refused.
	refused: bool,
}

/// A plausible afternoon in the audit log. Every line illustrates the shape
/// the log records (who acted, what they asked for, how much was served),
/// never the data itself.
const ENTRIES: [Entry; 4] = [
	Entry {
		time: "14:02",
		action: "claude  read apps.focus",
		result: "24 buckets",
		hash: "4be1",
		refused: false,
	},
	Entry {
		time: "14:03",
		action: "claude  search “focus”",
		result: "12 records",
		hash: "e3a7",
		refused: false,
	},
	Entry {
		time: "14:05",
		action: "claude  read location.fix",
		result: "refused",
		hash: "91cc",
		refused: true,
	},
	Entry {
		time: "14:06",
		action: "you  approved a grant",
		result: "passphrase",
		hash: "08f2",
		refused: false,
	},
];

/// The section that shows the permission model at a glance: a grant card
/// beside the audit log it writes to.
#[component]
pub fn Agents() -> Element {
	Section::builder()
		.id("permissions")
		.number("02")
		.kicker("the permission model")
		.heading("What your AI may know about you, and what it may not.")
		.seed(51)
		.children(
			Fragment::new()
				.with(
					View()
						.id("permissions-intro")
						.child(Para(
							"whelmo gives every AI tool the same starting point: one tool that \
							 explains how to ask you for access. What it gets back is an explicit \
							 grant with named scopes, a lookback window, rate limits, and \
							 redaction. Every request and refusal lands in a log you can read.",
						))
						.child(Para(
							"A grant can deny whole sensitivity classes too. Denied data is \
							 treated exactly like data that is out of scope. Approving a grant, \
							 purging data, and reading the full audit log need your passphrase or \
							 Touch ID, so an agent with a shell on your machine cannot approve \
							 itself.",
						)),
				)
				.with(
					View()
						.id("permissions-cards")
						.child(GrantCard())
						.child(AuditLog()),
				),
		)
		.build()
}

/// The mock grant: the scopes an agent may read, the classes denied to it,
/// and the bounds it works within.
#[component]
fn GrantCard() -> Element {
	let ink = theme::ink();

	let scopes = SCOPES
		.iter()
		.enumerate()
		.map(|(index, (scope, meaning))| {
			View()
				.id(format!("scope-{index}"))
				.role(Role::ListItem)
				.child(Text(*scope))
				.child(Text(*meaning))
		})
		.collect::<Vec<_>>();
	let denied = DENIED
		.iter()
		.enumerate()
		.map(|(index, class)| {
			View()
				.id(format!("denied-{index}"))
				.role(Role::ListItem)
				.child(
					WiredHighlight::builder()
						.kind(HighlightKind::Strikethrough)
						.seed(54 + i64::try_from(index).expect("small fixed list"))
						.theme(ink.skribble)
						.color(ink.coral)
						.children(Fragment::new().with(Text(*class)))
						.build(),
				)
		})
		.collect::<Vec<_>>();

	View()
		.id("grant")
		.role(Role::Group)
		.aria_label("An example grant")
		.child(
			WiredCard::builder()
				.seed(52)
				.theme(ink.skribble)
				.children(
					Fragment::new()
						.with(
							View().id("grant-head").child(Heading(3, "Grant")).child(
								Text("for your coding agent · an example").id("grant-agent"),
							),
						)
						.with(
							View()
								.id("grant-scopes")
								.role(Role::List)
								.aria_label("Allowed scopes")
								.children(scopes),
						)
						.with(
							View()
								.id("grant-denied")
								.child(Text("denied outright").id("grant-denied-label"))
								.child(
									View()
										.id("grant-denied-classes")
										.role(Role::List)
										.aria_label("Denied classes")
										.children(denied),
								),
						)
						.with(
							View()
								.id("grant-bounds")
								.child(Text("lookback 30 days"))
								.child(Text("12 requests a minute"))
								.child(Text("expires in 7 days")),
						)
						.with(
							View().id("grant-seal").aria_hidden(true).child(
								WiredBadge::builder()
									.seed(53)
									.theme(ink.skribble)
									.fill_style(FillStyle::None)
									.children(Fragment::new().with(Text("approved by you")))
									.build(),
							),
						),
				)
				.build(),
		)
}

/// The mock audit log: who acted, what they asked for, how much was served,
/// and the hash chain checked by the audit command.
#[component]
fn AuditLog() -> Element {
	let ink = theme::ink();

	let entries = ENTRIES
		.iter()
		.enumerate()
		.map(|(index, entry)| {
			let result = Text(entry.result)
				.id(format!("audit-{index}-result"))
				.aria_label(if entry.refused {
					"refused"
				} else {
					entry.result
				});
			View()
				.id(format!("audit-{index}"))
				.role(Role::ListItem)
				.child(Text(entry.time))
				.child(Text(entry.action))
				.child(result)
				.child(Text(format!("#{}", entry.hash)).aria_hidden(true))
		})
		.collect::<Vec<_>>();

	View()
		.id("audit")
		.role(Role::Group)
		.aria_label("An example audit log")
		.child(
			WiredCard::builder()
				.seed(57)
				.theme(ink.skribble)
				.children(
					Fragment::new()
						.with(
							View()
								.id("audit-head")
								.child(Heading(3, "Audit log"))
								.child(Text("hash-chained · an example").id("audit-sub")),
						)
						.with(
							View()
								.id("audit-entries")
								.role(Role::List)
								.aria_label("Entries")
								.children(entries),
						)
						.with(
							View()
								.id("audit-note")
								.child(
									WiredBadge::builder()
										.seed(59)
										.theme(ink.skribble)
										.children(Fragment::new().with(Text("chain verifies")))
										.build(),
								)
								.child(Text(
									"Each entry carries the hash of the one before it. quant \
									 audit checks that those links match.",
								)),
						),
				)
				.build(),
		)
}
