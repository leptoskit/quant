use jiff::Timestamp;
use quant_access::AgentIdentity;
use quant_access::Grant;
use quant_access::Scopes;
use quant_access::audit::Actor;
use quant_access::audit::AuditEvent;
use quant_access::audit::Outcome;
use quant_access::auth::PublicKey;
use quant_core::ClientId;
use quant_core::GrantId;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use rusqlite::Row;
use rusqlite::TransactionBehavior;
use rusqlite::params;
use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;

use crate::Result;
use crate::Store;
use crate::StoreError;
use crate::audit::append_audit;
use crate::from_micros;
use crate::micros;

/// What sort of client this is, shown to the owner when approving.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
	/// An AI agent, usually through the MCP server.
	Agent,
	/// The `quant` command line.
	Cli,
	/// A capturing device: a phone, a watch bridge, custom hardware.
	Device,
	/// The Quant app.
	App,
}

impl ClientKind {
	fn as_str(self) -> &'static str {
		match self {
			ClientKind::Agent => "agent",
			ClientKind::Cli => "cli",
			ClientKind::Device => "device",
			ClientKind::App => "app",
		}
	}

	fn parse(s: &str) -> Result<Self> {
		match s {
			"agent" => Ok(ClientKind::Agent),
			"cli" => Ok(ClientKind::Cli),
			"device" => Ok(ClientKind::Device),
			"app" => Ok(ClientKind::App),
			_ => Err(StoreError::Corrupt("client kind")),
		}
	}
}

/// Where a client stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientStatus {
	/// Asked to pair; waiting for the owner.
	Pending,
	/// Approved, with a grant.
	Active,
	/// Refused or revoked. Its key can never pair again.
	Revoked,
}

impl ClientStatus {
	fn as_str(self) -> &'static str {
		match self {
			ClientStatus::Pending => "pending",
			ClientStatus::Active => "active",
			ClientStatus::Revoked => "revoked",
		}
	}

	fn parse(s: &str) -> Result<Self> {
		match s {
			"pending" => Ok(ClientStatus::Pending),
			"active" => Ok(ClientStatus::Active),
			"revoked" => Ok(ClientStatus::Revoked),
			_ => Err(StoreError::Corrupt("client status")),
		}
	}
}

/// A client known to the vault.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Client {
	/// Its id.
	pub id: ClientId,
	/// The name it gave, such as "Claude Code".
	pub name: String,
	/// What sort of client.
	pub kind: ClientKind,
	/// What it said it was, when an agent paired.
	pub agent: Option<AgentIdentity>,
	/// Its public signing key.
	pub public_key: PublicKey,
	/// Where it stands.
	pub status: ClientStatus,
	/// Scopes it asked for when pairing.
	pub requested: Scopes,
	/// When it asked.
	pub created_at: Timestamp,
	/// When it last made a request.
	pub last_seen: Option<Timestamp>,
}

impl Client {
	/// The code the owner compares when approving.
	pub fn pairing_code(&self) -> String {
		self.public_key.pairing_code()
	}
}

fn client_from_row(row: &Row<'_>) -> rusqlite::Result<Result<Client>> {
	let id = row.get_ref(0)?.as_blob()?;
	let name: String = row.get(1)?;
	let kind = row.get_ref(2)?.as_str()?;
	let key = row.get_ref(3)?.as_str()?;
	let status = row.get_ref(4)?.as_str()?;
	let requested = row.get_ref(5)?.as_str()?;
	let created: i64 = row.get(6)?;
	let seen: Option<i64> = row.get(7)?;
	let agent = row.get_ref(8)?.as_str_or_null()?;
	Ok((|| {
		Ok(Client {
			id: ClientId(Uuid::from_slice(id).map_err(|_| StoreError::Corrupt("client id"))?),
			name,
			kind: ClientKind::parse(kind)?,
			agent: agent
				.map(serde_json::from_str)
				.transpose()
				.map_err(|_| StoreError::Corrupt("client agent identity"))?,
			public_key: key.parse().map_err(|_| StoreError::Corrupt("client key"))?,
			status: ClientStatus::parse(status)?,
			requested: serde_json::from_str(requested)?,
			created_at: from_micros(created)?,
			last_seen: seen.map(from_micros).transpose()?,
		})
	})())
}

const CLIENT_COLUMNS: &str =
	"id, name, kind, public_key, status, requested, created_us, last_seen_us, agent";

