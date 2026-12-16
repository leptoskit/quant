//! Talk to a Quant daemon.
//!
//! A [`Client`] holds an [`Identity`]: a client id and a private signing key
//! that never leaves this machine. Every request is signed with it. Pair a
//! new identity with [`Client::pair`], have the owner approve it, then query
//! within the grant they chose. Owner actions go through an [`OwnerSession`]
//! opened with the passphrase, or with an enrolled owner device whose
//! hardware key signs the unlock challenge.

mod identity;
mod pinned;
mod transport;
pub use pinned::parse_fingerprint;
pub mod when;

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use flate2::Compression;
use flate2::write::GzEncoder;
use hyper::Method;
use hyper::StatusCode;
pub use identity::*;
use jiff::Timestamp;
use quant_access::AgentIdentity;
use quant_access::Grant;
use quant_access::auth::RequestMeta;
use quant_api::ApiError;
use quant_api::ApproveRequest;
use quant_api::Audit;
use quant_api::AuditRequest;
use quant_api::CaptureState;
use quant_api::ClaimActionRequest;
use quant_api::ClaimCorrectRequest;
use quant_api::ClaimListRequest;
use quant_api::ClientKind;
use quant_api::ClientView;
use quant_api::CompanionAgent;
use quant_api::CompanionAnswer;
use quant_api::CompanionMessageId;
use quant_api::CompanionMessageView;
use quant_api::CompanionSend;
use quant_api::Context;
use quant_api::ContextRequest;
use quant_api::DenyRequest;
use quant_api::DeviceUnlockRequest;
use quant_api::Durations;
use quant_api::DurationsRequest;
use quant_api::EnrolDeviceRequest;
use quant_api::ForgetRequest;
use quant_api::Hello;
use quant_api::History;
use quant_api::HistoryRequest;
use quant_api::IngestRecords;
use quant_api::IngestSeries;
use quant_api::Ingested;
use quant_api::Me;
use quant_api::Overview;
use quant_api::OverviewRequest;
use quant_api::OwnerChallenge;
use quant_api::OwnerClaimRequest;
use quant_api::OwnerDeviceView;
use quant_api::PairRequest;
use quant_api::PairResponse;
use quant_api::ProfileClaims;
use quant_api::ProposeRequest;
use quant_api::Proposed;
use quant_api::PurgeRequest;
use quant_api::Purged;
use quant_api::QuestionAnswer;
use quant_api::QuestionListRequest;
use quant_api::QuestionOpen;
use quant_api::QuestionOpened;
use quant_api::QuestionTrail;
use quant_api::QuestionTrailRequest;
use quant_api::QuestionView;
use quant_api::Records;
use quant_api::RecordsRequest;
use quant_api::RenameClip;
use quant_api::RevokeDeviceRequest;
use quant_api::RevokeRequest;
use quant_api::SaveAudio;
use quant_api::SavedClip;
use quant_api::Series;
use quant_api::SeriesRequest;
use quant_api::Status;
use quant_api::StreamAccess;
use quant_api::UnlockRequest;
use quant_api::routes;
use quant_core::Claim;
use quant_core::ClientId;
use quant_core::MediaRef;
use quant_core::OwnerDeviceId;
use quant_core::QuestionId;
use quant_core::StreamId;
use quant_core::StreamSpec;
use serde::Serialize;
use serde::de::DeserializeOwned;
use transport::TransportPool;
use transport::WireRequest;

/// Why a client is reading: the purpose, the question a read serves, and
/// the model running the session. Agents must send a purpose on every
/// read; it travels in signed headers the daemon audits.
pub type Purpose = RequestMeta;

/// Where the daemon listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
	/// A Unix socket path.
	Unix(PathBuf),
	/// `host:port` over plain TCP (loopback only; requests are signed but
	/// not encrypted).
	Tcp(String),
	/// `host:port` over TLS, trusting only the certificate with this
	/// SHA-256 fingerprint.
	Tls {
		/// `host:port`.
		address: String,
		/// The pinned certificate fingerprint.
		fingerprint: [u8; 32],
	},
	/// Through a relay: TLS to the daemon inside a WebSocket, with the same
	/// pinned fingerprint. When `address` is set it is tried first, with a
	/// short connect timeout, so clients on the LAN never pay the relay's
	/// latency.
	Relay {
		/// The relay, `wss://host[:port]`.
		url: String,
		/// The daemon's rendezvous id.
		rid: String,
		/// The pinned certificate fingerprint.
		fingerprint: [u8; 32],
		/// A direct `host:port` to try first.
		address: Option<String>,
	},
}

