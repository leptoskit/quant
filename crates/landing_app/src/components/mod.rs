//! The page's components.

mod agents;
mod chrome;
mod closing;
mod faq;
mod hero;
mod install;
mod mark;
mod memory;
mod platforms;
mod relay;
mod section;
mod steps;

pub use agents::Agents;
pub use chrome::Footer;
pub use chrome::Nav;
pub use chrome::REPOSITORY;
pub use closing::Closing;
pub use faq::Faq;
pub use hero::Hero;
pub use install::MACOS_DOWNLOAD;
pub use install::MACOS_RELEASE_AVAILABLE;
pub use install::SOURCE_GUIDE;
pub use install::install_copy;
pub use mark::Lockup;
pub use mark::Mark;
pub use memory::Memory;
pub use platforms::Platforms;
pub use relay::Relay;
pub use section::Para;
pub use section::Section;
pub use steps::HowItWorks;
