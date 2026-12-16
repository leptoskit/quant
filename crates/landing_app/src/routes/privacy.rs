//! `/privacy`: the security model in plain language, taken from the docs.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_router::Route;
use leptoskit_skribble::HighlightKind;
use leptoskit_skribble::WiredDivider;
use leptoskit_skribble::WiredHighlight;

use crate::components::Para;
use crate::theme;

/// Names the route `Privacy`.
#[derive(Route, Clone, Debug, PartialEq)]
pub struct Privacy;

/// The architecture notes this page summarises.
const ARCHITECTURE: &str = "https://github.com/leptoskit/whelmo/blob/main/docs/architecture.md";

/// The topics of the page: a heading and its paragraphs, each paragraph a
/// plain statement of what the docs say.
const TOPICS: [(&str, &[&str]); 7] = [
	(
		"What whelmo records",
		&[
			"On your Mac, whelmo records the text on your screens, read on the device from \
			 screenshots; which app and window has focus; and counts of keys, clicks and scrolls \
			 per minute, never what you typed. The rolling audio buffer holds the last day when \
			 microphone access is allowed. You can pause recording; live speech transcription is \
			 a separate opt-in source.",
			"Heart rate, sleep, steps and other sensors arrive through devices you pair. Password \
			 managers and detected private browsing windows are excluded from screenshots. Review \
			 your exclusions before relying on them.",
		],
	),
	(
		"Where it lives",
		&[
			"In one encrypted vault on your own machine. The records are a SQLCipher database; \
			 the key is 256 random bits, stored only wrapped under your passphrase with Argon2id, \
			 and in your keychain so the daemon can start at login. Screenshots and audio are \
			 sealed with XChaCha20-Poly1305. Screenshots are kept for 7 days and audio for 24 \
			 hours unless you save them.",
			"There is no automatic cloud sync. Authorized clients receive only the data their \
			 grants permit; through a relay, that data remains encrypted end to end.",
		],
	),
	(
		"Who can read it",
		&[
			"Nobody, by default. An agent that connects sees one tool, which tells it how to ask \
			 you for access. You approve exactly what it gets in an explicit grant: scopes such \
			 as health:summary (averages, never a raw sample), a lookback window, limits on \
			 requests, records and bytes, and secrets redacted from anything it reads.",
			"A grant can also deny whole sensitivity classes: health, intimate, location, others \
			 and financial. A denied class is treated exactly like data that is out of scope. \
			 Approving, purging, changing capture and reading the full audit log need your \
			 passphrase or Touch ID. An ordinary client grant does not authorize those owner \
			 actions.",
		],
	),
	(
		"How you can check",
		&[
			"Every request, refusal, owner action and pairing is written to a hash-chained audit \
			 log: who acted, the shape of the request, and how much was served, never the data \
			 itself. Each entry includes the previous entry's hash; quant audit checks those \
			 links for inconsistencies.",
		],
	),
	(
		"Away from home",
		&[
			"A relay lets a phone or an agent on another computer reach your vault. TLS runs end \
			 to end through it, with your Mac's certificate pinned, so the relay sees only a \
			 rendezvous id, IP addresses, times and byte counts. It cannot read the contents or \
			 change them without detection. Anyone can run one, because it never holds a key.",
			"A hosted vault in an attested enclave is designed in the docs. It is not offered, \
			 and nothing here depends on it.",
		],
	),
	(
		"What this website does",
		&[
			"It sets no cookies, runs no analytics and loads nothing from other sites: even the \
			 lettering is served from here. It remembers one thing in your browser, the colour \
			 theme you pick, and nothing else.",
		],
	),
	(
		"Where it stops",
		&[
			"whelmo is early software with a single owner by design. It protects your vault from \
			 agents, strangers and a relay. It cannot protect it from someone who has your \
			 account or an unlocked vault process, or someone who has your passphrase. Touch ID \
			 proves you are holding your Mac, not who you are. Do not take this page's word for \
			 any of it: the code and the notes are public.",
		],
	),
];

/// The privacy page.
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
				.id(format!("topic-{index}"))
				.role(Role::Region)
				.aria_label(*heading)
				.child(
					View().aria_hidden(true).child(
						WiredDivider::builder()
							.seed(170 + i64::try_from(index).expect("small fixed list"))
							.theme(ink.skribble)
							.build(),
					),
				)
				.child(Heading(2, *heading))
				.child(View().id(format!("topic-{index}-body")).children(body))
		})
		.collect::<Vec<_>>();

	View()
		.id("privacy")
		.role(Role::Region)
		.aria_label("Privacy")
		.child(
			View()
				.id("privacy-head")
				.child(
					Text("the security model, written plainly")
						.id("privacy-note")
						.aria_hidden(true),
				)
				.child(
					Heading::builder()
						.aria_level(1)
						.id("privacy-title")
						.child(Text("Privacy, in "))
						.child(
							WiredHighlight::builder()
								.kind(HighlightKind::Marker)
								.seed(7)
								.theme(ink.skribble)
								.children(Fragment::new().with(Text("plain language.")))
								.build(),
						),
				)
				.child(View().id("privacy-lede").role(Role::Paragraph).child(Text(
					"whelmo exists so that the most sensitive data you have stays yours. This \
					 page says how, and where that stops. Everything on it comes from the \
					 project's own notes.",
				))),
		)
		.child(View().id("privacy-topics").children(topics))
		.child(
			View()
				.id("privacy-foot")
				.child(
					Pressable("Read the architecture notes")
						.id("privacy-source")
						.accessibility_label("Read the architecture notes")
						.href(ARCHITECTURE)
						.child(Text("Read the architecture notes ↗")),
				)
				.child(
					navigation
						.link(crate::routes::Route::Home, "Back to the start")
						.id("privacy-home")
						.child(Text("Back to the start")),
				),
		)
}
