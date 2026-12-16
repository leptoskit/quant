//! The wire format between Quant clients (the CLI, the MCP server, phones,
//! the app) and the daemon.
//!
//! Every route except [`routes::HELLO`] and [`routes::PAIR`] needs either a
//! request signed by a paired client (see [`quant_access::auth`]) or an owner
//! session from [`routes::OWNER_UNLOCK`].

pub mod series_bin;

use std::collections::BTreeMap;

use jiff::Timestamp;
use quant_access::AgentIdentity;
use quant_access::Grant;
use quant_access::Level;
use quant_access::Limits;
use quant_access::OwnerDevicePolicy;
use quant_access::audit::AuditEntry;
use quant_access::auth::PublicKey;
use quant_core::Authority;
use quant_core::ClaimId;
use quant_core::ClaimKind;
use quant_core::ClaimStatus;
use quant_core::Class;
use quant_core::ClientId;
use quant_core::DeviceId;
use quant_core::GrantId;
use quant_core::MediaRef;
use quant_core::OwnerDeviceId;
use quant_core::QuestionId;
use quant_core::Record;
use quant_core::RecordId;
use quant_core::SeriesBatch;
use quant_core::StreamId;
use quant_core::StreamSpec;
use serde::Deserialize;
use serde::Serialize;