/// A client by id on `conn`, so a caller already holding a transaction can
/// read it without taking the store lock again.
pub(crate) fn client_at(conn: &rusqlite::Connection, id: ClientId) -> Result<Option<Client>> {
	conn.prepare_cached(&format!(
		"SELECT {CLIENT_COLUMNS} FROM clients WHERE id = ?1"
	))?
	.query_row([id.0.as_bytes().as_slice()], client_from_row)
	.optional()?
	.transpose()
}

fn client_by_key_at(conn: &Connection, key: &PublicKey) -> Result<Option<Client>> {
	conn.prepare_cached(&format!(
		"SELECT {CLIENT_COLUMNS} FROM clients WHERE public_key = ?1"
	))?
	.query_row([key.to_string()], client_from_row)
	.optional()?
	.transpose()
}

/// The live grant a client holds on `conn`, if any. The same read as
/// [`Store::active_grant`], usable inside an open transaction.
pub(crate) fn active_grant_at(
	conn: &rusqlite::Connection,
	client: ClientId,
) -> Result<Option<Grant>> {
	let mut stmt = conn.prepare_cached(
		"SELECT body FROM grants WHERE client = ?1 AND revoked = 0 ORDER BY rowid DESC LIMIT 1",
	)?;
	let mut rows = stmt.query([client.0.as_bytes().as_slice()])?;
	let Some(row) = rows.next()? else {
		return Ok(None);
	};
	Ok(Some(serde_json::from_str(row.get_ref(0)?.as_str()?)?))
}

/// Most clients that may wait for approval at once, so an unauthenticated
/// caller cannot flood the owner's list.
pub const MAX_PENDING: usize = 16;

impl Store {
	/// Record a pairing request. Asking again with the same key returns the
	/// existing client unchanged. `agent` is what an agent said it was; it
	/// must be `Some` for agents and is refused for everyone else.
	pub fn register_client(
		&self,
		name: &str,
		kind: ClientKind,
		public_key: PublicKey,
		requested: &Scopes,
		agent: Option<&AgentIdentity>,
	) -> Result<Client> {
		self.register_client_inner(name, kind, public_key, requested, agent, false)
	}

	/// Record a pairing request and its audit event together. A known key
	/// returns the existing client unchanged and adds no event. This uses the
	/// same registration rules as [`Store::register_client`].
	pub fn request_pairing(
		&self,
		name: &str,
		kind: ClientKind,
		public_key: PublicKey,
		requested: &Scopes,
		agent: Option<&AgentIdentity>,
	) -> Result<Client> {
		self.register_client_inner(name, kind, public_key, requested, agent, true)
	}

	fn register_client_inner(
		&self,
		name: &str,
		kind: ClientKind,
		public_key: PublicKey,
		requested: &Scopes,
		agent: Option<&AgentIdentity>,
		audit_request: bool,
	) -> Result<Client> {
		let now = Timestamp::now();
		if let Some(existing) = self.client_by_key(&public_key)? {
			return Ok(existing);
		}

		let mut conn = self.conn();
		// Recheck a missing key and the cap after taking SQLite's write lock.
		let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
		if let Some(existing) = client_by_key_at(&tx, &public_key)? {
			return Ok(existing);
		}

		let pending: i64 = tx
			.prepare_cached("SELECT count(*) FROM clients WHERE status = 'pending'")?
			.query_row([], |r| r.get(0))?;
		if usize::try_from(pending).unwrap_or(usize::MAX) >= MAX_PENDING {
			return Err(StoreError::Invalid(
				"too many pairing requests are waiting".into(),
			));
		}
		let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
		let agent = match (kind, agent) {
			(ClientKind::Agent, Some(agent)) => Some(agent.sanitised()),
			(ClientKind::Agent, None) => {
				return Err(StoreError::Invalid(
					"an agent must say what it is: product, vendor, model, version, and host \
					 belong in the pairing request"
						.into(),
				));
			}
			(_, None) => None,
			(_, Some(_)) => {
				return Err(StoreError::Invalid(
					"only agents pair with an agent identity".into(),
				));
			}
		};
		let client = Client {
			id: ClientId::new(),
			name,
			kind,
			agent,
			public_key,
			status: ClientStatus::Pending,
			requested: requested.clone(),
			// Return the same timestamp on first registration and readback.
			created_at: from_micros(micros(now))?,
			last_seen: None,
		};
		tx.prepare_cached(&format!(
			"INSERT INTO clients ({CLIENT_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8)"
		))?
		.execute(params![
			client.id.0.as_bytes().as_slice(),
			client.name,
			client.kind.as_str(),
			client.public_key.to_string(),
			client.status.as_str(),
			serde_json::to_string(&client.requested)?,
			micros(client.created_at),
			client
				.agent
				.as_ref()
				.map(serde_json::to_string)
				.transpose()?,
		])?;

		if audit_request {
			append_audit(&tx, pairing_request_audit(&client))?;
		}

		tx.commit()?;
		self.bump_access_epoch();

		Ok(client)
	}