impl Endpoint {
	/// Parse `unix:/path`, `tcp://host:port`, `tls://host:port#<hex
	/// fingerprint>`, `relay://host[:port]/<rid>#<hex fingerprint>`, a
	/// `quant://link?…` pairing link, a bare path, or a bare `host:port`.
	pub fn parse(s: &str) -> Result<Self, String> {
		if let Some(rest) = s.strip_prefix("quant://link") {
			return parse_link(s, rest.starts_with('?') || rest.is_empty());
		}
		if let Some(rest) = s.strip_prefix("relay://") {
			let (base, fingerprint) = rest
				.split_once('#')
				.ok_or("a relay:// address needs #<certificate fingerprint>")?;
			let fingerprint =
				parse_fingerprint(fingerprint).ok_or("bad certificate fingerprint")?;
			let (authority, rid) = base
				.rsplit_once('/')
				.ok_or("a relay:// address needs /<rendezvous id>")?;
			let url = quant_relay::RelayUrl::parse(&format!("wss://{authority}"))
				.map_err(|error| error.to_string())?;
			return Ok(Endpoint::Relay {
				url: url.to_string(),
				rid: rid.to_owned(),
				fingerprint,
				address: None,
			});
		}
		if let Some(rest) = s.strip_prefix("tls://") {
			let (address, fingerprint) = rest
				.split_once('#')
				.ok_or("a tls:// address needs #<certificate fingerprint>")?;
			let fingerprint =
				parse_fingerprint(fingerprint).ok_or("bad certificate fingerprint")?;
			return Ok(Endpoint::Tls {
				address: address.to_owned(),
				fingerprint,
			});
		}
		if let Some(address) = s.strip_prefix("tcp://") {
			return Ok(Endpoint::Tcp(address.to_owned()));
		}
		if let Some(path) = s.strip_prefix("unix:") {
			return Ok(Endpoint::Unix(path.into()));
		}
		if s.contains('/') {
			return Ok(Endpoint::Unix(s.into()));
		}
		Ok(Endpoint::Tcp(s.to_owned()))
	}
}

/// A `quant://link?…` pairing link, as `quant link` prints it.
fn parse_link(text: &str, shaped: bool) -> Result<Endpoint, String> {
	if !shaped {
		return Err("not a quant:// link".into());
	}
	let link = quant_relay::link::Link::parse(text).map_err(|error| error.to_string())?;
	let fingerprint = parse_fingerprint(
		link.fp
			.as_deref()
			.ok_or("the link has no fp=<fingerprint> parameter")?,
	)
	.ok_or("bad certificate fingerprint")?;
	if link.has_relay() {
		return Ok(Endpoint::Relay {
			url: link.relay.expect("has_relay checked"),
			rid: link.rid.expect("has_relay checked"),
			fingerprint,
			address: link.addr,
		});
	}
	let address = link
		.addr
		.ok_or("the link has no addr=<host:port> parameter")?;
	Ok(Endpoint::Tls {
		address,
		fingerprint,
	})
}

/// A failed call.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
	/// The daemon answered with an error.
	#[error("{} ({status}): {}", .error.code, .error.message)]
	Api {
		/// HTTP status.
		status: u16,
		/// The error body.
		error: ApiError,
	},
	/// The daemon could not be reached.
	#[error("cannot reach quantd at {endpoint}: {source}")]
	Unreachable {
		/// Where we tried.
		endpoint: String,
		/// Why.
		source: std::io::Error,
	},
	/// HTTP failed.
	#[error("http: {0}")]
	Http(String),
	/// The answer did not decode.
	#[error("decode: {0}")]
	Decode(#[from] serde_json::Error),
	/// This client has not paired yet.
	#[error("this identity has not paired with a vault; run `quant pair` first")]
	NotPaired,
}

impl ClientError {
	/// The API error code, if the daemon answered with one.
	pub fn code(&self) -> Option<&str> {
		match self {
			ClientError::Api { error, .. } => Some(&error.code),
			_ => None,
		}
	}
}

type Result<T, E = ClientError> = std::result::Result<T, E>;

/// Minimum request body size before compressing with fast gzip.
const GZIP_REQUEST_MIN_BYTES: usize = 512;

fn maybe_compress(body: Vec<u8>, compressible: bool) -> (Vec<u8>, bool) {
	if !compressible || body.len() < GZIP_REQUEST_MIN_BYTES {
		return (body, false);
	}
	let mut encoder = GzEncoder::new(Vec::with_capacity(body.len() / 2), Compression::fast());
	if encoder.write_all(&body).is_ok()
		&& let Ok(compressed) = encoder.finish()
		&& compressed.len() < body.len()
	{
		return (compressed, true);
	}
	(body, false)
}

fn decode<T: DeserializeOwned>(status: StatusCode, body: &[u8]) -> Result<T> {
	if status.is_success() {
		return Ok(serde_json::from_slice(body)?);
	}
	let error = serde_json::from_slice(body).unwrap_or_else(|_| {
		ApiError {
			code: "http".into(),
			message: String::from_utf8_lossy(body).into_owned(),
		}
	});
	Err(ClientError::Api {
		status: status.as_u16(),
		error,
	})
}

