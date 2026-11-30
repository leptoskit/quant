//! A tamper-evident, hash-chained log of who touched the vault.

use jiff::Timestamp;
use quant_core::ClientId;
use quant_core::GrantId;
use quant_core::QuestionId;
use serde::Deserialize;
use serde::Serialize;

use crate::Denied;

/// Who acted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Actor {
	/// The owner, after unlocking.
	Owner,
	/// A client acting under a grant.
	Client {
		/// The client.
		client: ClientId,
		/// The grant it used.
		grant: GrantId,
	},
	/// A client that could not be matched to a live grant.
	Unknown {
		/// What it claimed to be, if anything.
		claimed: Option<String>,
	},
	/// Quant itself: retention sweeps, derivation.
	System,
}

/// What came of an action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Outcome {
	/// It went ahead.
	Allowed {
		/// Records or rows served or stored.
		records: u64,
		/// Bytes served or stored.
		bytes: u64,
	},
	/// It was refused.
	Denied {
		/// Why.
		reason: Denied,
	},
	/// It failed for a reason unrelated to permission.
	Failed,
}

/// One line of the audit log. Entries form a hash chain: each covers the hash
/// of the one before it, so removing or editing an entry breaks every hash
/// after it.
///
/// Entries record the shape of a request (which stream, what range, which
/// tool), never the data served. The purpose an agent gave for a read, the
/// question it served, and the model it ran are part of the shape, so they
/// are hashed into the chain like the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
	/// Position in the chain, from 1.
	pub seq: u64,
	/// When it happened.
	pub at: Timestamp,
	/// Who acted.
	pub actor: Actor,
	/// What they did, such as `query`, `search`, `media`, `ingest`,
	/// `grant.create`, or `owner.unlock`.
	pub action: String,
	/// What they did it to, such as a stream id.
	pub target: String,
	/// What came of it.
	pub outcome: Outcome,
	/// Why the caller asked, when it said. Purpose text is the caller's own
	/// words about the request, not vault data, so the chain covers it.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub purpose: Option<String>,
	/// The question this request served, when one was open for it.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub question: Option<QuestionId>,
	/// The model that actually ran this request, when the caller said.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub model: Option<String>,
	/// The request's shape: ranges, limits, levels.
	#[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
	pub detail: serde_json::Value,
	/// Hex hash of the previous entry, or 64 zeros for the first.
	pub prev: String,
	/// Hex hash of this entry.
	pub hash: String,
}

/// The `prev` of the first entry.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// An entry before it is placed in the chain.
#[derive(Clone, Debug, PartialEq)]
pub struct AuditEvent {
	/// Who acted.
	pub actor: Actor,
	/// What they did.
	pub action: String,
	/// What they did it to.
	pub target: String,
	/// What came of it.
	pub outcome: Outcome,
	/// Why the caller asked, when it said.
	pub purpose: Option<String>,
	/// The question this request served, when one was open for it.
	pub question: Option<QuestionId>,
	/// The model that actually ran this request, when the caller said.
	pub model: Option<String>,
	/// The request's shape.
	pub detail: serde_json::Value,
}

impl AuditEvent {
	/// An event with no detail and no stated purpose.
	pub fn new(actor: Actor, action: &str, target: impl Into<String>, outcome: Outcome) -> Self {
		Self {
			actor,
			action: action.to_owned(),
			target: target.into(),
			outcome,
			purpose: None,
			question: None,
			model: None,
			detail: serde_json::Value::Null,
		}
	}

	/// Attach the request's shape.
	#[must_use]
	pub fn detail(mut self, detail: serde_json::Value) -> Self {
		self.detail = detail;
		self
	}

	/// Attach why the caller asked, the question it served, and the model
	/// that ran it — everything the request's headers said about intent.
	#[must_use]
	pub fn meta(
		mut self,
		purpose: Option<&str>,
		question: Option<QuestionId>,
		model: Option<&str>,
	) -> Self {
		self.purpose = purpose.map(ToOwned::to_owned);
		self.question = question;
		self.model = model.map(ToOwned::to_owned);
		self
	}

	/// Place the event after `prev` in the chain.
	pub fn seal(self, seq: u64, at: Timestamp, prev: &str) -> AuditEntry {
		let mut entry = AuditEntry {
			seq,
			at,
			actor: self.actor,
			action: self.action,
			target: self.target,
			outcome: self.outcome,
			purpose: self.purpose,
			question: self.question,
			model: self.model,
			detail: self.detail,
			prev: prev.to_owned(),
			hash: String::new(),
		};
		entry.hash = entry.compute_hash();
		entry
	}
}

static AUDIT_HASHER: std::sync::LazyLock<blake3::Hasher> =
	std::sync::LazyLock::new(|| blake3::Hasher::new_derive_key("quant audit chain v1"));

thread_local! {
	static AUDIT_HASH_BUF: std::cell::RefCell<Vec<u8>> =
		std::cell::RefCell::new(Vec::with_capacity(512));
}

#[derive(Serialize)]
struct UnsealedEntryRef<'a> {
	seq: u64,
	at: Timestamp,
	actor: &'a Actor,
	action: &'a str,
	target: &'a str,
	outcome: &'a Outcome,
	#[serde(skip_serializing_if = "Option::is_none")]
	purpose: &'a Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	question: &'a Option<QuestionId>,
	#[serde(skip_serializing_if = "Option::is_none")]
	model: &'a Option<String>,
	#[serde(skip_serializing_if = "serde_json::Value::is_null")]
	detail: &'a serde_json::Value,
	prev: &'a str,
	hash: &'static str,
}