	/// A client by id.
	pub fn client(&self, id: ClientId) -> Result<Option<Client>> {
		self.read_conn()
			.prepare_cached(&format!(
				"SELECT {CLIENT_COLUMNS} FROM clients WHERE id = ?1"
			))?
			.query_row([id.0.as_bytes().as_slice()], client_from_row)
			.optional()?
			.transpose()
	}

	/// A client by public key.
	pub fn client_by_key(&self, key: &PublicKey) -> Result<Option<Client>> {
		client_by_key_at(&self.read_conn(), key)
	}

	/// Every client, newest first.
	pub fn clients(&self) -> Result<Vec<Client>> {
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached(&format!(
			"SELECT {CLIENT_COLUMNS} FROM clients ORDER BY created_us DESC"
		))?;
		let rows = statement.query_map([], client_from_row)?;
		rows.map(|row| row?).collect()
	}

	/// Count `(pending, active)` clients directly in SQL without loading rows.
	pub fn client_status_counts(&self) -> Result<(usize, usize)> {
		let (pending, active) = self
			.read_conn()
			.prepare_cached(
				"SELECT
					coalesce(sum(CASE WHEN status = 'pending' THEN 1 ELSE 0 END), 0),
					coalesce(sum(CASE WHEN status = 'active' THEN 1 ELSE 0 END), 0)
				 FROM clients",
			)?
			.query_row([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
		Ok((
			usize::try_from(pending).unwrap_or(0),
			usize::try_from(active).unwrap_or(0),
		))
	}

	/// Find a pending client by the start of its id or by its pairing code.
	pub fn find_pending(&self, needle: &str) -> Result<Option<Client>> {
		let needle = needle.trim().to_ascii_uppercase();
		let needle_compact = needle.replace('-', "");
		let conn = self.read_conn();
		let mut stmt = conn.prepare_cached(&format!(
			"SELECT {CLIENT_COLUMNS} FROM clients WHERE status = 'pending' ORDER BY created_us \
			 DESC"
		))?;
		let rows = stmt.query_map([], client_from_row)?;
		for row in rows {
			let client = row??;
			let code = client.pairing_code();
			if code == needle
				|| code.replace('-', "") == needle_compact
				|| client
					.id
					.to_string()
					.to_ascii_uppercase()
					.starts_with(&needle)
			{
				return Ok(Some(client));
			}
		}
		Ok(None)
	}

	/// Change a client's status.
	pub fn set_client_status(&self, id: ClientId, status: ClientStatus) -> Result<()> {
		let changed = self
			.conn()
			.prepare_cached("UPDATE clients SET status = ?2 WHERE id = ?1")?
			.execute(params![id.0.as_bytes().as_slice(), status.as_str()])?;
		if changed == 0 {
			Err(StoreError::NotFound)
		} else {
			self.bump_access_epoch();
			Ok(())
		}
	}

	/// Note that a client just made a request.
	pub fn touch_client(&self, id: ClientId) -> Result<()> {
		self.conn()
			.prepare_cached("UPDATE clients SET last_seen_us = ?2 WHERE id = ?1")?
			.execute(params![
				id.0.as_bytes().as_slice(),
				micros(Timestamp::now())
			])?;
		Ok(())
	}

	/// Activate a client with `grant`, revoking any grant it held before.
	pub fn approve(&self, grant: &Grant) -> Result<()> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let client = grant.client.0.as_bytes().as_slice();
		let revoked_at = serde_json::to_value(Timestamp::now())?;
		let previous: Vec<(Vec<u8>, String)> = {
			let mut statement =
				tx.prepare_cached("SELECT id, body FROM grants WHERE client = ?1 AND revoked = 0")?;
			let rows = statement.query_map([client], |r| Ok((r.get(0)?, r.get(1)?)))?;
			rows.collect::<rusqlite::Result<_>>()?
		};
		for (id, body) in previous {
			let mut old: serde_json::Value = serde_json::from_str(&body)?;
			old["revoked_at"] = revoked_at.clone();
			tx.prepare_cached("UPDATE grants SET revoked = 1, body = ?2 WHERE id = ?1")?
				.execute(params![id, serde_json::to_string(&old)?])?;
		}
		tx.prepare_cached("INSERT INTO grants (id, client, body, revoked) VALUES (?1, ?2, ?3, 0)")?
			.execute(params![
				grant.id.0.as_bytes().as_slice(),
				client,
				serde_json::to_string(grant)?
			])?;
		let changed = tx
			.prepare_cached("UPDATE clients SET status = 'active' WHERE id = ?1")?
			.execute([client])?;
		if changed == 0 {
			return Err(StoreError::NotFound);
		}
		// Re-approving without the explicit companion permission withdraws
		// any open messages the client left waiting. Read and write scopes
		// never restore it.
		if !grant.scopes.can_companion() {
			tx.prepare_cached(
				"UPDATE companion_messages SET status = 'abandoned'
				 WHERE status = 'open' AND requester = ?1",
			)?
			.execute([client])?;
		}
		tx.commit()?;
		self.bump_access_epoch();
		Ok(())
	}

	/// The live grant a client holds, if any.
	pub fn active_grant(&self, client: ClientId) -> Result<Option<Grant>> {
		active_grant_at(&self.read_conn(), client)
	}

	/// Map of every client's latest live grant in one query (avoids N+1 lookups
	/// in `GET /v1/owner/clients`).
	pub fn active_grants_map(&self) -> Result<std::collections::HashMap<ClientId, Grant>> {
		let conn = self.read_conn();
		let mut stmt = conn.prepare_cached(
			"SELECT client, body FROM grants WHERE revoked = 0 ORDER BY rowid ASC",
		)?;
		let mut rows = stmt.query([])?;
		let mut out = std::collections::HashMap::new();
		while let Some(row) = rows.next()? {
			let client = ClientId(
				Uuid::from_slice(row.get_ref(0)?.as_blob()?)
					.map_err(|_| StoreError::Corrupt("client id"))?,
			);
			let grant: Grant = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
			out.insert(client, grant);
		}
		Ok(out)
	}

	/// Every grant, live and revoked, newest first.
	pub fn grants(&self) -> Result<Vec<Grant>> {
		let conn = self.read_conn();
		let mut statement = conn.prepare_cached("SELECT body FROM grants ORDER BY rowid DESC")?;
		let mut rows = statement.query([])?;
		let mut out = Vec::new();
		while let Some(row) = rows.next()? {
			out.push(serde_json::from_str(row.get_ref(0)?.as_str()?)?);
		}
		Ok(out)
	}

	/// Replace a grant's terms (its scopes, limits, lookback, or expiry).
	pub fn update_grant(&self, grant: &Grant) -> Result<()> {
		let changed = self
			.conn()
			.prepare_cached("UPDATE grants SET body = ?2 WHERE id = ?1 AND revoked = 0")?
			.execute(params![
				grant.id.0.as_bytes().as_slice(),
				serde_json::to_string(grant)?
			])?;
		if changed == 0 {
			Err(StoreError::NotFound)
		} else {
			self.bump_access_epoch();
			Ok(())
		}
	}

	/// Revoke a grant and the client holding it.
	pub fn revoke_grant(&self, id: GrantId) -> Result<Grant> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let body: String = tx
			.prepare_cached("SELECT body FROM grants WHERE id = ?1")?
			.query_row([id.0.as_bytes().as_slice()], |r| r.get(0))
			.optional()?
			.ok_or(StoreError::NotFound)?;
		let mut grant: Grant = serde_json::from_str(&body)?;
		if grant.revoked_at.is_none() {
			grant.revoked_at = Some(Timestamp::now());
			grant.epoch += 1;
		}
		tx.prepare_cached("UPDATE grants SET revoked = 1, body = ?2 WHERE id = ?1")?
			.execute(params![
				id.0.as_bytes().as_slice(),
				serde_json::to_string(&grant)?
			])?;
		tx.prepare_cached("UPDATE clients SET status = 'revoked' WHERE id = ?1")?
			.execute([grant.client.0.as_bytes().as_slice()])?;
		// Revoking either side of a conversation closes its unanswered
		// messages: the requester can no longer read a reply, and the agent
		// should not answer into a revoked grant.
		tx.prepare_cached(
			"UPDATE companion_messages SET status = 'abandoned'
			 WHERE status = 'open' AND (requester = ?1 OR recipient = ?1)",
		)?
		.execute([grant.client.0.as_bytes().as_slice()])?;
		tx.commit()?;
		self.bump_access_epoch();
		Ok(grant)
	}
}