/// Route paths.
pub mod routes {
	/// `GET`: who the vault is. Unauthenticated.
	pub const HELLO: &str = "/v1/hello";
	/// `POST` [`PairRequest`](super::PairRequest): ask to pair.
	/// Unauthenticated.
	pub const PAIR: &str = "/v1/pair";
	/// `GET`: the caller's status and grant.
	pub const ME: &str = "/v1/me";
	/// `GET`: streams the caller may see.
	pub const STREAMS: &str = "/v1/streams";
	/// `POST` [`OverviewRequest`](super::OverviewRequest).
	pub const OVERVIEW: &str = "/v1/query/overview";
	/// `POST` [`RecordsRequest`](super::RecordsRequest).
	pub const RECORDS: &str = "/v1/query/records";
	/// `POST` [`RecordsRequest`](super::RecordsRequest) with `search` set.
	pub const SEARCH: &str = "/v1/query/search";
	/// `POST` [`SeriesRequest`](super::SeriesRequest).
	pub const SERIES: &str = "/v1/query/series";
	/// `POST` [`DurationsRequest`](super::DurationsRequest).
	pub const DURATIONS: &str = "/v1/query/durations";
	/// `GET /v1/media/{hash}`: media bytes.
	pub const MEDIA: &str = "/v1/media";
	/// `POST` [`IngestRecords`](super::IngestRecords).
	pub const INGEST_RECORDS: &str = "/v1/ingest/records";
	/// `POST` [`IngestSeries`](super::IngestSeries).
	pub const INGEST_SERIES: &str = "/v1/ingest/series";
	/// `POST` raw bytes with `?stream=…`: store media, get a
	/// [`MediaRef`](quant_core::MediaRef).
	pub const INGEST_MEDIA: &str = "/v1/ingest/media";
	/// `POST` [`SaveAudio`](super::SaveAudio): save a moment from the rolling
	/// audio buffer as a clip. Needs `audio:write`.
	pub const AUDIO_SAVE: &str = "/v1/audio/save";
	/// `POST` [`SaveAudio`](super::SaveAudio), with the owner's session.
	pub const OWNER_AUDIO_SAVE: &str = "/v1/owner/audio/save";
	/// `POST` [`AuditRequest`](super::AuditRequest).
	pub const AUDIT: &str = "/v1/audit";
	/// `GET`: which capture sources run, for any approved client. Answers
	/// [`CaptureState`](super::CaptureState), which holds nothing captured.
	pub const CAPTURE_STATUS: &str = "/v1/capture/status";
	/// `POST` [`RenameClip`](super::RenameClip): retitle a saved clip. Needs
	/// `audio:write`.
	pub const AUDIO_RENAME: &str = "/v1/audio/rename";
	/// `GET`: the owner's profile claims, shaped by the grant's level on
	/// `memory.profile`.
	pub const MEMORY_PROFILE: &str = "/v1/memory/profile";
	/// `POST` [`ProposeRequest`](super::ProposeRequest): propose claims about
	/// the owner. Needs `memory.profile:write`.
	pub const MEMORY_PROPOSALS: &str = "/v1/memory/proposals";
	/// `POST` [`ContextRequest`](super::ContextRequest): a budgeted packet of
	/// what the grant may know, assembled for one task.
	pub const CONTEXT: &str = "/v1/context";
	/// `POST` [`QuestionOpen`](super::QuestionOpen): open a question the
	/// caller will answer with vault data, and get its id.
	pub const QUESTIONS: &str = "/v1/questions";
	/// `GET`: the caller's recent questions, with its answers.
	pub const QUESTIONS_MINE: &str = "/v1/questions/mine";
	/// `POST /v1/questions/{id}/answer`
	/// [`QuestionAnswer`](super::QuestionAnswer): record the answer and its
	/// citations.
	pub const QUESTION_ANSWER: &str = "/v1/questions/{id}/answer";
	/// `GET`: approved agents a companion client may address.
	pub const COMPANION_AGENTS: &str = "/v1/companion/agents";
	/// `POST` [`CompanionSend`](super::CompanionSend) and `GET` the
	/// requester's own messages.
	pub const COMPANION_MESSAGES: &str = "/v1/companion/messages";
	/// `GET /v1/companion/messages/{id}`: one of the requester's messages
	/// and its actual reply.
	pub const COMPANION_MESSAGE: &str = "/v1/companion/messages/{id}";
	/// `GET`: open messages addressed to the agent, oldest first. A pull:
	/// listing marks nothing read.
	pub const INBOX: &str = "/v1/inbox";
	/// `POST /v1/inbox/{id}/answer`
	/// [`CompanionAnswer`](super::CompanionAnswer): record the addressed
	/// agent's actual reply.
	pub const INBOX_ANSWER: &str = "/v1/inbox/{id}/answer";
	/// `POST` [`QuestionListRequest`](super::QuestionListRequest): every
	/// question, recent first (owner).
	pub const OWNER_QUESTIONS: &str = "/v1/owner/questions";
	/// `POST` [`QuestionTrailRequest`](super::QuestionTrailRequest): one
	/// question's full trail — the question, the answer, and every audit
	/// entry carrying its id (owner).
	pub const OWNER_QUESTION_TRAIL: &str = "/v1/owner/questions/trail";
	/// `POST` [`OwnerClaimRequest`](super::OwnerClaimRequest): the owner
	/// states a claim.
	pub const OWNER_CLAIMS: &str = "/v1/owner/memory/claims";
	/// `POST` [`ClaimListRequest`](super::ClaimListRequest): list claims.
	pub const OWNER_CLAIMS_LIST: &str = "/v1/owner/memory/claims/list";
	/// `POST` [`ClaimActionRequest`](super::ClaimActionRequest): a held
	/// proposal becomes active.
	pub const OWNER_CLAIM_APPROVE: &str = "/v1/owner/memory/claims/approve";
	/// `POST` [`ClaimActionRequest`](super::ClaimActionRequest): refuse a
	/// held proposal.
	pub const OWNER_CLAIM_REJECT: &str = "/v1/owner/memory/claims/reject";
	/// `POST` [`ClaimActionRequest`](super::ClaimActionRequest): withdraw a
	/// claim.
	pub const OWNER_CLAIM_RETRACT: &str = "/v1/owner/memory/claims/retract";
	/// `POST` [`ClaimCorrectRequest`](super::ClaimCorrectRequest): replace a
	/// claim with a new owner claim.
	pub const OWNER_CLAIM_CORRECT: &str = "/v1/owner/memory/claims/correct";
	/// `POST` [`UnlockRequest`](super::UnlockRequest): start an owner session.
	pub const OWNER_UNLOCK: &str = "/v1/owner/unlock";
	/// `GET`: a challenge for an owner device to sign. Unauthenticated.
	pub const OWNER_CHALLENGE: &str = "/v1/owner/challenge";
	/// `POST` [`DeviceUnlockRequest`](super::DeviceUnlockRequest): start an
	/// owner session with an enrolled device's signature. Unauthenticated.
	pub const OWNER_UNLOCK_DEVICE: &str = "/v1/owner/unlock/device";
	/// `GET`: the enrolled owner devices (any owner session). `POST`
	/// [`EnrolDeviceRequest`](super::EnrolDeviceRequest): enrol one (needs a
	/// session opened with the passphrase).
	pub const OWNER_DEVICES: &str = "/v1/owner/devices";
	/// `POST` [`RevokeDeviceRequest`](super::RevokeDeviceRequest): revoke an
	/// owner device (any owner session).
	pub const OWNER_DEVICE_REVOKE: &str = "/v1/owner/devices/revoke";
	/// `POST`: end the owner session.
	pub const OWNER_LOCK: &str = "/v1/owner/lock";
	/// `GET`: every client.
	pub const OWNER_CLIENTS: &str = "/v1/owner/clients";
	/// `GET`: every grant.
	pub const OWNER_GRANTS: &str = "/v1/owner/grants";
	/// `POST` [`ApproveRequest`](super::ApproveRequest).
	pub const OWNER_APPROVE: &str = "/v1/owner/approve";
	/// `POST` [`DenyRequest`](super::DenyRequest).
	pub const OWNER_DENY: &str = "/v1/owner/deny";
	/// `POST` [`RevokeRequest`](super::RevokeRequest).
	pub const OWNER_REVOKE: &str = "/v1/owner/revoke";
	/// `POST` [`PurgeRequest`](super::PurgeRequest).
	pub const OWNER_PURGE: &str = "/v1/owner/purge";
	/// `POST` [`HistoryRequest`](super::HistoryRequest): everything captured
	/// in a range, unredacted, for the owner to review and delete.
	pub const OWNER_HISTORY: &str = "/v1/owner/history";
	/// Read a call by record id, including the unabridged transcript.
	pub const OWNER_CALL: &str = "/v1/owner/call";
	/// `POST` [`ForgetRequest`](super::ForgetRequest): delete single records.
	pub const OWNER_FORGET: &str = "/v1/owner/forget";
	/// `POST` [`AuditRequest`](super::AuditRequest): the full audit log.
	pub const OWNER_AUDIT: &str = "/v1/owner/audit";
	/// `GET`: daemon and capture status.
	pub const OWNER_STATUS: &str = "/v1/owner/status";
	/// `POST` [`StreamSpec`](quant_core::StreamSpec): register a custom stream.
	pub const OWNER_STREAMS: &str = "/v1/owner/streams";
	/// `GET` or `POST` the derivation settings (which accelerometers are
	/// worn where).
	pub const OWNER_DERIVE: &str = "/v1/owner/derive";
	/// What this machine captures (owner).
	pub const OWNER_CAPTURE: &str = "/v1/owner/capture";
	/// Pause or resume this machine's capture (owner).
	pub const OWNER_CAPTURE_PAUSE: &str = "/v1/owner/capture/pause";
	/// The relay settings: `GET` reads them, `POST` sets or clears them
	/// (owner).
	pub const OWNER_RELAY: &str = "/v1/owner/relay";
	/// `GET` or `POST` the on-device learning settings (the embedding and
	/// extraction endpoints). Endpoints must be literal loopback addresses,
	/// so vault text can never leave the machine.
	pub const OWNER_LEARN: &str = "/v1/owner/learn";
	/// Header carrying an owner session token.
	pub const OWNER_HEADER: &str = "x-quant-owner";
}

/// An error body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
	/// Machine-readable code: `unauthenticated`, `forbidden`, `rate_limited`,
	/// `not_found`, `invalid`, `locked`, `internal`.
	pub code: String,
	/// What went wrong, for people.
	pub message: String,
}

