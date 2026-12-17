//! The page's palette: skribble's warm paper and chalk, with whelmo's violet
//! and coral accents as a second and third pen.
//!
//! The page's own surfaces take their colours from CSS variables in
//! `assets/app.css`, which follow the system preference or the `data-theme`
//! the store writes on the document. The hand-drawn ink is painted by
//! skribble at build time, so it takes the palette from here: [`current`]
//! resolves the appearance in the store, and `System` keeps skribble's own
//! live `prefers-color-scheme` switching while `Light` and `Dark` pin both of
//! the theme's appearances to one palette.

use leptoskit::prelude::Get;
use leptoskit_skribble::Palette;
use leptoskit_skribble::Theme;
use leptoskit_skribble::Tone;
use leptoskit_skribble::colorway::Rgba;

use crate::store::Appearance;
use crate::store::Store;

/// What the drawn ink is painted with, in one appearance.
pub struct Ink {
	/// The theme the skribble components draw with.
	pub skribble: Theme,
	/// whelmo's violet: the page's "second pen".
	pub violet: Tone,
	/// whelmo's coral, for what is denied or corrected.
	pub coral: Tone,
	/// A translucent violet, for a wash of colour inside a drawing.
	pub wash: Tone,
}

impl Ink {
	/// The pen for the large illustrations: they are drawn in small
	/// coordinates and scaled up, so a firmer line keeps them confident on a
	/// phone.
	#[must_use]
	pub const fn bold(&self) -> Theme {
		Theme {
			stroke_width: 2.6,
			..self.skribble
		}
	}
}

/// Violet, as the mark has it on paper and on charcoal.
const VIOLET: Tone = Tone {
	light: Rgba::new(0x5b, 0x4c, 0xf5, 0xff),
	dark: Rgba::new(0x8f, 0x85, 0xff, 0xff),
};

/// Coral, as the mark has it on paper and on charcoal.
const CORAL: Tone = Tone {
	light: Rgba::new(0xe0, 0x4f, 0x2c, 0xff),
	dark: Rgba::new(0xff, 0x8a, 0x6b, 0xff),
};

/// Violet at a third of its strength, for fills.
const WASH: Tone = Tone {
	light: Rgba::new(0x5b, 0x4c, 0xf5, 0x4d),
	dark: Rgba::new(0x8f, 0x85, 0xff, 0x59),
};

/// The dark ink and paper the warm page draws on.
const PAPER_INK: Rgba = Rgba::new(0x1f, 0x1d, 0x1a, 0xff);
const PAPER: Rgba = Rgba::new(0xff, 0xfd, 0xf6, 0xff);
/// The light ink and paper the chalk page draws on.
const CHALK_INK: Rgba = Rgba::new(0xf2, 0xef, 0xe6, 0xff);
const CHALK: Rgba = Rgba::new(0x1b, 0x1a, 0x17, 0xff);
/// The highlighter and primary-action colour on each page.
const PAPER_MARKER: Rgba = Rgba::new(0xff, 0xd4, 0x3b, 0xff);
const CHALK_MARKER: Rgba = Rgba::new(0xe3, 0xb6, 0x2f, 0xff);

/// The warm page's palette, keeping skribble's warm paper and dark ink.
///
/// Skribble 0.2 split switch and progress fills out of `marker` into
/// `active`, so both roles keep the page's highlighter.
const PAPER_PALETTE: Palette = Palette {
	ink: PAPER_INK,
	paper: PAPER,
	muted_ink: Rgba::new(0x1f, 0x1d, 0x1a, 0x99),
	marker: PAPER_MARKER,
	accent: PAPER_MARKER,
	active: PAPER_MARKER,
	washes: &[VIOLET.light, CORAL.light, PAPER_MARKER],
};

/// The chalk page's palette, keeping skribble's chalk ink and charcoal paper.
const CHALK_PALETTE: Palette = Palette {
	ink: CHALK_INK,
	paper: CHALK,
	muted_ink: Rgba::new(0xf2, 0xef, 0xe6, 0x99),
	marker: CHALK_MARKER,
	accent: CHALK_MARKER,
	active: CHALK_MARKER,
	washes: &[VIOLET.dark, CORAL.dark, CHALK_MARKER],
};

/// The pen: a little finer and steadier than skribble's default, so the ink
/// reads as confident rather than loud.
const PEN: Theme = Theme {
	light: PAPER_PALETTE,
	dark: CHALK_PALETTE,
	stroke_width: 1.7,
	roughness: 0.9,
};

/// The system's own preference, followed live by every drawing.
static SYSTEM: Ink = Ink {
	skribble: PEN,
	violet: VIOLET,
	coral: CORAL,
	wash: WASH,
};

/// Warm paper, forced.
static LIGHT: Ink = Ink {
	skribble: Theme {
		dark: PAPER_PALETTE,
		..PEN
	},
	violet: Tone::fixed(VIOLET.light),
	coral: Tone::fixed(CORAL.light),
	wash: Tone::fixed(WASH.light),
};

/// Chalk on charcoal, forced.
static DARK: Ink = Ink {
	skribble: Theme {
		light: CHALK_PALETTE,
		..PEN
	},
	violet: Tone::fixed(VIOLET.dark),
	coral: Tone::fixed(CORAL.dark),
	wash: Tone::fixed(WASH.dark),
};

/// The ink the store's appearance picks.
#[must_use]
pub fn for_appearance(appearance: Appearance) -> &'static Ink {
	match appearance {
		Appearance::System => &SYSTEM,
		Appearance::Light => &LIGHT,
		Appearance::Dark => &DARK,
	}
}

/// The ink the page is drawn with right now.
#[must_use]
pub fn ink() -> &'static Ink {
	for_appearance(Store::current().appearance().get())
}

/// The name the palette toggle carries for assistive technology.
#[must_use]
pub fn name() -> &'static str {
	match Store::current().appearance().get() {
		Appearance::System => "Colour theme: system. Press to use light mode.",
		Appearance::Light => "Colour theme: light. Press to use dark mode.",
		Appearance::Dark => "Colour theme: dark. Press to follow your system.",
	}
}
