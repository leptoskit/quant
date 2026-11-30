//! The wire messages between a daemon, a client, and a relay.
//!
//! Control frames are JSON text; the bytes a relay splices are binary frames
//! it never looks into. A daemon proves it owns its rendezvous id by signing
//! the relay's challenge over a fixed domain string that names the relay host
//! (and, for accepts, the connection), so a proof for one relay or one
//! connection is worthless on another.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use quant_access::auth::PublicKey;
use serde::Deserialize;
use serde::Serialize;

use crate::key::RelayKey;
use crate::key::signed_bytes;
use crate::key::verify;

/// The domain string a listen proof starts with.
pub const LISTEN_DOMAIN: &str = "quant relay listen v1";
/// The domain string an accept proof starts with.
pub const ACCEPT_DOMAIN: &str = "quant relay accept v1";
/// The domain string a pre-warmed standby data socket proof starts with.
pub const STANDBY_DOMAIN: &str = "quant relay standby v1";
/// Header carrying the daemon's 0-RTT signature over [`ACCEPT_DOMAIN`] when
/// accepting a connection whose challenge arrived inside [`OpenNotice`].
pub const ACCEPT_SIGNATURE_HEADER: &str = "x-quant-relay-signature";
/// Sentinel `open` value in [`OpenNotice`] asking the daemon to replenish its
/// pre-warmed standby socket pool after one was claimed by a client.
pub const STANDBY_OPEN: &str = "standby";

/// The relay's challenge: 32 random bytes, base64.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Challenge {
	/// The bytes to sign.
	pub challenge: String,
}

/// The daemon's answer to a listen challenge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListenAnswer {
	/// The rendezvous key's public half.
	pub public_key: String,
	/// The signature over [`LISTEN_DOMAIN`], the relay host, and the
	/// challenge.
	pub signature: String,
	/// An invite code, when the relay asks daemons to present one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub invite: Option<String>,
}

/// The daemon's answer to an accept or standby challenge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptAnswer {
	/// The rendezvous key's public half.
	pub public_key: String,
	/// The signature over [`ACCEPT_DOMAIN`] (or [`STANDBY_DOMAIN`]), the relay
	/// host, the connection or rendezvous id, and the challenge.
	pub signature: String,
}

/// The relay telling a daemon a client is waiting: `{"open": <conn>}` (with an
/// optional pre-issued `challenge` for 0-RTT accept authentication), or
/// `{"open": "standby"}` to replenish the standby pool.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenNotice {
	/// The connection id to accept, or [`STANDBY_OPEN`].
	pub open: String,
	/// Optional base64url 32-byte challenge for 0-RTT accept auth via
	/// [`ACCEPT_SIGNATURE_HEADER`].
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub challenge: Option<String>,
}

/// The bytes a listen proof covers.
pub fn listen_message(host: &str, challenge: &[u8]) -> Vec<u8> {
	signed_bytes(LISTEN_DOMAIN, &[host.as_bytes(), challenge])
}

/// The bytes an accept proof covers.
pub fn accept_message(host: &str, conn: &str, challenge: &[u8]) -> Vec<u8> {
	signed_bytes(
		ACCEPT_DOMAIN,
		&[host.as_bytes(), conn.as_bytes(), challenge],
	)
}

/// The bytes a standby proof covers.
pub fn standby_message(host: &str, rid: &str, challenge: &[u8]) -> Vec<u8> {
	signed_bytes(
		STANDBY_DOMAIN,
		&[host.as_bytes(), rid.as_bytes(), challenge],
	)
}

impl RelayKey {
	/// Answer a listen `challenge` from `host`.
	pub fn sign_listen(&self, host: &str, challenge: &[u8]) -> ListenAnswer {
		let signature = self.sign(&listen_message(host, challenge));
		ListenAnswer {
			public_key: self.public().to_string(),
			signature: URL_SAFE_NO_PAD.encode(signature.to_bytes()),
			invite: None,
		}
	}

	/// Answer an accept `challenge` from `host` for `conn`.
	pub fn sign_accept(&self, host: &str, conn: &str, challenge: &[u8]) -> AcceptAnswer {
		AcceptAnswer {
			public_key: self.public().to_string(),
			signature: self.sign_accept_header(host, conn, challenge),
		}
	}

	/// Encode only the base64url signature for 0-RTT accept authentication via
	/// [`ACCEPT_SIGNATURE_HEADER`].
	pub fn sign_accept_header(&self, host: &str, conn: &str, challenge: &[u8]) -> String {
		let signature = self.sign(&accept_message(host, conn, challenge));
		URL_SAFE_NO_PAD.encode(signature.to_bytes())
	}

	/// Answer a standby `challenge` from `host` for `rid`.
	pub fn sign_standby(&self, host: &str, rid: &str, challenge: &[u8]) -> AcceptAnswer {
		let signature = self.sign(&standby_message(host, rid, challenge));
		AcceptAnswer {
			public_key: self.public().to_string(),
			signature: URL_SAFE_NO_PAD.encode(signature.to_bytes()),
		}
	}
}

/// Decode a challenge's base64.
pub fn challenge_bytes(text: &str) -> Option<Vec<u8>> {
	URL_SAFE_NO_PAD.decode(text).ok()
}

/// Check a listen answer: the signature must cover this host and challenge,
/// made by the key in the answer. Returns the key it verified.
pub fn verify_listen(host: &str, challenge: &[u8], answer: &ListenAnswer) -> Option<PublicKey> {
	let key = answer.public_key.parse().ok()?;
	let signature = URL_SAFE_NO_PAD.decode(&answer.signature).ok()?;
	verify(&key, &listen_message(host, challenge), &signature).then_some(key)
}