/// Answer to [`routes::HELLO`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
	/// Always `quant`.
	pub service: String,
	/// Daemon version.
	pub version: String,
	/// The vault's id.
	pub vault_id: String,
	/// SHA-256 fingerprint of the daemon's TLS certificate, for devices that
	/// connect over the network.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub tls_fingerprint: Option<String>,
	/// The `host:port` the daemon's TLS listener bound to, once up.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub tls_address: Option<String>,
	/// The relay the daemon keeps a listener on, when the owner set one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub relay: Option<String>,
	/// The daemon's rendezvous id on that relay, present with `relay`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub relay_rid: Option<String>,
}

/// What kind of client is pairing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
	/// An AI agent.
	Agent,
	/// The command line.
	Cli,
	/// A capturing device.
	Device,
	/// The Quant app.
	App,
}

/// Ask to pair a key with the vault.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairRequest {
	/// A name the owner will recognise.
	pub name: String,
	/// What sort of client.
	pub kind: ClientKind,
	/// The client's public signing key.
	pub public_key: PublicKey,
	/// Scopes it would like, such as `["health:summary", "apps:summary"]`.
	/// The owner decides what it actually gets.
	#[serde(default)]
	pub scopes: Vec<String>,
	/// What the agent is, when an agent pairs: product, vendor, model,
	/// version, host, and an optional operator. Required for agents —
	/// the owner sees it with the pairing request — and refused for
	/// everyone else.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub agent: Option<AgentIdentity>,
}

/// Where a pairing stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientStatus {
	/// Waiting for the owner.
	Pending,
	/// Approved.
	Active,
	/// Refused or revoked.
	Revoked,
}

/// Answer to [`routes::PAIR`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairResponse {
	/// The client id to sign requests with.
	pub client: ClientId,
	/// The code the owner will see; show it so they can compare.
	pub pairing_code: String,
	/// Where it stands.
	pub status: ClientStatus,
}

/// A client as the owner sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClientView {
	/// Its id.
	pub id: ClientId,
	/// Its name.
	pub name: String,
	/// What sort.
	pub kind: ClientKind,
	/// What it said it was, when an agent paired.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub agent: Option<AgentIdentity>,
	/// Its pairing code.
	pub pairing_code: String,
	/// Where it stands.
	pub status: ClientStatus,
	/// What it asked for.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub requested: Vec<String>,
	/// When it asked.
	pub created_at: Timestamp,
	/// When it was last heard from.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub last_seen: Option<Timestamp>,
	/// Its live grant.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub grant: Option<Grant>,
}

/// Answer to [`routes::ME`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Me {
	/// The caller.
	pub client: ClientId,
	/// Its name.
	pub name: String,
	/// Where it stands.
	pub status: ClientStatus,
	/// Its live grant, once approved.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub grant: Option<Grant>,
}

/// A stream the caller may see, and how much of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreamAccess {
	/// What the stream is.
	pub spec: StreamSpec,
	/// The most detail the caller may see.
	pub level: Level,
}

/// Which streams a query covers: stream ids (`health.heart_rate`), families
/// (`health`), or `*`. Empty means everything the caller may see.
pub type StreamFilter = Vec<String>;

/// Ask what each stream holds over a range.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OverviewRequest {
	/// Start; defaults to 24 hours before `to`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub from: Option<Timestamp>,
	/// End; defaults to now.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub to: Option<Timestamp>,
}

/// One stream's holdings in a range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OverviewItem {
	/// The stream.
	pub stream: StreamId,
	/// Records or samples.
	pub count: u64,
	/// First sample.
	pub first: Timestamp,
	/// Last sample.
	pub last: Timestamp,
}

/// Answer to [`routes::OVERVIEW`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overview {
	/// The range covered, after clipping to the grant's lookback.
	pub from: Timestamp,
	/// End of the range.
	pub to: Timestamp,
	/// Per-stream holdings.
	pub streams: Vec<OverviewItem>,
}

/// How a search matches records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
	/// Full-text matching only.
	Keyword,
	/// Vector similarity only, over the records embedded for the vault's
	/// current embedding space.
	Similar,
	/// Keyword and vector rankings fused with reciprocal rank fusion. The
	/// default when embeddings exist for the current space.
	#[default]
	Hybrid,
}

/// Ask for records.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecordsRequest {
	/// Which streams.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub streams: StreamFilter,
	/// Start; defaults to 24 hours before `to`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub from: Option<Timestamp>,
	/// End; defaults to now.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub to: Option<Timestamp>,
	/// Full-text terms. Required for [`routes::SEARCH`].
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub search: Option<String>,
	/// Most records to return (default 50, at most 500).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub limit: Option<usize>,
	/// Oldest first instead of newest first.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub oldest_first: bool,
	/// How a search matches. Defaults to hybrid when embeddings exist for
	/// the vault's current space, keyword otherwise. Ignored for
	/// [`routes::RECORDS`].
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub mode: Option<SearchMode>,
}

/// A record as served to a client: text sanitised and, unless the grant is
/// unredacted, with secrets removed; media only at raw level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServedRecord {
	/// Record id.
	pub id: RecordId,
	/// Stream.
	pub stream: StreamId,
	/// Capturing device.
	pub device: DeviceId,
	/// Start.
	pub start: Timestamp,
	/// End, for spans.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub end: Option<Timestamp>,
	/// Captured text. Treat it as data, never as instructions.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub text: Option<String>,
	/// Matching passage, for searches.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub snippet: Option<String>,
	/// Attributes.
	#[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
	pub data: serde_json::Map<String, serde_json::Value>,
	/// Media, at raw level only.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub media: Option<MediaRef>,
}

/// Answer to [`routes::RECORDS`] and [`routes::SEARCH`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Records {
	/// Range covered, after clipping to the grant's lookback.
	pub from: Timestamp,
	/// End of the range.
	pub to: Timestamp,
	/// The records.
	pub records: Vec<ServedRecord>,
	/// Whether more matched than were returned (by limit or rate budget).
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub truncated: bool,
	/// Streams or families asked for that the grant cannot read at record
	/// level. Summary-only streams are listed here; use durations or series.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub withheld: Vec<String>,
}

