//! Where whelmo runs: what is available now, and what is coming.

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::FillStyle;
use leptoskit_skribble::WiredBadge;

use crate::components::Para;
use crate::components::Section;
use crate::theme;

/// One place whelmo runs, and whether it can be had today.
struct Platform {
	/// The platform's name.
	name: &'static str,
	/// What it does.
	body: &'static str,
	/// Whether it exists today, or is still coming.
	available: bool,
}

/// The platforms, in the order the page lists them. Only what is built is
/// marked available.
const PLATFORMS: [Platform; 4] = [
	Platform {
		name: "macOS menu bar",
		body: "A remote for the daemon: see what each source is doing, pause and resume, save the \
		       last minutes of audio, approve agents, and read the audit log. It opens at login \
		       if you want. Build it from source today; Touch ID unlock needs a build signed with \
		       your own Apple developer identity.",
		available: true,
	},
	Platform {
		name: "CLI and MCP server",
		body: "whelmo's command-line tools install as quant: quant on the command line, and quant \
		       mcp for Claude Code and other agents. The tools an agent sees follow its grant.",
		available: true,
	},
	Platform {
		name: "Android collector",
		body: "An always-on collector, built with LeptosKit, that spools captures on the phone \
		       and sends them to your vault. The daemon already accepts signed, write-only \
		       uploads from devices; the app itself is not released yet.",
		available: false,
	},
	Platform {
		name: "iOS",
		body: "On the way, after Android.",
		available: false,
	},
];

/// The command that connects an agent, as the readme gives it.
const CONNECT: [&str; 3] = [
	"# connect Claude Code; the first run prints a pairing code",
	"claude mcp add quant -- quant mcp --profile claude --scope '*:summary'",
	"quant approve K7QD-M2XA --scope health:summary --scope apps:summary --lookback-hours 720",
];

/// The platforms section, with a code sample for connecting an agent.
#[component]
pub fn Platforms() -> Element {
	let platforms = PLATFORMS
		.iter()
		.enumerate()
		.map(|(index, platform)| platform_card(index, platform))
		.collect::<Vec<_>>();
	let commands = CONNECT
		.iter()
		.enumerate()
		.map(|(index, line)| Text(*line).id(format!("code-line-{index}")))
		.collect::<Vec<_>>();

	Section::builder()
		.id("platforms")
		.number("05")
		.kicker("where it runs")
		.heading("On your Mac today. Your phone next.")
		.seed(111)
		.children(
			Fragment::new()
				.with(
					View()
						.id("platform-list")
						.role(Role::List)
						.children(platforms),
				)
				.with(
					View()
						.id("connect")
						.child(
							View()
								.id("connect-copy")
								.child(Heading(3, "Connect an agent"))
								.child(Para(
									"The agent starts with one tool, the one that tells it how to \
									 ask. You approve it with the scopes and lookback you choose; \
									 nothing is readable until you do.",
								)),
						)
						.child(
							View()
								.id("connect-code")
								.role(Role::Figure)
								.aria_label("Commands that connect an agent over MCP")
								.child(View().role(Role::Code).children(commands)),
						),
				),
		)
		.build()
}

/// One platform: its name, its status badge, and what it does.
fn platform_card(index: usize, platform: &Platform) -> Element {
	let ink = theme::ink();

	View()
		.id(format!("platform-{index}"))
		.role(Role::ListItem)
		.child(
			View()
				.id(format!("platform-{index}-head"))
				.child(Heading(3, platform.name))
				.child(
					WiredBadge::builder()
						.seed(121 + i64::try_from(index).expect("small fixed list"))
						.theme(ink.skribble)
						.fill_style(if platform.available {
							FillStyle::Solid
						} else {
							FillStyle::None
						})
						.children(Fragment::new().with(Text(if platform.available {
							"available"
						} else {
							"coming"
						})))
						.build(),
				),
		)
		.child(View().role(Role::Paragraph).child(Text(platform.body)))
}