fn pairing_request_audit(client: &Client) -> AuditEvent {
	AuditEvent::new(
		Actor::Unknown {
			claimed: Some(client.name.clone()),
		},
		"pair.request",
		client.id.to_string(),
		Outcome::Allowed {
			records: 0,
			bytes: 0,
		},
	)
	.detail(serde_json::json!({
		"scopes": client.requested.to_strings(),
		"code": client.pairing_code(),
		"agent": client.agent.as_ref().map(|agent| serde_json::json!({
			"product": agent.product,
			"vendor": agent.vendor,
			"model": agent.model,
			"version": agent.version,
			"host": agent.host,
			"operator": agent.operator,
		})),
	}))
}

#[cfg(test)]
mod tests {
	use std::sync::Barrier;
	use std::thread;

	use quant_access::AgentIdentity;
	use quant_access::auth::ClientKey;

	use super::*;
	use crate::test_support::store;

	fn agent() -> AgentIdentity {
		AgentIdentity {
			product: "Claude Code".into(),
			vendor: "Anthropic".into(),
			model: "claude-opus-5-5".into(),
			version: "2.1.0".into(),
			host: "mini".into(),
			operator: None,
		}
	}

	#[test]
	fn pairing_is_idempotent_per_key() {
		let store = store();
		let key = ClientKey::generate().public();
		let scopes = Scopes::parse(["health:summary"]).unwrap();
		let a = store
			.register_client("Claude", ClientKind::Agent, key, &scopes, Some(&agent()))
			.unwrap();
		let b = store
			.register_client(
				"Other name",
				ClientKind::Agent,
				key,
				&scopes,
				Some(&agent()),
			)
			.unwrap();
		assert_eq!(a, b);
		assert_eq!(store.client(a.id).unwrap().as_ref(), Some(&a));
		assert_eq!(a.status, ClientStatus::Pending);
		assert_eq!(
			a.agent.as_ref().map(AgentIdentity::summary),
			Some("Claude Code (Anthropic) claude-opus-5-5 2.1.0 on mini".to_owned())
		);
		assert_eq!(
			store.find_pending(&a.pairing_code()).unwrap(),
			Some(a.clone())
		);
		assert_eq!(
			store
				.find_pending(&a.pairing_code().replace('-', "").to_lowercase())
				.unwrap(),
			Some(a)
		);
	}