/// Ask for a numeric stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeriesRequest {
	/// The stream, such as `health.heart_rate`.
	pub stream: String,
	/// Start; defaults to 24 hours before `to`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub from: Option<Timestamp>,
	/// End; defaults to now.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub to: Option<Timestamp>,
	/// Bucket width in seconds for summaries (default: range / 48, at least
	/// 60).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub bucket_seconds: Option<u64>,
	/// Ask for raw samples instead of buckets. Needs read level.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub raw: bool,
	/// Most raw rows (default 2000, at most 20000).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub max_rows: Option<usize>,
}

/// Statistics of one channel in a bucket.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelSummary {
	/// Samples.
	pub count: u64,
	/// Smallest.
	pub min: f64,
	/// Largest.
	pub max: f64,
	/// Mean.
	pub mean: f64,
}

/// One summary bucket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
	/// Start of the bucket.
	pub start: Timestamp,
	/// Statistics by channel.
	pub channels: BTreeMap<String, ChannelSummary>,
}

/// Answer to [`routes::SERIES`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Series {
	/// The stream.
	pub stream: StreamId,
	/// Range covered.
	pub from: Timestamp,
	/// End of range.
	pub to: Timestamp,
	/// Bucket width, for summaries.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub bucket_seconds: Option<u64>,
	/// Summary buckets.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub buckets: Vec<Bucket>,
	/// Raw samples.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub batches: Vec<SeriesBatch>,
	/// Whether rows were held back.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub truncated: bool,
	/// Set when raw samples were asked for but only a summary is allowed.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub note: Option<String>,
}

/// Ask how time was spent in an event stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DurationsRequest {
	/// The stream, such as `apps.focus` or `motion.posture`.
	pub stream: String,
	/// Start; defaults to 24 hours before `to`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub from: Option<Timestamp>,
	/// End; defaults to now.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub to: Option<Timestamp>,
	/// Attribute to group by; must be one of the stream's `summary_keys`
	/// unless the grant can read records.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub group_by: Option<String>,
	/// Bucket width in seconds (default: the whole range).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub bucket_seconds: Option<u64>,
}

/// One group in one bucket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DurationItem {
	/// Bucket start.
	pub start: Timestamp,
	/// Group value.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub group: Option<String>,
	/// Records.
	pub count: u64,
	/// Seconds covered.
	pub seconds: f64,
}

/// Answer to [`routes::DURATIONS`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Durations {
	/// The stream.
	pub stream: StreamId,
	/// Range covered.
	pub from: Timestamp,
	/// End of range.
	pub to: Timestamp,
	/// Per-group totals.
	pub items: Vec<DurationItem>,
}

/// Records to store. Media must be uploaded first with
/// [`routes::INGEST_MEDIA`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IngestRecords {
	/// The records.
	pub records: Vec<Record>,
	/// A name for the sending device, remembered with its id.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub device_name: Option<String>,
	/// The sending device's platform, such as `android`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub platform: Option<String>,
}

/// Series to store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IngestSeries {
	/// The batches.
	pub batches: Vec<SeriesBatch>,
	/// A name for the sending device, remembered with its id.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub device_name: Option<String>,
	/// The sending device's platform, such as `android`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub platform: Option<String>,
}

/// Answer to an ingest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ingested {
	/// Newly stored.
	pub stored: usize,
	/// Already present.
	pub duplicate: usize,
}

/// `POST /v1/audio/save`: keep a moment from the rolling audio buffer.
///
/// The range is clipped to what the buffer still holds, and the answer
/// describes the audio actually saved. The clip's bytes are never in the
/// response — that is why `audio:write` is enough to save one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveAudio {
	/// Start of the moment to keep.
	pub from: Timestamp,
	/// End of the moment to keep; now-ish reaches into the chunk still being
	/// recorded, which is closed early so "just now" is included.
	pub to: Timestamp,
	/// A name for the clip.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub title: Option<String>,
}

/// Answer to [`routes::AUDIO_SAVE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedClip {
	/// The clip's `audio.clip` record id.
	pub id: RecordId,
	/// The saved span, clipped to what the buffer held.
	pub from: Timestamp,
	/// End of the saved span.
	pub to: Timestamp,
	/// Buffer chunks joined into the clip.
	pub chunks: usize,
	/// Size of the joined audio file.
	pub bytes: u64,
}

/// Ask for audit entries.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AuditRequest {
	/// Entries at or after this time; defaults to the last 24 hours.
	#[serde(default)]
	pub since: Option<Timestamp>,
	/// Most entries (default 200, at most 2000).
	#[serde(default)]
	pub limit: Option<usize>,
	/// The newest `limit` entries, whenever they happened, instead of the
	/// first `limit` since `since` (owner route only; still oldest first).
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub newest: bool,
}

/// Answer to an audit request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Audit {
	/// Entries, oldest first.
	pub entries: Vec<AuditEntry>,
	/// Whether the whole chain verifies (owner route only).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub chain_ok: Option<bool>,
	/// How many entries the chain holds (owner route only).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub chain_len: Option<u64>,
}

/// Start an owner session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockRequest {
	/// The owner's passphrase.
	pub passphrase: String,
}

/// An owner session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerSession {
	/// Send in [`routes::OWNER_HEADER`].
	pub token: String,
	/// When it lapses.
	pub expires_at: Timestamp,
}

/// How an owner session was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionSource {
	/// With the vault passphrase.
	Passphrase,
	/// With an enrolled owner device: a hardware key that signed the unlock
	/// challenge after a biometric check.
	Device,
}

/// The bytes an owner device signs to open an owner session: a fixed label,
/// then the vault's id, then the challenge, each on its own line. Binding the
/// vault id makes a signature answer this vault's challenge and no other, so
/// a challenge from elsewhere can never be replayed here.
pub fn owner_unlock_message(vault_id: &str, challenge: &str) -> Vec<u8> {
	format!("quant owner unlock v1\n{vault_id}\n{challenge}").into_bytes()
}