/// A signing client with a shared HTTP/2 + HTTP/1.1 keep-alive connection pool.
#[derive(Clone, Debug)]
pub struct Client {
	pool: Arc<TransportPool>,
	identity: Identity,
}

impl Client {
	/// A client for `endpoint` using `identity`.
	pub fn new(endpoint: Endpoint, identity: Identity) -> Self {
		Self {
			pool: Arc::new(TransportPool::new(endpoint)),
			identity,
		}
	}

	/// The identity in use.
	pub fn identity(&self) -> &Identity {
		&self.identity
	}

	/// The endpoint in use.
	pub fn endpoint(&self) -> &Endpoint {
		self.pool.endpoint()
	}

	#[allow(clippy::too_many_arguments)]
	async fn signed_typed(
		&self,
		method: Method,
		path: &str,
		body: Vec<u8>,
		content_type: Option<&str>,
		accept: Option<&str>,
		compressible_body: bool,
		accept_gzip: bool,
		meta: &RequestMeta,
	) -> Result<(StatusCode, Option<String>, Bytes)> {
		let client = self.identity.client.ok_or(ClientError::NotPaired)?;
		let (wire_body, gzipped) = maybe_compress(body, compressible_body);
		let signed = self.identity.key().sign(
			client,
			method.as_str(),
			path,
			&wire_body,
			Timestamp::now(),
			meta,
		);
		let mut headers = Vec::with_capacity(12);
		if let Some(ct) = content_type {
			headers.push(("content-type".to_owned(), ct.to_owned()));
		}
		if gzipped {
			headers.push(("content-encoding".to_owned(), "gzip".to_owned()));
		}
		if accept_gzip {
			headers.push(("accept-encoding".to_owned(), "gzip".to_owned()));
		}
		if let Some(accept) = accept {
			headers.push(("accept".to_owned(), accept.to_owned()));
		}
		for (name, value) in signed.pairs() {
			headers.push((name.to_owned(), value));
		}
		let req = WireRequest {
			method,
			path: path.to_owned(),
			headers,
			body: Bytes::from(wire_body),
		};
		self.pool.send_typed(&req).await
	}

	async fn signed<B: Serialize, T: DeserializeOwned>(
		&self,
		method: Method,
		path: &str,
		body: Option<&B>,
		meta: &RequestMeta,
	) -> Result<T> {
		let (bytes, ct) = match body {
			Some(body) => (serde_json::to_vec(body)?, Some("application/json")),
			None => (Vec::new(), None),
		};
		let (status, _, answer) = self
			.signed_typed(method, path, bytes, ct, None, ct.is_some(), true, meta)
			.await?;
		decode(status, &answer)
	}

	/// Who the vault is.
	pub async fn hello(&self) -> Result<Hello> {
		let req = WireRequest {
			method: Method::GET,
			path: routes::HELLO.to_owned(),
			headers: vec![("accept-encoding".to_owned(), "gzip".to_owned())],
			body: Bytes::new(),
		};
		let (status, _, body) = self.pool.send_typed(&req).await?;
		decode(status, &body)
	}

	/// Ask to pair this identity. On success the identity gains a client id;
	/// save it, then have the owner approve the returned pairing code. An
	/// agent must say what it is: `agent` is required for
	/// [`ClientKind::Agent`] and refused for every other kind.
	pub async fn pair(
		&mut self,
		kind: ClientKind,
		scopes: &[String],
		agent: Option<&AgentIdentity>,
	) -> Result<PairResponse> {
		let body = PairRequest {
			name: self.identity.name.clone(),
			kind,
			public_key: self.identity.key().public(),
			scopes: scopes.to_vec(),
			agent: agent.cloned(),
		};
		let req = WireRequest {
			method: Method::POST,
			path: routes::PAIR.to_owned(),
			headers: vec![
				("content-type".to_owned(), "application/json".to_owned()),
				("accept-encoding".to_owned(), "gzip".to_owned()),
			],
			body: Bytes::from(serde_json::to_vec(&body)?),
		};
		let (status, _, answer) = self.pool.send_typed(&req).await?;
		let response: PairResponse = decode(status, &answer)?;
		self.identity.client = Some(response.client);
		Ok(response)
	}

	/// This client's status and grant.
	pub async fn me(&self) -> Result<Me> {
		self.signed::<(), _>(Method::GET, routes::ME, None, &no_purpose())
			.await
	}

	/// Streams this client may see.
	pub async fn streams(&self) -> Result<Vec<StreamAccess>> {
		self.signed::<(), _>(Method::GET, routes::STREAMS, None, &no_purpose())
			.await
	}

	/// What each visible stream holds over a range. Agents pass `purpose`.
	pub async fn overview(
		&self,
		request: &OverviewRequest,
		purpose: Option<&Purpose>,
	) -> Result<Overview> {
		self.signed(
			Method::POST,
			routes::OVERVIEW,
			Some(request),
			&meta_of(purpose),
		)
		.await
	}

