//! What a relay persists, as the server sees it.
//!
//! Implementations live wherever the rows do: [`server::MemoryStore`] in
//! tests, `leptoskit_db` tables in `crates/quant_relay_server`. The relay keeps
//! everything else (live sockets, counters) in memory.

use std::future::Future;

/// Who may register a new rendezvous id on a relay.
///
/// The default is [`RegistrationMode::InviteOnly`], so a missing configuration
/// or a fresh, missing, or reset database leaves the relay closed rather than
/// open. A daemon that is already registered reconnects by proving the same
/// key in either mode; the mode only decides a new rendezvous id.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RegistrationMode {
	/// A new rendezvous id must spend an unused invite.
	#[default]
	InviteOnly,
	/// Any daemon that proves ownership of its rendezvous id may register.
	Open,
}

impl RegistrationMode {
	/// The mode's spelling in `RELAY_REGISTRATION`.
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::InviteOnly => "invite-only",
			Self::Open => "open",
		}
	}
}

impl std::fmt::Display for RegistrationMode {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(self.as_str())
	}
}

/// An unknown `RELAY_REGISTRATION` value.
#[derive(Debug, Eq, PartialEq, thiserror::Error)]
#[error("unknown registration mode {0:?}; expected `invite-only` or `open`")]
pub struct UnknownRegistrationMode(pub String);

impl std::str::FromStr for RegistrationMode {
	type Err = UnknownRegistrationMode;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		match value {
			"invite-only" => Ok(Self::InviteOnly),
			"open" => Ok(Self::Open),
			other => Err(UnknownRegistrationMode(other.to_owned())),
		}
	}
}

/// Errors a store can report.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
	/// The relay gates registration on invites and none was presented.
	#[error("this relay needs an invite")]
	InviteRequired,
	/// The invite is unknown or already used.
	#[error("invite unknown or already used")]
	InviteUsed,
	/// A different key already owns this rendezvous id.
	#[error("a different key owns this rendezvous id")]
	KeyMismatch,
	/// The store itself failed.
	#[error("{0}")]
	Failed(String),
}

/// What the relay persists: registrations, invites, and usage. Live sockets
/// and counters stay in memory; a restart simply asks daemons to listen
/// again.
pub trait RelayStore: Clone + Send + Sync + 'static {
	/// Register `rid` with `public_key`, consuming `invite` when the relay
	/// asks for one. A `rid` already registered must present the same key.
	fn register(
		&self,
		rid: &str,
		public_key: &str,
		invite: Option<&str>,
	) -> impl Future<Output = Result<(), StoreError>> + Send;

	/// Note that `rid` was seen just now.
	fn touch(&self, rid: &str) -> impl Future<Output = ()> + Send;

	/// Add `bytes` to `rid`'s counter for `day`.
	fn add_usage(&self, rid: &str, day: &str, bytes: u64) -> impl Future<Output = ()> + Send;

	/// How many bytes `rid` has used on `day`.
	fn usage(&self, rid: &str, day: &str) -> impl Future<Output = Result<u64, StoreError>> + Send;
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn registration_mode_is_invite_only_unless_selected_otherwise() {
		assert_eq!(
			RegistrationMode::default(),
			RegistrationMode::InviteOnly,
			"a missing configuration must fail closed"
		);
	}

	#[test]
	fn registration_mode_round_trips_its_environment_spelling() {
		for mode in [RegistrationMode::InviteOnly, RegistrationMode::Open] {
			assert_eq!(mode.as_str().parse(), Ok(mode));
			assert_eq!(mode.to_string(), mode.as_str());
		}
	}

	#[test]
	fn unknown_registration_modes_are_rejected() {
		for value in ["", "invite_only", "closed", "OPEN"] {
			let error = value.parse::<RegistrationMode>().unwrap_err();
			assert!(
				error.to_string().contains("invite-only"),
				"the error should name the accepted values: {error}"
			);
		}
	}
}