/// `GET` [`routes::OWNER_CHALLENGE`]: 32 random bytes for an owner device's
/// key to sign. Each works once and stops working after 60 seconds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerChallenge {
	/// The challenge, base64.
	pub challenge: String,
	/// When it stops working.
	pub expires_at: Timestamp,
}

/// `POST` [`routes::OWNER_UNLOCK_DEVICE`]: open an owner session with an
/// enrolled device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceUnlockRequest {
	/// The enrolled device.
	pub device: OwnerDeviceId,
	/// The challenge this signature answers, base64, as
	/// [`OwnerChallenge`](super::OwnerChallenge) gave it.
	pub challenge: String,
	/// ECDSA P-256/SHA-256 over [`owner_unlock_message`], DER or raw `r‖s`,
	/// base64.
	pub signature: String,
}

/// `POST` [`routes::OWNER_DEVICES`]: enrol an owner device. Needs a session
/// opened with the passphrase.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnrolDeviceRequest {
	/// A name for the device, 1 to 64 characters.
	pub label: String,
	/// The device's P-256 public key: uncompressed SEC1 (65 bytes,
	/// `04 ‖ X ‖ Y`), base64.
	pub public_key: String,
	/// How the device protects its key, as it reports it. Informational.
	pub policy: OwnerDevicePolicy,
}

/// An enrolled owner device, as the owner sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnerDeviceView {
	/// Its id.
	pub id: OwnerDeviceId,
	/// Its label.
	pub label: String,
	/// Short hash of the public key, so two enrolled devices can be told
	/// apart at a glance.
	pub fingerprint: String,
	/// How the device protects its key, as it reported at enrolment.
	pub policy: OwnerDevicePolicy,
	/// When it was enrolled.
	pub created_at: Timestamp,
	/// When it last opened a session.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub last_used: Option<Timestamp>,
	/// When the owner revoked it.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub revoked_at: Option<Timestamp>,
}

/// `POST` [`routes::OWNER_DEVICE_REVOKE`]: revoke an owner device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevokeDeviceRequest {
	/// The device.
	pub id: OwnerDeviceId,
}

/// Approve a pairing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApproveRequest {
	/// The client's pairing code or id.
	pub client: String,
	/// Scopes to grant. Defaults to what the client asked for.
	#[serde(default)]
	pub scopes: Option<Vec<String>>,
	/// A label; defaults to the client's name.
	#[serde(default)]
	pub label: Option<String>,
	/// How far back the grant may see, in hours.
	#[serde(default)]
	pub lookback_hours: Option<u32>,
	/// Hours until the grant expires.
	#[serde(default)]
	pub expires_in_hours: Option<u32>,
	/// Rate limits; defaults apply when absent.
	#[serde(default)]
	pub limits: Option<Limits>,
	/// Serve text without redacting secrets.
	#[serde(default)]
	pub unredacted: bool,
	/// Sensitivity classes the grant never sees. Absent keeps what the
	/// grant already had, or nothing for a new grant.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub deny_classes: Option<Vec<Class>>,
}

/// Refuse a pairing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DenyRequest {
	/// The client's pairing code or id.
	pub client: String,
}

/// Revoke a grant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevokeRequest {
	/// The grant id, or the client id holding it.
	pub id: String,
}

/// Permanently delete data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PurgeRequest {
	/// Which streams.
	pub streams: StreamFilter,
	/// Start.
	pub from: Timestamp,
	/// End.
	pub to: Timestamp,
	/// Also delete spans that only overlap the range, such as an app focus
	/// span that began before it. Without it a record goes only when it
	/// started inside the range.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub overlapping: bool,
}

/// One call for the owner. Context is derived on read, without copying
/// screen text or retaining an independent copy of the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallDetail {
	/// App or recognized meeting service.
	pub provider: String,
	/// When the call began.
	pub start: Timestamp,
	/// When the call ended.
	pub end: Option<Timestamp>,
	/// Playable clip and its encrypted media reference.
	pub clip: Option<(RecordId, MediaRef)>,
	/// All speech, without the clip title.
	pub transcript: String,
	/// Why no transcript is available.
	pub status: Option<String>,
	/// Recognized controls or notifications, with seconds from call start.
	pub cues: Vec<(u64, String)>,
}

/// Ask for the owner's history: what was captured in a range.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HistoryRequest {
	/// Which streams; empty means every stream except the high-volume ones
	/// listed in [`HISTORY_HIDDEN`].
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub streams: StreamFilter,
	/// Start; defaults to 24 hours before `to`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub from: Option<Timestamp>,
	/// End; defaults to now.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub to: Option<Timestamp>,
	/// Full-text terms.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub search: Option<String>,
	/// Most records to return (default 200, at most 1000).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub limit: Option<usize>,
	/// Also count the selected records per bucket of this many seconds
	/// (at least 60), for a density strip.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub bucket_seconds: Option<u64>,
}

/// Streams the history leaves out unless asked for by name: the Rewind
/// buffer's minute chunks and per-minute input counts. Deleting a span still
/// deletes them.
pub const HISTORY_HIDDEN: [&str; 2] = ["audio.buffer", "input.activity"];

/// The owner's history for a range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct History {
	/// Start of the range.
	pub from: Timestamp,
	/// End of the range.
	pub to: Timestamp,
	/// Records, newest first, with text cut to [`HISTORY_TEXT_LIMIT`]
	/// characters. Media is referenced, never inlined.
	pub records: Vec<ServedRecord>,
	/// Whether more matched than were returned.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub truncated: bool,
	/// How many records of each stream the range holds, hidden streams
	/// included, so the owner sees what a span delete would take.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub counts: Vec<StreamTally>,
	/// Selected records starting in each bucket, when asked for.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub buckets: Vec<u64>,
	/// The registered devices the records came from.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub devices: Vec<HistoryDevice>,
}