	/// Records. Agents pass `purpose`.
	pub async fn records(
		&self,
		request: &RecordsRequest,
		purpose: Option<&Purpose>,
	) -> Result<Records> {
		self.signed(
			Method::POST,
			routes::RECORDS,
			Some(request),
			&meta_of(purpose),
		)
		.await
	}

	/// Full-text search. Agents pass `purpose`.
	pub async fn search(
		&self,
		request: &RecordsRequest,
		purpose: Option<&Purpose>,
	) -> Result<Records> {
		self.signed(
			Method::POST,
			routes::SEARCH,
			Some(request),
			&meta_of(purpose),
		)
		.await
	}

	/// A numeric stream, summarised or raw. Agents pass `purpose`.
	pub async fn series(
		&self,
		request: &SeriesRequest,
		purpose: Option<&Purpose>,
	) -> Result<Series> {
		let bytes = serde_json::to_vec(request)?;
		let accept = format!(
			"{}, application/json",
			quant_api::series_bin::SERIES_BIN_MIME
		);
		let (status, content_type, answer) = self
			.signed_typed(
				Method::POST,
				routes::SERIES,
				bytes,
				Some("application/json"),
				Some(&accept),
				true,
				true,
				&meta_of(purpose),
			)
			.await?;
		if status.is_success()
			&& content_type
				.as_deref()
				.is_some_and(|ct| ct.starts_with(quant_api::series_bin::SERIES_BIN_MIME))
		{
			return quant_api::series_bin::decode_series_response(&answer)
				.map_err(ClientError::Http);
		}
		decode(status, &answer)
	}

	/// Time spent per group in an event stream. Agents pass `purpose`.
	pub async fn durations(
		&self,
		request: &DurationsRequest,
		purpose: Option<&Purpose>,
	) -> Result<Durations> {
		self.signed(
			Method::POST,
			routes::DURATIONS,
			Some(request),
			&meta_of(purpose),
		)
		.await
	}

	/// Media bytes and type. Agents pass `purpose`.
	pub async fn media(&self, hash: &str, purpose: Option<&Purpose>) -> Result<(String, Bytes)> {
		let path = format!("{}/{hash}", routes::MEDIA);
		let (status, mime, body) = self
			.signed_typed(
				Method::GET,
				&path,
				Vec::new(),
				None,
				None,
				false,
				false,
				&meta_of(purpose),
			)
			.await?;
		if !status.is_success() {
			return Err(decode::<()>(status, &body).expect_err("error statuses decode to errors"));
		}
		Ok((
			mime.unwrap_or_else(|| "application/octet-stream".into()),
			body,
		))
	}

	/// Store records.
	pub async fn ingest_records(&self, request: &IngestRecords) -> Result<Ingested> {
		self.signed(
			Method::POST,
			routes::INGEST_RECORDS,
			Some(request),
			&no_purpose(),
		)
		.await
	}

	/// Store series using the compact binary series wire format.
	pub async fn ingest_series(&self, request: &IngestSeries) -> Result<Ingested> {
		let bytes = quant_api::series_bin::encode_ingest_series(request);
		let (status, _, answer) = self
			.signed_typed(
				Method::POST,
				routes::INGEST_SERIES,
				bytes,
				Some(quant_api::series_bin::SERIES_BIN_MIME),
				None,
				true,
				true,
				&no_purpose(),
			)
			.await?;
		decode(status, &answer)
	}

	/// Upload media for a record on `stream`.
	pub async fn ingest_media(
		&self,
		stream: &StreamId,
		mime: &str,
		bytes: Vec<u8>,
	) -> Result<MediaRef> {
		let path = format!(
			"{}?stream={}&mime={}",
			routes::INGEST_MEDIA,
			stream,
			mime.replace('/', "%2F")
		);
		let (status, _, body) = self
			.signed_typed(
				Method::POST,
				&path,
				bytes,
				Some(mime),
				None,
				false,
				true,
				&no_purpose(),
			)
			.await?;
		decode(status, &body)
	}

	/// This client's own audit entries (needs `audit:read`).
	pub async fn audit(&self, request: &AuditRequest) -> Result<Audit> {
		self.signed(Method::POST, routes::AUDIT, Some(request), &no_purpose())
			.await
	}

	/// Which capture sources run, and whether capture is paused. Any
	/// approved client may ask; it reveals nothing captured.
	pub async fn capture_status(&self) -> Result<CaptureState> {
		self.signed::<(), _>(Method::GET, routes::CAPTURE_STATUS, None, &no_purpose())
			.await
	}

	/// Keep a stretch of the rolling audio buffer as a clip (needs
	/// `audio:write`).
	pub async fn save_audio(&self, request: &SaveAudio) -> Result<SavedClip> {
		self.signed(
			Method::POST,
			routes::AUDIO_SAVE,
			Some(request),
			&no_purpose(),
		)
		.await
	}