impl AuditEntry {
	fn hash_bytes(&self) -> blake3::Hash {
		let unsealed = UnsealedEntryRef {
			seq: self.seq,
			at: self.at,
			actor: &self.actor,
			action: &self.action,
			target: &self.target,
			outcome: &self.outcome,
			purpose: &self.purpose,
			question: &self.question,
			model: &self.model,
			detail: &self.detail,
			prev: &self.prev,
			hash: "",
		};
		AUDIT_HASH_BUF.with(|cell| {
			let mut buf = cell.borrow_mut();
			buf.clear();
			serde_json::to_writer(&mut *buf, &unsealed).expect("audit entries serialize");
			let mut hasher = AUDIT_HASHER.clone();
			hasher.update(&buf);
			hasher.finalize()
		})
	}

	/// The hash this entry should carry.
	pub fn compute_hash(&self) -> String {
		self.hash_bytes().to_hex().to_string()
	}

	/// Check whether `self.hash` matches this entry's contents without
	/// allocating a hex string.
	pub fn verify_hash(&self) -> bool {
		self.hash_bytes().to_hex().as_str() == self.hash
	}
}

/// Where a chain stopped verifying.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChainBreak {
	/// An entry's hash does not match its contents.
	#[error("entry {0} was altered")]
	Altered(u64),
	/// An entry does not point at the one before it.
	#[error("the chain is broken before entry {0}")]
	Unlinked(u64),
	/// Sequence numbers skip.
	#[error("entries are missing before {0}")]
	Gap(u64),
}

/// Streaming audit chain verifier with O(1) memory overhead.
pub struct ChainVerifier {
	prev: String,
	expected_seq: Option<u64>,
	count: u64,
}

impl ChainVerifier {
	/// Start verifying a chain after `prev` (`GENESIS` from the beginning).
	pub fn new(prev: &str) -> Self {
		Self {
			prev: prev.to_owned(),
			expected_seq: None,
			count: 0,
		}
	}

	/// Feed the next entry in sequence order.
	pub fn push(&mut self, entry: &AuditEntry) -> Result<(), ChainBreak> {
		if let Some(seq) = self.expected_seq
			&& entry.seq != seq
		{
			return Err(ChainBreak::Gap(entry.seq));
		}
		if entry.prev != self.prev {
			return Err(ChainBreak::Unlinked(entry.seq));
		}
		if !entry.verify_hash() {
			return Err(ChainBreak::Altered(entry.seq));
		}
		self.prev.clone_from(&entry.hash);
		self.expected_seq = Some(entry.seq + 1);
		self.count += 1;
		Ok(())
	}

	/// How many entries have verified so far.
	pub fn count(&self) -> u64 {
		self.count
	}
}

/// Verify a run of consecutive entries. `prev` is the hash before the first
/// one (`GENESIS` when starting from the beginning).
pub fn verify_chain<'a>(
	prev: &str,
	entries: impl IntoIterator<Item = &'a AuditEntry>,
) -> Result<(), ChainBreak> {
	let mut verifier = ChainVerifier::new(prev);
	for entry in entries {
		verifier.push(entry)?;
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	fn chain(n: u64) -> Vec<AuditEntry> {
		let mut prev = GENESIS.to_owned();
		(1..=n)
			.map(|seq| {
				let entry = AuditEvent::new(
					Actor::Owner,
					"query",
					"health.heart_rate",
					Outcome::Allowed {
						records: seq,
						bytes: 10,
					},
				)
				.meta(
					Some("answering the owner's sleep question"),
					Some(QuestionId::new()),
					Some("claude-opus-5-5"),
				)
				.seal(seq, Timestamp::UNIX_EPOCH, &prev);
				prev.clone_from(&entry.hash);
				entry
			})
			.collect()
	}

	#[test]
	fn an_untouched_chain_verifies() {
		let entries = chain(5);
		assert_eq!(verify_chain(GENESIS, &entries), Ok(()));
		assert!(entries.iter().all(|e| e.purpose.is_some()));
	}

	#[test]
	fn entries_written_before_purposes_still_verify() {
		// An entry sealed without a purpose serialises exactly as entries
		// written before purposes existed: no purpose, question, or model
		// key at all. It must load and keep its hash.
		let entry = AuditEvent::new(
			Actor::System,
			"query",
			"health.heart_rate",
			Outcome::Allowed {
				records: 0,
				bytes: 0,
			},
		)
		.seal(1, Timestamp::UNIX_EPOCH, GENESIS);
		let json = serde_json::to_string(&entry).unwrap();
		assert!(
			!json.contains("purpose") && !json.contains("question") && !json.contains("\"model\"")
		);
		let back: AuditEntry = serde_json::from_str(&json).unwrap();
		assert_eq!(back.purpose, None);
		assert_eq!(back.question, None);
		assert_eq!(back.model, None);
		assert_eq!(back.compute_hash(), entry.hash);
	}

	#[test]
	fn detects_edits_removals_and_reordering() {
		let mut edited = chain(5);
		edited[2].outcome = Outcome::Allowed {
			records: 0,
			bytes: 0,
		};
		assert_eq!(verify_chain(GENESIS, &edited), Err(ChainBreak::Altered(3)));

		let mut purpose_edited = chain(5);
		purpose_edited[2].purpose = Some("no reason at all".into());
		assert_eq!(
			verify_chain(GENESIS, &purpose_edited),
			Err(ChainBreak::Altered(3))
		);

		let mut removed = chain(5);
		removed.remove(2);
		assert_eq!(verify_chain(GENESIS, &removed), Err(ChainBreak::Gap(4)));

		let mut rehashed = chain(5);
		rehashed[2].target = "screen.frame".into();
		rehashed[2].hash = rehashed[2].compute_hash();
		assert_eq!(
			verify_chain(GENESIS, &rehashed),
			Err(ChainBreak::Unlinked(4))
		);
	}
}