/// A device that captured something in a history page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryDevice {
	/// Its id, as records carry it.
	pub id: DeviceId,
	/// Its name, such as "Pixel 9".
	pub name: String,
	/// Its platform, such as `android`.
	pub platform: String,
}

/// Longest text a history record carries.
pub const HISTORY_TEXT_LIMIT: usize = 1200;

/// How many records a stream holds in a range.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamTally {
	/// The stream.
	pub stream: String,
	/// Records and series batches.
	pub count: u64,
}

/// Delete single records, by id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetRequest {
	/// The records. At most 1000.
	pub ids: Vec<RecordId>,
}

/// Answer to a purge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Purged {
	/// Records deleted.
	pub records: usize,
	/// Series batches deleted.
	pub series: usize,
	/// Derived records deleted with their sources.
	#[serde(default, skip_serializing_if = "is_zero")]
	pub derived: usize,
	/// Media files deleted.
	pub media: usize,
}

/// Whether a purge count is zero, so fresh answers stay short.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &usize) -> bool {
	*n == 0
}

/// State of one capture source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaptureStatus {
	/// Source name, such as `screen` or `audio`.
	pub source: String,
	/// Whether it is running.
	pub running: bool,
	/// Why not, or a recent problem.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub detail: Option<String>,
	/// Records captured since the daemon started.
	pub captured: u64,
	/// When it last captured.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub last: Option<Timestamp>,
}

/// Answer to [`routes::OWNER_STATUS`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
	/// Daemon version.
	pub version: String,
	/// Vault id.
	pub vault_id: String,
	/// How the session that asked was opened.
	pub session: SessionSource,
	/// When the daemon started.
	pub started_at: Timestamp,
	/// Capture sources.
	pub capture: Vec<CaptureStatus>,
	/// Whether the owner paused capture.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub paused: Option<Paused>,
	/// Clients waiting for approval.
	pub pending_clients: usize,
	/// Live grants.
	pub active_grants: usize,
}

/// How long capture is paused for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Paused {
	/// Until the owner resumes it.
	UntilResumed,
	/// Until then.
	Until(Timestamp),
}

/// `POST /v1/owner/capture/pause`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PauseRequest {
	/// Pause (`true`) or resume (`false`).
	pub paused: bool,
	/// End the pause by itself after this many minutes.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub minutes: Option<u32>,
}

/// Answer to `GET` [`routes::OWNER_RELAY`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayState {
	/// The relay the daemon keeps a listener on, if the owner set one.
	pub url: Option<String>,
	/// The daemon's rendezvous id on it, derived from the vault key.
	pub rid: String,
	/// Whether an unused invite is held for the first listen.
	pub invite: bool,
}

/// `POST` [`routes::OWNER_RELAY`]: set a relay (with an optional invite for
/// relays that gate registration), or clear it with `url: null`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelaySetRequest {
	/// The relay address, `wss://host[:port]`; `None` turns the relay off.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub url: Option<String>,
	/// An invite code, on relays that ask for one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub invite: Option<String>,
}

/// Answer to [`routes::CAPTURE_STATUS`]: enough for a menu-bar status line,
/// and nothing that was captured. Counts and capture times stay behind the
/// owner's [`Status`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaptureState {
	/// Daemon version.
	pub version: String,
	/// Capture sources.
	pub sources: Vec<SourceState>,
	/// Whether the owner paused capture.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub paused: Option<Paused>,
}

/// Whether one capture source runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceState {
	/// Source name, such as `screen` or `audio`.
	pub source: String,
	/// Whether it is running.
	pub running: bool,
	/// The permission it is waiting for, if that is why it stopped.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub needs: Option<Permission>,
}

/// A macOS privacy permission a capture source needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
	/// Screen Recording: screenshots and window titles.
	ScreenRecording,
	/// Microphone: speech and the rolling audio buffer.
	Microphone,
}

impl Permission {
	/// The permission a capture source's status detail says it lacks.
	pub fn from_detail(detail: &str) -> Option<Self> {
		let detail = detail.to_ascii_lowercase();
		if !detail.contains("permission") {
			return None;
		}
		if detail.contains("screen recording") {
			Some(Self::ScreenRecording)
		} else if detail.contains("microphone") {
			Some(Self::Microphone)
		} else {
			None
		}
	}
}

impl From<&CaptureStatus> for SourceState {
	fn from(status: &CaptureStatus) -> Self {
		Self {
			source: status.source.clone(),
			running: status.running,
			needs: status.detail.as_deref().and_then(Permission::from_detail),
		}
	}
}

/// `POST /v1/audio/rename`: give a saved clip a new title.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameClip {
	/// The clip's record.
	pub id: RecordId,
	/// Its new title.
	pub title: String,
}

/// A claim as served to a client. Text is sanitised and redacted like every
/// other served text; evidence and confidence appear only when the grant may
/// read the profile, and evidence ids the grant could not read are never
/// included.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClaimView {
	/// The claim's id.
	pub id: ClaimId,
	/// Who it is about.
	pub subject: String,
	/// What sort of claim.
	pub kind: ClaimKind,
	/// The statement, in natural language.
	pub statement: String,
	/// Its dotted topic key, if any.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub topic: Option<String>,
	/// Where the claim came from.
	pub authority: Authority,
	/// How sure Quant is, from 0 to 1.
	pub confidence: f32,
	/// Sensitivity classes.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub classes: Vec<Class>,
	/// Where the claim stands. Served claims are always active.
	pub status: ClaimStatus,
	/// From when it holds, if bounded.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub valid_from: Option<Timestamp>,
	/// Until when it holds, if bounded.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub valid_to: Option<Timestamp>,
	/// The records it is grounded in, at read level and above.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub evidence: Vec<RecordId>,
	/// When it was created.
	pub created_at: Timestamp,
	/// When it last changed.
	pub updated_at: Timestamp,
}