	/// Give a saved clip a new title (needs `audio:write`).
	pub async fn rename_clip(&self, request: &RenameClip) -> Result<()> {
		self.signed(
			Method::POST,
			routes::AUDIO_RENAME,
			Some(request),
			&no_purpose(),
		)
		.await
	}

	/// The owner's profile claims, shaped by this grant's `memory.profile`
	/// level. Agents pass `purpose`.
	pub async fn profile(&self, purpose: Option<&Purpose>) -> Result<ProfileClaims> {
		self.signed::<(), _>(Method::GET, routes::MEMORY_PROFILE, None, &meta_of(purpose))
			.await
	}

	/// Propose claims about the owner (needs `memory.profile:write`).
	pub async fn propose(&self, request: &ProposeRequest) -> Result<Proposed> {
		self.signed(
			Method::POST,
			routes::MEMORY_PROPOSALS,
			Some(request),
			&no_purpose(),
		)
		.await
	}

	/// A budgeted context packet assembled for one task. Agents pass
	/// `purpose`.
	pub async fn context(
		&self,
		request: &ContextRequest,
		purpose: Option<&Purpose>,
	) -> Result<Context> {
		self.signed(
			Method::POST,
			routes::CONTEXT,
			Some(request),
			&meta_of(purpose),
		)
		.await
	}

	/// Open a question the caller will answer with vault data, and get its
	/// id to carry on the reads that serve it.
	pub async fn open_question(&self, request: &QuestionOpen) -> Result<QuestionOpened> {
		self.signed(
			Method::POST,
			routes::QUESTIONS,
			Some(request),
			&no_purpose(),
		)
		.await
	}

	/// Record the answer to a question this client opened, with citations.
	pub async fn answer_question(
		&self,
		id: QuestionId,
		request: &QuestionAnswer,
	) -> Result<QuestionView> {
		let path = format!("/v1/questions/{id}/answer");
		self.signed(Method::POST, &path, Some(request), &no_purpose())
			.await
	}

	/// This client's recent questions, answers included.
	pub async fn my_questions(&self) -> Result<Vec<QuestionView>> {
		self.signed::<(), _>(Method::GET, routes::QUESTIONS_MINE, None, &no_purpose())
			.await
	}

	/// Approved agents a companion (a device or app holding
	/// `companion:write`) may address.
	pub async fn companion_agents(&self) -> Result<Vec<CompanionAgent>> {
		self.signed::<(), _>(Method::GET, routes::COMPANION_AGENTS, None, &no_purpose())
			.await
	}

	/// Ask one approved agent a question. Reuse the request's `dedupe` key
	/// when retrying: the daemon returns the original message instead of
	/// creating a second one.
	pub async fn send_companion_message(
		&self,
		request: &CompanionSend,
	) -> Result<CompanionMessageView> {
		self.signed(
			Method::POST,
			routes::COMPANION_MESSAGES,
			Some(request),
			&no_purpose(),
		)
		.await
	}

	/// This companion's own submissions and their actual replies, newest
	/// first.
	pub async fn companion_messages(
		&self,
		limit: Option<usize>,
	) -> Result<Vec<CompanionMessageView>> {
		self.signed::<(), _>(
			Method::GET,
			&list_path(routes::COMPANION_MESSAGES, limit),
			None,
			&no_purpose(),
		)
		.await
	}

	/// One of this companion's own messages, with any actual reply.
	pub async fn companion_message(&self, id: CompanionMessageId) -> Result<CompanionMessageView> {
		let path = format!("/v1/companion/messages/{id}");
		self.signed::<(), _>(Method::GET, &path, None, &no_purpose())
			.await
	}

	/// Open messages addressed to this agent, oldest first. This is a pull:
	/// listing marks nothing read.
	pub async fn inbox(&self, limit: Option<usize>) -> Result<Vec<CompanionMessageView>> {
		self.signed::<(), _>(
			Method::GET,
			&list_path(routes::INBOX, limit),
			None,
			&no_purpose(),
		)
		.await
	}

	/// Record this agent's actual reply to an addressed message, with
	/// citations. Retrying the same reply returns the stored one.
	pub async fn answer_message(
		&self,
		id: CompanionMessageId,
		request: &CompanionAnswer,
	) -> Result<CompanionMessageView> {
		let path = format!("/v1/inbox/{id}/answer");
		self.signed(Method::POST, &path, Some(request), &no_purpose())
			.await
	}

	/// Open an owner session with the passphrase, reusing this client's
	/// connection pool.
	pub async fn unlock(&self, passphrase: &str) -> Result<OwnerSession> {
		OwnerSession::open_with_pool(Arc::clone(&self.pool), passphrase).await
	}

	/// A challenge for an owner device's key to sign, for
	/// [`OwnerSession::open_with_device`]. Unauthenticated: a challenge is
	/// 32 random bytes that mean nothing until a valid signature answers it.
	pub async fn owner_challenge(&self) -> Result<OwnerChallenge> {
		let req = WireRequest {
			method: Method::GET,
			path: routes::OWNER_CHALLENGE.to_owned(),
			headers: vec![("accept-encoding".to_owned(), "gzip".to_owned())],
			body: Bytes::new(),
		};
		let (status, _, body) = self.pool.send_typed(&req).await?;
		decode(status, &body)
	}
}

