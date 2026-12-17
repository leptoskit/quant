//! The page's components.

mod agents;
mod capture;
mod chrome;
mod drawing;
mod faq;
mod film;
mod hero;
mod install;
mod mark;
mod payoff;
mod prose;
mod start;
mod vault;

pub use agents::Agents;
pub use capture::Capture;
pub use chrome::Footer;
pub use chrome::Nav;
pub use chrome::REPOSITORY;
pub use faq::Faq;
pub use film::FILM_BASE;
pub use film::FILM_MP4;
pub use film::FILM_POSTER;
pub use film::FILM_WEBM;
pub use hero::Hero;
pub use install::CAPTURE_WARNING;
pub use install::MACOS_DOWNLOAD;
pub use install::MACOS_RELEASE_AVAILABLE;
pub use install::SOURCE_GUIDE;
pub use install::install_copy;
pub use mark::Lockup;
pub use mark::Mark;
pub use payoff::ADVICE;
pub use payoff::Payoff;
pub use prose::Para;
pub use start::Start;
pub use vault::Vault;