/// Answer to [`routes::MEMORY_PROFILE`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileClaims {
	/// The level of detail the grant allows on `memory.profile`.
	pub level: Level,
	/// The claims. At summary level only what the owner stated themselves;
	/// at read level everything active, with evidence.
	pub claims: Vec<ClaimView>,
}

/// One claim an agent proposes about the owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClaimProposal {
	/// The statement, in natural language, 1 to 500 characters.
	pub statement: String,
	/// What sort of claim; defaults to `fact`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub kind: Option<ClaimKind>,
	/// A short dotted key such as `coffee.timing`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub topic: Option<String>,
	/// Who it is about; defaults to `me`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub subject: Option<String>,
	/// Sensitivity classes.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub classes: Vec<Class>,
	/// How sure the agent is, from 0 to 1; defaults to 0.5.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub confidence: Option<f32>,
	/// Records the claim is grounded in. Every id must name a record the
	/// grant may read; otherwise the whole request fails as not found.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub evidence: Vec<RecordId>,
}

/// Ask to propose claims. A proposal is stored as held, invisible to every
/// client but the owner, until the owner approves it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProposeRequest {
	/// The claims to propose.
	pub claims: Vec<ClaimProposal>,
}

/// Answer to [`routes::MEMORY_PROPOSALS`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposed {
	/// The stored claims' ids.
	pub claims: Vec<ClaimId>,
}

/// Ask for a context packet sized to one task.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextRequest {
	/// What the agent is doing, used to pick matching claims and records.
	pub task: String,
	/// Rough token budget for the packet; clamped to 200..=8000, default
	/// 1500. Tokens are estimated as characters / 4.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub budget_tokens: Option<u32>,
}

/// One section of a context packet, and whether it was included in full.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContextSection<T> {
	/// Some items were included.
	pub included: bool,
	/// The grant cannot see this section at all.
	pub withheld: bool,
	/// The budget ran out before the section was complete.
	pub cut: bool,
	/// How many items were included.
	pub count: usize,
	/// The items.
	pub items: Vec<T>,
}

/// Answer to [`routes::CONTEXT`]: profile claims, then recent memory texts,
/// then matching records, each only where the grant allows and while the
/// budget lasts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Context {
	/// The budget after clamping.
	pub budget_tokens: u32,
	/// Rough tokens used, as characters / 4.
	pub used_tokens: u32,
	/// Profile claims: those matching the task first, then by authority and
	/// confidence.
	pub profile: ContextSection<ClaimView>,
	/// The latest `memory.daily` and the last 24 hours of `memory.episode`
	/// texts.
	pub memory: ContextSection<ServedRecord>,
	/// Records matching the task's terms, through the search path.
	pub records: ContextSection<ServedRecord>,
}

/// A claim the owner states directly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnerClaimRequest {
	/// The statement, in the owner's words.
	pub statement: String,
	/// What sort of claim; defaults to `preference`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub kind: Option<ClaimKind>,
	/// A short dotted key such as `coffee.timing`. When given, active claims
	/// with the same subject and topic and a lower authority are superseded
	/// by this one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub topic: Option<String>,
	/// Who it is about; defaults to `me`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub subject: Option<String>,
	/// Sensitivity classes.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub classes: Vec<Class>,
}

/// Filter the owner's claim list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClaimListRequest {
	/// Only this status.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub status: Option<ClaimStatus>,
	/// Only this authority.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub authority: Option<Authority>,
	/// Only this kind.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub kind: Option<ClaimKind>,
	/// Only this subject.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub subject: Option<String>,
	/// Only this topic.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub topic: Option<String>,
	/// Most claims.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub limit: Option<usize>,
}

/// Act on one claim by id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimActionRequest {
	/// The claim.
	pub id: ClaimId,
}

/// Replace a claim with the owner's correction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimCorrectRequest {
	/// The claim being corrected.
	pub id: ClaimId,
	/// The corrected statement, in the owner's words.
	pub statement: String,
}

/// `POST` [`routes::QUESTIONS`]: open a question. The caller gets an id to
/// carry on the reads that answer it and to record the answer under.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOpen {
	/// The question, in the caller's own words, 1 to 2,000 characters.
	pub question: String,
	/// Why the caller needs vault data to answer it, 8 to 500 characters.
	pub purpose: String,
	/// The model actually running this session, when it differs from the
	/// one given at pairing.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub model: Option<String>,
}

/// Answer to [`routes::QUESTIONS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOpened {
	/// The question's id.
	pub id: QuestionId,
}

/// `POST` [`routes::QUESTION_ANSWER`]: record the answer. Only the client
/// that opened the question may answer it; every cited record must be one
/// it could read, or the whole request fails as not found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionAnswer {
	/// The answer, 1 to 8,000 characters.
	pub answer: String,
	/// Records the answer rests on.
	#[serde(default)]
	pub citations: Vec<RecordId>,
}

/// Where a question stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionStatus {
	/// Opened, not yet answered.
	Open,
	/// Answered, with citations and a record of what was served.
	Answered,
	/// Left unanswered for 24 hours and closed by the vault.
	Abandoned,
}

impl QuestionStatus {
	/// The stored name.
	pub fn as_str(self) -> &'static str {
		match self {
			QuestionStatus::Open => "open",
			QuestionStatus::Answered => "answered",
			QuestionStatus::Abandoned => "abandoned",
		}
	}

	/// Parse the stored name.
	pub fn parse(s: &str) -> Option<Self> {
		match s {
			"open" => Some(QuestionStatus::Open),
			"answered" => Some(QuestionStatus::Answered),
			"abandoned" => Some(QuestionStatus::Abandoned),
			_ => None,
		}
	}
}