/// An open owner session with a pooled connection transport.
#[derive(Clone, Debug)]
pub struct OwnerSession {
	pool: Arc<TransportPool>,
	token: String,
	/// When it lapses.
	pub expires_at: Timestamp,
}

impl OwnerSession {
	/// Open a session at `endpoint` with the passphrase.
	pub async fn open(endpoint: Endpoint, passphrase: &str) -> Result<Self> {
		Self::open_with_pool(Arc::new(TransportPool::new(endpoint)), passphrase).await
	}

	async fn open_with_pool(pool: Arc<TransportPool>, passphrase: &str) -> Result<Self> {
		let body = serde_json::to_vec(&UnlockRequest {
			passphrase: passphrase.to_owned(),
		})?;
		let req = WireRequest {
			method: Method::POST,
			path: routes::OWNER_UNLOCK.to_owned(),
			headers: vec![
				("content-type".to_owned(), "application/json".to_owned()),
				("accept-encoding".to_owned(), "gzip".to_owned()),
			],
			body: Bytes::from(body),
		};
		let (status, _, answer) = pool.send_typed(&req).await?;
		let session: quant_api::OwnerSession = decode(status, &answer)?;
		Ok(Self {
			pool,
			token: session.token,
			expires_at: session.expires_at,
		})
	}

	/// Open a session at `endpoint` with an enrolled owner device: fetch the
	/// vault's id and a challenge, have `signer` sign the unlock message with
	/// the device's hardware key (ECDSA P-256/SHA-256, DER or raw `r‖s`), and
	/// post the signature. The signer runs where the private key lives; it
	/// never leaves it.
	pub async fn open_with_device(
		endpoint: Endpoint,
		device: OwnerDeviceId,
		signer: impl FnOnce(&[u8]) -> Vec<u8>,
	) -> Result<Self> {
		let pool = Arc::new(TransportPool::new(endpoint));
		let hello: Hello = {
			let req = WireRequest {
				method: Method::GET,
				path: routes::HELLO.to_owned(),
				headers: vec![("accept-encoding".to_owned(), "gzip".to_owned())],
				body: Bytes::new(),
			};
			let (status, _, body) = pool.send_typed(&req).await?;
			decode(status, &body)?
		};
		let challenge: OwnerChallenge = {
			let req = WireRequest {
				method: Method::GET,
				path: routes::OWNER_CHALLENGE.to_owned(),
				headers: vec![("accept-encoding".to_owned(), "gzip".to_owned())],
				body: Bytes::new(),
			};
			let (status, _, body) = pool.send_typed(&req).await?;
			decode(status, &body)?
		};
		let message = quant_api::owner_unlock_message(&hello.vault_id, &challenge.challenge);
		let signature = signer(&message);
		Self::open_with_device_signature_pool(
			pool,
			device,
			challenge.challenge,
			URL_SAFE_NO_PAD.encode(signature),
		)
		.await
	}

	/// Open one with a signature already computed over
	/// [`quant_api::owner_unlock_message`] for this vault and challenge.
	pub async fn open_with_device_signature(
		endpoint: Endpoint,
		device: OwnerDeviceId,
		challenge: String,
		signature: String,
	) -> Result<Self> {
		Self::open_with_device_signature_pool(
			Arc::new(TransportPool::new(endpoint)),
			device,
			challenge,
			signature,
		)
		.await
	}

	async fn open_with_device_signature_pool(
		pool: Arc<TransportPool>,
		device: OwnerDeviceId,
		challenge: String,
		signature: String,
	) -> Result<Self> {
		let body = serde_json::to_vec(&DeviceUnlockRequest {
			device,
			challenge,
			signature,
		})?;
		let req = WireRequest {
			method: Method::POST,
			path: routes::OWNER_UNLOCK_DEVICE.to_owned(),
			headers: vec![
				("content-type".to_owned(), "application/json".to_owned()),
				("accept-encoding".to_owned(), "gzip".to_owned()),
			],
			body: Bytes::from(body),
		};
		let (status, _, answer) = pool.send_typed(&req).await?;
		let session: quant_api::OwnerSession = decode(status, &answer)?;
		Ok(Self {
			pool,
			token: session.token,
			expires_at: session.expires_at,
		})
	}

	async fn call<B: Serialize, T: DeserializeOwned>(
		&self,
		method: Method,
		path: &str,
		body: Option<&B>,
	) -> Result<T> {
		let mut headers = vec![
			(routes::OWNER_HEADER.to_owned(), self.token.clone()),
			("accept-encoding".to_owned(), "gzip".to_owned()),
		];
		let bytes = match body {
			Some(body) => {
				headers.push(("content-type".to_owned(), "application/json".to_owned()));
				serde_json::to_vec(body)?
			}
			None => Vec::new(),
		};
		let req = WireRequest {
			method,
			path: path.to_owned(),
			headers,
			body: Bytes::from(bytes),
		};
		let (status, _, answer) = self.pool.send_typed(&req).await?;
		decode(status, &answer)
	}