/// Check an accept signature (base64url) against `host`, `conn`, `challenge`,
/// and `key`.
pub fn verify_accept_signature(
	host: &str,
	conn: &str,
	challenge: &[u8],
	key: &PublicKey,
	signature_b64: &str,
) -> bool {
	let Ok(signature) = URL_SAFE_NO_PAD.decode(signature_b64) else {
		return false;
	};
	verify(key, &accept_message(host, conn, challenge), &signature)
}

/// Check an accept answer: the signature must cover this host, connection,
/// and challenge, made by `key`.
pub fn verify_accept(
	host: &str,
	conn: &str,
	challenge: &[u8],
	key: &PublicKey,
	answer: &AcceptAnswer,
) -> bool {
	verify_accept_signature(host, conn, challenge, key, &answer.signature)
}

/// Check a standby answer: the signature must cover [`STANDBY_DOMAIN`], this
/// `host`, `rid`, and `challenge`, made by `key`.
pub fn verify_standby(
	host: &str,
	rid: &str,
	challenge: &[u8],
	key: &PublicKey,
	answer: &AcceptAnswer,
) -> bool {
	let Ok(signature) = URL_SAFE_NO_PAD.decode(&answer.signature) else {
		return false;
	};
	verify(key, &standby_message(host, rid, challenge), &signature)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn challenge() -> Vec<u8> {
		vec![7; 32]
	}

	fn encoded(bytes: &[u8]) -> String {
		URL_SAFE_NO_PAD.encode(bytes)
	}

	#[test]
	fn listen_answers_verify_against_the_same_host_and_challenge() {
		let key = RelayKey::generate();
		let answer = key.sign_listen("relay.example", &challenge());
		let public = key.public();
		assert_eq!(
			verify_listen("relay.example", &challenge(), &answer),
			Some(public)
		);
	}

	#[test]
	fn listen_answers_fail_for_another_host_or_challenge() {
		let key = RelayKey::generate();
		let answer = key.sign_listen("relay.example", &challenge());
		let other = vec![8; 32];
		assert_eq!(verify_listen("evil.example", &challenge(), &answer), None);
		assert_eq!(verify_listen("relay.example", &other, &answer), None);
		assert_eq!(
			verify_listen(
				"relay.example",
				&challenge(),
				&ListenAnswer {
					public_key: answer.public_key.clone(),
					signature: encoded(&[0; 64]),
					invite: None,
				}
			),
			None
		);
	}

	#[test]
	fn accept_answers_cover_the_connection() {
		let key = RelayKey::generate();
		let public = key.public();
		let answer = key.sign_accept("relay.example", "conn1", &challenge());
		assert!(verify_accept(
			"relay.example",
			"conn1",
			&challenge(),
			&public,
			&answer
		));
		assert!(!verify_accept(
			"relay.example",
			"conn2",
			&challenge(),
			&public,
			&answer
		));
		assert!(!verify_accept(
			"evil.example",
			"conn1",
			&challenge(),
			&public,
			&answer
		));

		let other = RelayKey::generate();
		assert!(!verify_accept(
			"relay.example",
			"conn1",
			&challenge(),
			&other.public(),
			&answer
		));
	}

	#[test]
	fn standby_answers_cover_host_and_rid() {
		let key = RelayKey::generate();
		let public = key.public();
		let rid = key.rid();
		let answer = key.sign_standby("relay.example", &rid, &challenge());
		assert!(verify_standby(
			"relay.example",
			&rid,
			&challenge(),
			&public,
			&answer
		));
		assert!(!verify_standby(
			"relay.example",
			"other",
			&challenge(),
			&public,
			&answer
		));
		assert!(!verify_standby(
			"evil.example",
			&rid,
			&challenge(),
			&public,
			&answer
		));
	}

	#[test]
	fn messages_round_trip_as_json() {
		let notice = OpenNotice {
			open: "conn1".into(),
			challenge: None,
		};
		assert_eq!(
			serde_json::to_string(&notice).unwrap(),
			r#"{"open":"conn1"}"#
		);
		let back: OpenNotice = serde_json::from_str(r#"{"open":"conn1"}"#).unwrap();
		assert_eq!(back, notice);

		let with_challenge = OpenNotice {
			open: "conn1".into(),
			challenge: Some("abc".into()),
		};
		let text = serde_json::to_string(&with_challenge).unwrap();
		assert!(text.contains(r#""challenge":"abc""#));
		let back: OpenNotice = serde_json::from_str(&text).unwrap();
		assert_eq!(back, with_challenge);

		let answer = ListenAnswer {
			public_key: "key".into(),
			signature: "sig".into(),
			invite: Some("invite".into()),
		};
		let text = serde_json::to_string(&answer).unwrap();
		assert!(text.contains(r#""invite":"invite""#));
		let back: ListenAnswer = serde_json::from_str(&text).unwrap();
		assert_eq!(back, answer);
		let without_invite: ListenAnswer =
			serde_json::from_str(r#"{"public_key":"k","signature":"s"}"#).unwrap();
		assert_eq!(without_invite.invite, None);
	}

	#[test]
	fn a_flip_challenge_round_trips_through_base64() {
		let bytes = challenge();
		let encoded = URL_SAFE_NO_PAD.encode(&bytes);
		assert_eq!(challenge_bytes(&encoded).unwrap(), bytes);
		assert!(challenge_bytes("!not base64!").is_none());
	}
}