	#[test]
	fn agents_pair_with_an_identity_or_are_refused() {
		let store = store();
		let scopes = Scopes::default();
		assert!(matches!(
			store.register_client(
				"Bare",
				ClientKind::Agent,
				ClientKey::generate().public(),
				&scopes,
				None
			),
			Err(StoreError::Invalid(_))
		));
		// The identity is stored cleaned and read back.
		let mut noisy = agent();
		noisy.product = " Claude\u{7}Code ".into();
		let client = store
			.register_client(
				"Claude",
				ClientKind::Agent,
				ClientKey::generate().public(),
				&scopes,
				Some(&noisy),
			)
			.unwrap();
		let back = store.client(client.id).unwrap().unwrap();
		assert_eq!(back.agent.as_ref().unwrap().product, "ClaudeCode");
		// Non-agents may not wear one.
		assert!(matches!(
			store.register_client(
				"CLI",
				ClientKind::Cli,
				ClientKey::generate().public(),
				&scopes,
				Some(&agent())
			),
			Err(StoreError::Invalid(_))
		));
	}

	#[test]
	fn concurrent_distinct_keys_respect_the_pending_cap() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("quant.db");
		let key = quant_crypto::VaultKey::generate();
		let store = Store::open(&path, &key).unwrap();
		let other = Store::open(&path, &key).unwrap();
		for _ in 0..MAX_PENDING - 1 {
			store
				.register_client(
					"x",
					ClientKind::Cli,
					ClientKey::generate().public(),
					&Scopes::default(),
					None,
				)
				.unwrap();
		}