	/// Every client.
	pub async fn clients(&self) -> Result<Vec<ClientView>> {
		self.call::<(), _>(Method::GET, routes::OWNER_CLIENTS, None)
			.await
	}

	/// Every grant.
	pub async fn grants(&self) -> Result<Vec<Grant>> {
		self.call::<(), _>(Method::GET, routes::OWNER_GRANTS, None)
			.await
	}

	/// Approve a pairing.
	pub async fn approve(&self, request: &ApproveRequest) -> Result<ClientView> {
		self.call(Method::POST, routes::OWNER_APPROVE, Some(request))
			.await
	}

	/// Refuse a pairing.
	pub async fn deny(&self, client: &str) -> Result<()> {
		self.call(
			Method::POST,
			routes::OWNER_DENY,
			Some(&DenyRequest {
				client: client.to_owned(),
			}),
		)
		.await
	}

	/// Revoke a grant (by grant id, client id, or pairing code).
	pub async fn revoke(&self, id: &str) -> Result<Grant> {
		self.call(
			Method::POST,
			routes::OWNER_REVOKE,
			Some(&RevokeRequest { id: id.to_owned() }),
		)
		.await
	}

	/// Permanently delete data.
	pub async fn purge(&self, request: &PurgeRequest) -> Result<Purged> {
		self.call(Method::POST, routes::OWNER_PURGE, Some(request))
			.await
	}

	/// Everything captured in a range, unredacted, for review.
	pub async fn history(&self, request: &HistoryRequest) -> Result<History> {
		self.call(Method::POST, routes::OWNER_HISTORY, Some(request))
			.await
	}

	/// Read one call and its complete transcript as the unlocked owner.
	pub async fn call_detail(&self, id: quant_core::RecordId) -> Result<quant_api::CallDetail> {
		self.call(Method::POST, routes::OWNER_CALL, Some(&id)).await
	}

	/// Permanently delete single records.
	pub async fn forget(&self, request: &ForgetRequest) -> Result<Purged> {
		self.call(Method::POST, routes::OWNER_FORGET, Some(request))
			.await
	}

	/// The audit log, with a chain check.
	pub async fn audit(&self, request: &AuditRequest) -> Result<Audit> {
		self.call(Method::POST, routes::OWNER_AUDIT, Some(request))
			.await
	}

	/// Daemon and capture status.
	pub async fn status(&self) -> Result<Status> {
		self.call::<(), _>(Method::GET, routes::OWNER_STATUS, None)
			.await
	}

	/// Register a custom stream.
	pub async fn register_stream(&self, spec: &StreamSpec) -> Result<StreamSpec> {
		self.call(Method::POST, routes::OWNER_STREAMS, Some(spec))
			.await
	}

	/// The derivation settings, as JSON.
	pub async fn derive_config(&self) -> Result<serde_json::Value> {
		self.call::<(), _>(Method::GET, routes::OWNER_DERIVE, None)
			.await
	}

	/// Replace the derivation settings.
	pub async fn set_derive_config(&self, config: &serde_json::Value) -> Result<serde_json::Value> {
		self.call(Method::POST, routes::OWNER_DERIVE, Some(config))
			.await
	}

	/// What this machine captures, as JSON.
	pub async fn capture_config(&self) -> Result<serde_json::Value> {
		self.call::<(), _>(Method::GET, routes::OWNER_CAPTURE, None)
			.await
	}

	/// Replace what this machine captures; running sources restart.
	pub async fn set_capture_config(
		&self,
		config: &serde_json::Value,
	) -> Result<serde_json::Value> {
		self.call(Method::POST, routes::OWNER_CAPTURE, Some(config))
			.await
	}

	/// Pause capture, optionally for a number of minutes, or resume it.
	pub async fn pause_capture(&self, request: &quant_api::PauseRequest) -> Result<Status> {
		self.call(Method::POST, routes::OWNER_CAPTURE_PAUSE, Some(request))
			.await
	}

	/// The relay settings: the relay in use, if any, and this daemon's
	/// rendezvous id on it.
	pub async fn relay(&self) -> Result<quant_api::RelayState> {
		self.call::<(), _>(Method::GET, routes::OWNER_RELAY, None)
			.await
	}

	/// Set a relay (with an optional invite), or clear it with
	/// `url: None`.
	pub async fn set_relay(
		&self,
		request: &quant_api::RelaySetRequest,
	) -> Result<quant_api::RelayState> {
		self.call(Method::POST, routes::OWNER_RELAY, Some(request))
			.await
	}