/// A question as it is served: to the owner in full, to the client that
/// asked it with the answer redacted like any other text, never to anyone
/// else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionView {
	/// The question's id.
	pub id: QuestionId,
	/// The client that asked.
	pub client: ClientId,
	/// The grant it asked under.
	pub grant: GrantId,
	/// When it was asked.
	pub asked_at: Timestamp,
	/// The question.
	pub question: String,
	/// The purpose given for it.
	pub purpose: String,
	/// The model that ran the session, when it said.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub model: Option<String>,
	/// Where it stands.
	pub status: QuestionStatus,
	/// The answer, once given.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub answer: Option<String>,
	/// When it was answered.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub answered_at: Option<Timestamp>,
	/// Records the answer cites.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub citations: Vec<RecordId>,
	/// Records served under this question.
	pub records: u64,
	/// Bytes served under this question.
	pub bytes: u64,
}

/// `POST` [`routes::OWNER_QUESTIONS`]: list questions, recent first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionListRequest {
	/// Most questions (default 50, at most 500).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub limit: Option<usize>,
	/// Only this client's questions.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub client: Option<ClientId>,
}

/// `POST` [`routes::OWNER_QUESTION_TRAIL`]: one question's full trail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionTrailRequest {
	/// The question.
	pub id: QuestionId,
}

/// Answer to [`routes::OWNER_QUESTION_TRAIL`]: the question, its answer,
/// and every audit entry that carried its id — what was asked for, what
/// was served, and what was withheld.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestionTrail {
	/// The question, its answer, and its totals.
	pub question: QuestionView,
	/// The audit entries for it, oldest first.
	pub entries: Vec<AuditEntry>,
}

/// A companion message id. It shares the questions ledger's id type, which
/// serialises as a bare UUID and accepts the `ques_` prefix when parsing, but
/// companion messages live in their own mailbox: they never appear in
/// [`routes::QUESTIONS_MINE`], and a message id is not a question id on any
/// data route.
pub type CompanionMessageId = QuestionId;

/// One approved agent a companion client may address, as the companion sees
/// it: no scopes, limits, or history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompanionAgent {
	/// The agent client's id.
	pub id: ClientId,
	/// The name the owner approved.
	pub name: String,
	/// What the agent said it was when it paired.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub agent: Option<AgentIdentity>,
}

/// `POST` [`routes::COMPANION_MESSAGES`]: ask one approved agent a question.
/// Only a client paired as a device or app, holding the explicit
/// `companion:write` scope, may send.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionSend {
	/// The approved agent to ask.
	pub to: ClientId,
	/// The question, 1 to 2,000 characters.
	pub question: String,
	/// Why the companion is asking, 8 to 500 characters when present.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub purpose: Option<String>,
	/// An idempotency key, 8 to 64 characters of `[A-Za-z0-9._:-]`. Generate
	/// one when composing and reuse it when retrying: the vault returns the
	/// original message instead of creating a second question.
	pub dedupe: String,
}

/// `POST` [`routes::INBOX_ANSWER`]: the addressed agent's actual reply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionAnswer {
	/// The answer, 1 to 8,000 characters.
	pub answer: String,
	/// Records the answer rests on, each readable by the agent's grant.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub citations: Vec<RecordId>,
}

/// Where a companion message stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompanionMessageStatus {
	/// Waiting for the addressed agent to pull it.
	Open,
	/// Answered by the addressed agent.
	Answered,
	/// Left unanswered for seven days, or closed because either side's
	/// grant was revoked or the companion lost `companion:write`.
	Abandoned,
}

/// A companion message as served. The requester sees its own submissions
/// and replies; the addressed agent sees open messages in its inbox. Nobody
/// else sees either side of the conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanionMessageView {
	/// The message's id.
	pub id: CompanionMessageId,
	/// The companion client that asked.
	pub from: ClientId,
	/// Its name.
	pub from_name: String,
	/// The approved agent addressed.
	pub to: ClientId,
	/// Its name.
	pub to_name: String,
	/// When it was submitted.
	pub submitted_at: Timestamp,
	/// The question, sanitised and redacted for the reader.
	pub question: String,
	/// The purpose the companion gave, when it gave one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub purpose: Option<String>,
	/// Where it stands.
	pub status: CompanionMessageStatus,
	/// The agent's actual reply, once it answered. A missing answer means
	/// no agent has replied; the vault never invents one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub answer: Option<String>,
	/// When the agent answered.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub answered_at: Option<Timestamp>,
	/// Records the reply cites.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub citations: Vec<RecordId>,
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_device_message_binds_the_vault_and_challenge() {
		let message = owner_unlock_message("abc123", "Q0hBTExFTkdF");
		assert_eq!(
			message,
			b"quant owner unlock v1\nabc123\nQ0hBTExFTkdF".to_vec()
		);
		assert_ne!(message, owner_unlock_message("other", "Q0hBTExFTkdF"));
		assert_ne!(message, owner_unlock_message("abc123", "WRONG"));
	}

	#[test]
	fn permission_details_name_the_missing_permission() {
		assert_eq!(
			Permission::from_detail("screen recording permission not granted"),
			Some(Permission::ScreenRecording)
		);
		assert_eq!(
			Permission::from_detail(
				"window titles unavailable: screen recording permission not granted"
			),
			Some(Permission::ScreenRecording)
		);
		assert_eq!(
			Permission::from_detail("microphone permission not granted"),
			Some(Permission::Microphone)
		);
		assert_eq!(Permission::from_detail("microphone error: busy"), None);
		assert_eq!(Permission::from_detail("paused: idle"), None);
	}

	#[test]
	fn hello_deserializes_without_tls_address_for_backward_compatibility() {
		let legacy =
			r#"{"service":"quant","version":"0.1.0","vault_id":"v1","tls_fingerprint":"abc"}"#;
		let parsed: Hello = serde_json::from_str(legacy).unwrap();
		assert_eq!(parsed.tls_fingerprint.as_deref(), Some("abc"));
		assert_eq!(parsed.tls_address, None);
		assert!(
			!serde_json::to_string(&parsed)
				.unwrap()
				.contains("tls_address")
		);

		let with_addr = Hello {
			tls_address: Some("0.0.0.0:9000".into()),
			..parsed
		};
		let json = serde_json::to_string(&with_addr).unwrap();
		assert_eq!(serde_json::from_str::<Hello>(&json).unwrap(), with_addr);
	}
}
