//! `/support`: where to get help, what the phone app needs, and the
//! questions people ask.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_router::Route;
use leptoskit_skribble::HighlightKind;
use leptoskit_skribble::WiredDivider;
use leptoskit_skribble::WiredHighlight;

use crate::components::Faq;
use crate::components::Para;
use crate::theme;

/// Names the route `Support`.
#[derive(Route, Clone, Debug, PartialEq)]
pub struct Support;

/// The public issue tracker for questions and bug reports.
const ISSUES: &str = "https://github.com/leptoskit/whelmo/issues";

/// The phone guide in the repository.
const PHONE_GUIDE: &str = "https://github.com/leptoskit/whelmo/blob/main/docs/phone.md";

/// The topics of the page: a heading and its paragraphs, each a plain
/// statement of what the docs say.
const TOPICS: [(&str, &[&str]); 4] = [
	(
		"Where to ask",
		&[
			"Help happens in the public GitHub issue tracker. Search existing issues first, then \
			 open an issue with your platform, version or commit, and the smallest steps that \
			 reproduce the problem.",
			"Opening an issue is the public way to ask for help with the code, the docs, or the \
			 phone app. Do not post vault passphrases, pairing links or codes, invite codes, \
			 signing keys, or private readings; redact logs and screenshots before sharing.",
		],
	),
	(
		"Pairing a phone",
		&[
			"The phone app is a companion collector for a whelmo vault on your own computer, not \
			 a standalone app. Start the vault listener or configure a relay, then create a \
			 quant:// link with quant link or Connect a phone in desktop whelmo. Open or paste \
			 the link on the phone, review the destination, tap Connect, then approve the \
			 matching code on the computer. Away from the local network, configure a relay first.",
			"Opening a link only shows the Connect card; it does not pair the phone or replace a \
			 paired vault until you tap Connect and approve the code. The app does not scan QR \
			 codes and asks for no camera permission; use the phone's camera or another reader to \
			 open the link. By default the phone pairs with write scopes only and cannot read \
			 vault data.",
		],
	),
	(
		"Privacy and deleting data",
		&[
			"The phone records only the sources you permit, queuing them in an encrypted local \
			 store, then sends them to your vault when it can reach it. Readings wait on the \
			 phone while offline, and Vault summaries, questions and agent replies are kept in \
			 memory only. The privacy page explains the wider model, including the optional relay \
			 and where it stops.",
			"Uninstalling removes the app's local data. Readings already delivered remain in your \
			 vault until you delete them there. Revoking the phone's grant on the computer stops \
			 the vault accepting the phone, but it does not delete readings already delivered.",
		],
	),
	(
		"Troubleshooting",
		&[
			"If readings do not arrive, check the Delivery card on the phone, confirm the phone \
			 can reach the vault or configured relay, and confirm the phone's grant is still \
			 approved. Each source asks for its permission separately; check the app's permission \
			 list and your phone's settings if a source stays off.",
			"Collection stops when the app is swiped away or the phone restarts until whelmo is \
			 opened again. Turning off Collect stops capture and discards incoming readings. To \
			 stop the vault accepting the phone, revoke its grant on the computer.",
		],
	),
];

/// The support page.
#[component]
pub fn Page(navigation: &crate::routes::Navigation) -> Element {
	let ink = theme::ink();

	let topics = TOPICS
		.iter()
		.enumerate()
		.map(|(index, (heading, paragraphs))| {
			let body = paragraphs
				.iter()
				.map(|text| Para(*text))
				.collect::<Vec<_>>();
			View()
				.id(format!("support-topic-{index}"))
				.role(Role::Region)
				.aria_label(*heading)
				.child(
					View().aria_hidden(true).child(
						WiredDivider::builder()
							.seed(270 + i64::try_from(index).expect("small fixed list"))
							.theme(ink.skribble)
							.build(),
					),
				)
				.child(Heading(2, *heading))
				.child(
					View()
						.id(format!("support-topic-{index}-body"))
						.children(body),
				)
		})
		.collect::<Vec<_>>();

	View()
		.id("support")
		.role(Role::Region)
		.aria_label("Support")
		.child(
			View()
				.id("support-head")
				.child(Text("how to get help").id("support-note").aria_hidden(true))
				.child(
					Heading::builder()
						.aria_level(1)
						.id("support-title")
						.child(Text("Support, in "))
						.child(
							WiredHighlight::builder()
								.kind(HighlightKind::Marker)
								.seed(9)
								.theme(ink.skribble)
								.children(Fragment::new().with(Text("plain language.")))
								.build(),
						),
				)
				.child(View().id("support-lede").role(Role::Paragraph).child(Text(
					"whelmo is early, open-source software, and the phone apps are development \
					 builds. Help is public, and support never needs your vault passphrase, \
					 pairing link, or private readings.",
				))),
		)
		.child(View().id("support-topics").children(topics))
		.child(
			View()
				.id("support-questions")
				.role(Role::Region)
				.aria_label("Questions people ask")
				.child(
					View().aria_hidden(true).child(
						WiredDivider::builder()
							.seed(280)
							.theme(ink.skribble)
							.build(),
					),
				)
				.child(Heading(2, "Questions people ask"))
				.child(Faq()),
		)
		.child(
			View()
				.id("support-foot")
				.child(
					Pressable("Open an issue on GitHub")
						.id("support-issues")
						.accessibility_label("Open an issue on GitHub")
						.href(ISSUES)
						.child(Text("Open an issue on GitHub ↗")),
				)
				.child(
					Pressable("Read the phone guide")
						.id("support-phone")
						.accessibility_label("Read the phone guide")
						.href(PHONE_GUIDE)
						.child(Text("Read the phone guide ↗")),
				)
				.child(
					navigation
						.link(crate::routes::Route::Privacy, "Read the privacy page")
						.id("support-privacy")
						.child(Text("Read the privacy page")),
				)
				.child(
					navigation
						.link(crate::routes::Route::Home, "Back to the start")
						.id("support-home")
						.child(Text("Back to the start")),
				),
		)
}