	/// The on-device learning settings, as JSON.
	pub async fn learn_config(&self) -> Result<serde_json::Value> {
		self.call::<(), _>(Method::GET, routes::OWNER_LEARN, None)
			.await
	}

	/// Replace the on-device learning settings. Endpoints must be literal
	/// loopback addresses; anything else is refused.
	pub async fn set_learn_config(&self, config: &serde_json::Value) -> Result<serde_json::Value> {
		self.call(Method::POST, routes::OWNER_LEARN, Some(config))
			.await
	}

	/// Turn on-device learning off.
	pub async fn learn_off(&self) -> Result<()> {
		let path = format!("{}/off", routes::OWNER_LEARN);
		self.call::<(), _>(Method::POST, &path, None).await
	}

	/// Save a moment from the rolling audio buffer.
	pub async fn save_audio(&self, request: &SaveAudio) -> Result<SavedClip> {
		self.call(Method::POST, routes::OWNER_AUDIO_SAVE, Some(request))
			.await
	}

	/// State a claim about yourself.
	pub async fn tell(&self, request: &OwnerClaimRequest) -> Result<Claim> {
		self.call(Method::POST, routes::OWNER_CLAIMS, Some(request))
			.await
	}

	/// List claims, optionally filtered.
	pub async fn claims(&self, request: &ClaimListRequest) -> Result<Vec<Claim>> {
		self.call(Method::POST, routes::OWNER_CLAIMS_LIST, Some(request))
			.await
	}

	/// Approve a held proposal; it becomes active, still inferred.
	pub async fn claim_approve(&self, id: quant_core::ClaimId) -> Result<Claim> {
		self.call(
			Method::POST,
			routes::OWNER_CLAIM_APPROVE,
			Some(&ClaimActionRequest { id }),
		)
		.await
	}

	/// Refuse a held proposal.
	pub async fn claim_reject(&self, id: quant_core::ClaimId) -> Result<Claim> {
		self.call(
			Method::POST,
			routes::OWNER_CLAIM_REJECT,
			Some(&ClaimActionRequest { id }),
		)
		.await
	}

	/// Withdraw an active or held claim.
	pub async fn claim_retract(&self, id: quant_core::ClaimId) -> Result<Claim> {
		self.call(
			Method::POST,
			routes::OWNER_CLAIM_RETRACT,
			Some(&ClaimActionRequest { id }),
		)
		.await
	}

	/// Correct a claim with a new owner claim that supersedes it.
	pub async fn claim_correct(&self, request: &ClaimCorrectRequest) -> Result<Claim> {
		self.call(Method::POST, routes::OWNER_CLAIM_CORRECT, Some(request))
			.await
	}

	/// Every enrolled owner device.
	pub async fn owner_devices(&self) -> Result<Vec<OwnerDeviceView>> {
		self.call::<(), _>(Method::GET, routes::OWNER_DEVICES, None)
			.await
	}

	/// Every question, recent first, optionally only one client's.
	pub async fn questions(&self, request: &QuestionListRequest) -> Result<Vec<QuestionView>> {
		self.call(Method::POST, routes::OWNER_QUESTIONS, Some(request))
			.await
	}

	/// One question's full trail: the question, the answer, and every
	/// audit entry that carried its id.
	pub async fn question_trail(&self, id: QuestionId) -> Result<QuestionTrail> {
		self.call(
			Method::POST,
			routes::OWNER_QUESTION_TRAIL,
			Some(&QuestionTrailRequest { id }),
		)
		.await
	}

	/// Enrol an owner device with the passphrase session this was opened
	/// with. A session opened with a device cannot enrol others.
	pub async fn owner_device_add(&self, request: &EnrolDeviceRequest) -> Result<OwnerDeviceView> {
		self.call(Method::POST, routes::OWNER_DEVICES, Some(request))
			.await
	}

	/// Revoke an owner device; its key stops working at once.
	pub async fn owner_device_revoke(&self, id: OwnerDeviceId) -> Result<OwnerDeviceView> {
		self.call(
			Method::POST,
			routes::OWNER_DEVICE_REVOKE,
			Some(&RevokeDeviceRequest { id }),
		)
		.await
	}

	/// End the session.
	pub async fn lock(self) -> Result<()> {
		self.call::<(), _>(Method::POST, routes::OWNER_LOCK, None)
			.await
	}
}

/// The default client id type, re-exported for callers.
pub type Id = ClientId;

/// A list route path, carrying the limit in the signed query string.
fn list_path(base: &str, limit: Option<usize>) -> String {
	match limit {
		Some(limit) => format!("{base}?limit={}", limit.clamp(1, 200)),
		None => base.to_owned(),
	}
}

/// An empty request meta, for calls that carry no purpose.
fn no_purpose() -> RequestMeta {
	RequestMeta::default()
}

/// The meta of an optional `purpose`: `None` means no headers at all.
fn meta_of(purpose: Option<&Purpose>) -> RequestMeta {
	purpose.cloned().unwrap_or_default()
}
