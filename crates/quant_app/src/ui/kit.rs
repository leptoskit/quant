//! The window's design tokens and the small controls every tab shares.
//!
//! Quant is always night. Every colour here was measured against the window
//! (`#0E0C24`), the sidebar (`#0B0A1F`) and a card (`#17143A`): text is at
//! least 4.5:1, and the edge of anything you can press is at least 3:1, so
//! the window reads the same on GTK, `AppKit` and Win32 without leaning on
//! each toolkit's own switch or checkbox.

use leptoskit::native::Role;
use leptoskit::prelude::Element;
use leptoskit::prelude::Heading;
use leptoskit::prelude::Pressable;
use leptoskit::prelude::Text;
use leptoskit::prelude::View;

use crate::theme;
use crate::theme::Icon;

// Text, loudest to quietest.

/// A page's title.
pub(super) const PAGE_TITLE: &str =
	"text-[22px] leading-[28px] font-bold tracking-tight text-[#F4F1FF]";
/// A card's title.
pub(super) const CARD_TITLE: &str = "text-[15px] leading-6 font-semibold text-[#F4F1FF]";
/// A row's name.
pub(super) const ROW_TITLE: &str = "text-sm leading-5 font-semibold text-[#F4F1FF]";
/// A paragraph.
pub(super) const BODY: &str = "text-sm leading-[22px] text-[#E4E0FA]";
/// Secondary explanation.
pub(super) const MUTED: &str = "text-[13px] leading-5 text-[#B4AEE0]";
/// A time, a count, an id: the smallest text, still 6:1 on a card.
pub(super) const META: &str = "text-xs leading-4 text-[#B0A9E0]";
/// The small heading over a group of settings or rows.
pub(super) const EYEBROW: &str = "text-xs leading-4 font-semibold tracking-wider text-[#C0B9EF]";
/// A label inside a card, over a group of controls.
pub(super) const LABEL: &str = "text-[13px] leading-5 font-semibold text-[#CFCBF2]";
/// Why something failed.
pub(super) const PROBLEM: &str = "text-sm leading-[22px] text-[#FF8FA3]";

// Surfaces.

/// A card on the window.
pub(super) const CARD: &str = "gap-4 p-5 rounded-2xl border border-[#2A2560] bg-[#17143A]";
/// The one raised card on a page.
pub(super) const HERO: &str = "gap-4 p-5 rounded-2xl border border-[#3E3785] bg-[#1D1947]";
/// A card that holds a list: rows draw their own padding and dividers.
pub(super) const LIST: &str = "rounded-2xl border border-[#2A2560] bg-[#17143A]";
/// One row of a [`LIST`], below the first.
pub(super) const LIST_ROW: &str = "flex-row items-start gap-3 px-5 py-4 border-t border-[#2A2560]";
/// The first row of a [`LIST`].
pub(super) const LIST_FIRST: &str = "flex-row items-start gap-3 px-5 py-4";
/// A field's frame. The field inside stays transparent so every toolkit
/// draws the same rounded box, at the same 36 pt height as the main buttons.
pub(super) const FIELD: &str =
	"flex-row items-center h-9 px-3 rounded-lg border border-[#756BC2] bg-[#0E0C24]";
/// A field's frame that fills the rest of its row.
pub(super) const FIELD_GROW: &str =
	"flex-1 min-w-0 flex-row items-center h-9 px-3 rounded-lg border border-[#756BC2] bg-[#0E0C24]";
/// A text field inside [`FIELD`].
pub(super) const INPUT: &str =
	"flex-1 min-h-8 h-full bg-transparent border-0 text-sm text-[#F4F1FF]";

/// The frame around a one-of-many choice: its [`option`]s sit inside it as
/// segments, the way a native segmented control draws.
pub(super) const SEGMENTS_FULL: &str =
	"flex-row flex-wrap gap-1 p-1 rounded-xl border border-[#756BC2] bg-[#0E0C24]";
/// The frame of a one-of-many choice that sizes to its options.
pub(super) const SEGMENTS: &str = "flex-row flex-wrap self-start max-w-full gap-1 p-1 rounded-xl \
                                   border border-[#756BC2] bg-[#0E0C24]";

// Buttons: 36 pt for card actions (aligned with fields), 32 pt for row actions.
// White on the accent is 6.1:1.