		let attempts = 8;
		let start = Barrier::new(attempts);
		let admitted = thread::scope(|scope| {
			let requests: Vec<_> = [&store, &other]
				.into_iter()
				.cycle()
				.take(attempts)
				.map(|store| {
					let start = &start;
					scope.spawn(move || {
						let key = ClientKey::generate().public();
						start.wait();
						store.register_client("x", ClientKind::Cli, key, &Scopes::default(), None)
					})
				})
				.collect();

			requests
				.into_iter()
				.filter_map(|request| {
					match request.join().unwrap() {
						Ok(client) => Some(client),
						Err(StoreError::Invalid(message)) => {
							assert_eq!(message, "too many pairing requests are waiting");
							None
						}
						Err(error) => panic!("unexpected registration error: {error}"),
					}
				})
				.collect::<Vec<_>>()
		});

		assert_eq!(admitted.len(), 1);
		assert_eq!(store.client_status_counts().unwrap(), (MAX_PENDING, 0));
		let client = &admitted[0];
		let retry = store
			.register_client(
				"retry",
				ClientKind::Cli,
				client.public_key,
				&Scopes::default(),
				None,
			)
			.unwrap();
		assert_eq!(&retry, client);
	}

	#[test]
	fn a_pairing_rolls_back_if_its_audit_event_fails() {
		let store = store();
		let key = ClientKey::generate().public();
		let event = || AuditEvent::new(Actor::System, "test", "", Outcome::Failed);
		store.audit(event()).unwrap();
		store
			.conn()
			.execute_batch(
				"CREATE TEMP TRIGGER reject_pairing_audit BEFORE INSERT ON audit
				 WHEN NEW.action = 'pair.request'
				 BEGIN SELECT RAISE(ABORT, 'synthetic audit failure'); END;",
			)
			.unwrap();

		let pair = || {
			store.request_pairing(
				"Test device",
				ClientKind::Device,
				key,
				&Scopes::default(),
				None,
			)
		};
		assert!(matches!(pair(), Err(StoreError::Sqlite(_))));
		assert_eq!(store.client_by_key(&key).unwrap(), None);
		assert_eq!(store.access_epoch(), 0);
		assert_eq!(store.verify_audit().unwrap(), Ok(1));

		store
			.conn()
			.execute_batch("DROP TRIGGER reject_pairing_audit")
			.unwrap();
		let client = pair().unwrap();
		assert_eq!(pair().unwrap(), client);
		assert_eq!(store.access_epoch(), 1);
		let entry = store.audit_tail(1).unwrap().pop().unwrap();
		assert_eq!(entry.action, "pair.request");
		assert_eq!(entry.target, client.id.to_string());
		store.audit(event()).unwrap();
		assert_eq!(store.verify_audit().unwrap(), Ok(3));
	}

	#[test]
	fn approving_replaces_the_previous_grant_and_revoking_disables_the_client() {
		let store = store();
		let client = store
			.register_client(
				"Claude",
				ClientKind::Agent,
				ClientKey::generate().public(),
				&Scopes::default(),
				Some(&agent()),
			)
			.unwrap();
		let first = Grant::new(
			client.id,
			"first",
			Scopes::parse(["health:summary"]).unwrap(),
		);
		store.approve(&first).unwrap();
		assert_eq!(
			store.client(client.id).unwrap().unwrap().status,
			ClientStatus::Active
		);

		let second = Grant::new(client.id, "second", Scopes::parse(["*:read"]).unwrap());
		store.approve(&second).unwrap();
		assert_eq!(
			store.active_grant(client.id).unwrap().unwrap().id,
			second.id
		);
		let all = store.grants().unwrap();
		assert_eq!(all.len(), 2);
		assert!(
			all.iter()
				.find(|g| g.id == first.id)
				.unwrap()
				.revoked_at
				.is_some()
		);

		let revoked = store.revoke_grant(second.id).unwrap();
		assert!(revoked.revoked_at.is_some());
		assert_eq!(revoked.epoch, second.epoch + 1);
		assert_eq!(store.active_grant(client.id).unwrap(), None);
		assert_eq!(
			store.client(client.id).unwrap().unwrap().status,
			ClientStatus::Revoked
		);
	}
}