/// The one main action in a card.
pub(super) const PRIMARY: &str = "min-h-[36px] px-4 py-1.5 rounded-lg bg-[#5B4BD6] text-white \
                                  text-[13px] font-semibold hover:bg-[#6656E0] active:bg-[#4A3BB8]";
/// An ordinary action, with a calm edge that stays above 3:1.
pub(super) const SECONDARY: &str = "min-h-[36px] px-4 py-1.5 rounded-lg border border-[#756BC2] \
                                    bg-[#1E1A4A] text-[#F4F1FF] text-[13px] font-medium \
                                    hover:bg-[#252059] hover:border-[#9D90FF] active:bg-[#2C266B] \
                                    active:border-[#9D90FF]";
/// The main action while it can't be taken yet: the same button, faded.
pub(super) const PRIMARY_OFF: &str = "min-h-[36px] px-4 py-1.5 rounded-lg bg-[#5B4BD6] text-white \
                                      text-[13px] font-semibold opacity-40";
/// A link-weight action at the end of a heading, flush with the card edge.
pub(super) const LINK: &str = "min-h-[32px] px-0 py-1.5 bg-transparent text-[#B7AEFF] text-[13px] \
                               font-medium hover:text-white active:text-[#CFCBF2]";
/// A text-weight action that stays out of the way.
pub(super) const QUIET: &str = "min-h-[36px] px-3 py-1.5 rounded-lg bg-transparent text-[#B7AEFF] \
                                text-[13px] font-medium hover:bg-[#252059] active:bg-[#2C266B]";
/// A row's own action, such as Play or Rename: small, outlined, the same on
/// every page.
pub(super) const ROW_ACTION: &str = "min-h-[32px] px-3 py-1.5 rounded-lg border border-[#756BC2] \
                                     bg-[#1E1A4A] text-[#F4F1FF] text-[13px] font-medium \
                                     hover:bg-[#252059] hover:border-[#9D90FF] \
                                     active:bg-[#2C266B] active:border-[#9D90FF]";
/// The first step of deleting or taking something back: red text on an
/// outline, so it never reads as an ordinary action. The step that confirms
/// it is filled red.
pub(super) const QUIET_DANGER: &str = "min-h-[32px] px-3 py-1.5 rounded-lg border \
                                       border-[#B85C76] bg-transparent text-[#FF8FA3] text-[13px] \
                                       font-medium hover:bg-[#3D1626] hover:border-[#E07A96] \
                                       active:bg-[#4F1D32] active:border-[#E07A96]";
/// The action that deletes or stops something for good. White is 5.4:1.
pub(super) const DANGER: &str = "min-h-[36px] px-4 py-1.5 rounded-lg bg-[#C42F52] text-white \
                                 text-[13px] font-semibold hover:bg-[#D2385C] active:bg-[#A82545]";

/// How a [`badge`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
	/// Done, allowed, verified.
	Good,
	/// Waiting, or worth a look.
	Warn,
	/// Denied, failed, broken.
	Bad,
	/// Neither.
	Plain,
}

/// A small status pill.
pub(super) fn badge(tone: Tone, text: impl Into<String>) -> Element {
	let (frame, ink) = match tone {
		Tone::Good => ("bg-[#123A30] border-[#1F6B54]", "text-[#5BE0B3]"),
		Tone::Warn => ("bg-[#3D2E14] border-[#6B5320]", "text-[#FFC46B]"),
		Tone::Bad => ("bg-[#3D1626] border-[#7A2E45]", "text-[#FF8FA3]"),
		Tone::Plain => ("bg-[#221E4F] border-[#3A3380]", "text-[#C9C3F0]"),
	};
	View()
		.class(format!(
			"self-start px-2 py-0.5 rounded-full border {frame}"
		))
		.child(Text(text.into()).class(format!("text-xs leading-4 font-semibold {ink}")))
}

/// The title block every tab opens with: what this page is, in a sentence,
/// and its main action on the right.
pub(super) fn page(title: &str, subtitle: impl Into<String>, action: Option<Element>) -> Element {
	View()
		.class("flex-row items-end gap-4 pb-1")
		.child(
			View()
				.class("flex-1 gap-1")
				.child(
					Heading(1, title.to_owned())
						.class(PAGE_TITLE)
						.test_id("page-title"),
				)
				.child(Text(subtitle.into()).class(MUTED)),
		)
		.children(action)
}

/// A designed empty state: an icon, what will show here, and how to get it.
pub(super) fn empty(icon: Icon, title: &str, text: &str) -> Element {
	View()
		.class("items-center gap-3 px-8 py-10 rounded-2xl border border-[#2A2560] bg-[#141134]")
		.child(theme::tile(icon))
		.child(Text(title.to_owned()).class(CARD_TITLE))
		.child(
			Text(text.to_owned())
				.class("max-w-[420px] text-[13px] leading-relaxed text-center text-[#B4AEE0]"),
		)
}

/// An on/off switch drawn the same on every platform. The knob's side says
/// on or off, not only its colour.
pub(super) fn toggle(
	label: &str,
	on: bool,
	test: impl Into<String>,
	act: impl Fn(bool) + Send + Sync + 'static,
) -> Element {
	Pressable(label.to_owned())
		.role(Role::Switch)
		.aria_checked(on)
		.class(if on {
			"flex-row items-center justify-end w-12 h-7 px-[3px] rounded-full border \
			 border-[#9D90FF] bg-[#5B4BD6] hover:bg-[#6656E0] active:bg-[#4A3BB8]"
		} else {
			"flex-row items-center justify-start w-12 h-7 px-[3px] rounded-full border \
			 border-[#756BC2] bg-[#1E1A4A] hover:bg-[#252059] hover:border-[#9D90FF] \
			 active:bg-[#2C266B]"
		})
		.test_id(test.into())
		.on_press(move || act(!on))
		.child(View().class(if on {
			"w-[20px] h-[20px] rounded-full bg-white"
		} else {
			"w-[20px] h-[20px] rounded-full bg-[#B4AEE0]"
		}))
}

/// A checkbox and its label, pressable as one row.
pub(super) fn check(
	label: &str,
	on: bool,
	test: impl Into<String>,
	act: impl Fn(bool) + Send + Sync + 'static,
) -> Element {
	let mut boxed = View().class(if on {
		"w-[18px] h-[18px] items-center justify-center rounded-[5px] border border-[#9D90FF] \
		 bg-[#5B4BD6]"
	} else {
		"w-[18px] h-[18px] items-center justify-center rounded-[5px] border border-[#756BC2] \
		 bg-[#0E0C24]"
	});
	if on {
		boxed = boxed.child(theme::icon(Icon::Check, "w-3.5 h-3.5 text-white"));
	}
	Pressable(label.to_owned())
		.role(Role::Checkbox)
		.aria_checked(on)
		.class("flex-row items-center gap-3 py-2 rounded-md hover:bg-[#221E4F] active:bg-[#2C266B]")
		.test_id(test.into())
		.on_press(move || act(!on))
		.child(boxed)
		.child(Text(label.to_owned()).class(BODY))
}

/// One segment of a [`SEGMENTS`] choice: the chosen one is filled and set
/// in bold, the way a native segmented control marks it.
pub(super) fn option(
	label: &str,
	chosen: bool,
	test: impl Into<String>,
	act: impl Fn() + Send + Sync + 'static,
) -> Element {
	segment(label, chosen, false, test, act)
}

/// A segment that shares the control's width with the others, for a
/// [`SEGMENTS_FULL`] choice.
pub(super) fn option_fill(
	label: &str,
	chosen: bool,
	test: impl Into<String>,
	act: impl Fn() + Send + Sync + 'static,
) -> Element {
	segment(label, chosen, true, test, act)
}

fn segment(
	label: &str,
	chosen: bool,
	fill: bool,
	test: impl Into<String>,
	act: impl Fn() + Send + Sync + 'static,
) -> Element {
	let grow = if fill { "grow justify-center" } else { "" };
	// A full-width choice packs several segments on a line; the tighter
	// edge below md keeps seven filters on two rows in the narrow window.
	let pad = if fill { "px-2.5 md:px-3" } else { "px-3" };
	Pressable(label.to_owned())
		.role(Role::Radio)
		.aria_checked(chosen)
		.class(if chosen {
			format!(
				"{grow} flex-row items-center min-h-[28px] {pad} rounded-lg bg-[#5B4BD6] \
				 hover:bg-[#6656E0] active:bg-[#4A3BB8]"
			)
		} else {
			format!(
				"{grow} flex-row items-center min-h-[28px] {pad} rounded-lg bg-transparent \
				 hover:bg-[#252059] active:bg-[#2C266B]"
			)
		})
		.test_id(test.into())
		.on_press(act)
		.child(Text(label.to_owned()).class(if chosen {
			"text-[13px] font-semibold text-white"
		} else {
			"text-[13px] font-medium text-[#E4E0FA]"
		}))
}

/// A row's secondary action as an icon in a 32 pt square: Rename, Delete,
/// Remove. `label` names the thing it acts on, for assistive technology.
/// `danger` draws it red, for an action that deletes.
pub(super) fn icon_action(
	icon: Icon,
	label: String,
	danger: bool,
	test: impl Into<String>,
	act: impl Fn() + Send + Sync + 'static,
) -> Element {
	Pressable(label)
		.class(if danger {
			"w-8 h-8 items-center justify-center rounded-lg border border-[#B85C76] bg-transparent \
			 hover:bg-[#3D1626] hover:border-[#E07A96] active:bg-[#4F1D32] active:border-[#E07A96]"
		} else {
			"w-8 h-8 items-center justify-center rounded-lg border border-[#756BC2] bg-[#1E1A4A] \
			 hover:bg-[#252059] hover:border-[#9D90FF] active:bg-[#2C266B] active:border-[#9D90FF]"
		})
		.test_id(test.into())
		.on_press(act)
		.child(theme::icon(
			icon,
			if danger {
				"w-4 h-4 text-[#FF8FA3]"
			} else {
				"w-4 h-4 text-[#F4F1FF]"
			},
		))
}

/// One switch on its own row: what it is, what it means, and the switch.
pub(super) fn setting(
	title: &str,
	detail: &str,
	on: bool,
	test: impl Into<String>,
	act: impl Fn(bool) + Send + Sync + 'static,
) -> Element {
	View()
		.class("flex-row items-start gap-4")
		.child(
			View()
				.class("flex-1 gap-1")
				.child(Text(title.to_owned()).class(ROW_TITLE))
				.child(Text(detail.to_owned()).class(format!("max-w-[540px] {MUTED}"))),
		)
		.child(toggle(title, on, test, act))
}

/// A heading over a group of cards, outside them: an optional icon, the
/// words, and an optional action on the right.
pub(super) fn section(icon: Option<Icon>, title: &str, action: Option<Element>) -> Element {
	View()
		.class("flex-row items-center gap-2 min-h-[28px]")
		.children(icon.map(|icon| theme::icon(icon, "w-4 h-4 text-[#B7AEFF]")))
		.child(Heading(2, title.to_owned()).class(format!("flex-1 {EYEBROW}")))
		.children(action)
}

/// Words quoted from a recording or an answer: one rule, the body colour.
pub(super) fn excerpt(text: &str) -> Element {
	View()
		.class("pl-3 border-l-2 border-[#4A4390]")
		.child(Text(text.to_owned()).class(MUTED))
}

/// A caution beside a setting: an amber rule and plain text.
pub(super) fn note(head: &str, text: &str) -> Element {
	View()
		.class("gap-1 py-1 pl-4 border-l-2 border-[#FFC46B]")
		.child(
			View()
				.class("flex-row items-center gap-2")
				.child(theme::icon(Icon::Warn, "w-4 h-4 text-[#FFC46B]"))
				.child(
					Text(head.to_owned())
						.class("text-[13px] leading-5 font-semibold text-[#FFC46B]"),
				),
		)
		.child(Text(text.to_owned()).class(format!("max-w-[540px] {MUTED}")))
}

/// Whether a source, a grant or a device is on: a dot and a word.
pub(super) fn status(on: bool, word: &str) -> Element {
	View()
		.class("flex-row items-center gap-1.5")
		.child(View().class(if on {
			"w-2 h-2 rounded-full bg-[#5BE0B3]"
		} else {
			"w-2 h-2 rounded-full border border-[#756BC2]"
		}))
		.child(Text(word.to_owned()).class(if on {
			"text-xs font-medium text-[#5BE0B3]"
		} else {
			"text-xs font-medium text-[#B4AEE0]"
		}))
}
