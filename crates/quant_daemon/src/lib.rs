//! `quantd`, the Quant daemon.
//!
//! It holds the unlocked vault, runs capture sources, and serves the API in
//! [`quant_api`] on a Unix socket only the owner's account can open. Clients
//! sign every request with their own key and are held to the grant the owner
//! approved; owner actions need the passphrase, or an enrolled owner device
//! that signs after a biometric check.

pub mod ambient;
pub mod audio_save;
mod authn;
pub mod calls;
pub mod capture;
mod claims;
mod companion;
mod error;
mod history;
mod ingest;
pub mod learning;
mod memory;
mod owner;
mod owner_devices;
pub mod query;
mod questions;
pub mod relay;
mod state;
pub mod tls;

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::header;
use axum::middleware;
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use flate2::Compression;
use flate2::write::GzEncoder;
use jiff::Timestamp;
use quant_api::routes;
pub use state::State;

/// Minimum response body size in bytes before gzip compression is applied.
const GZIP_MIN_BYTES: usize = 256;

fn accepts_gzip(headers: &axum::http::HeaderMap) -> bool {
	headers
		.get(header::ACCEPT_ENCODING)
		.and_then(|v| v.to_str().ok())
		.is_some_and(|v| {
			v.split(',').any(|part| {
				part.split(';')
					.next()
					.unwrap_or("")
					.trim()
					.eq_ignore_ascii_case("gzip")
			})
		})
}

fn is_compressible(headers: &axum::http::HeaderMap) -> bool {
	if headers.contains_key(header::CONTENT_ENCODING) {
		return false;
	}
	headers
		.get(header::CONTENT_TYPE)
		.and_then(|v| v.to_str().ok())
		.is_some_and(|ct| {
			ct.starts_with("application/json")
				|| ct.starts_with(quant_api::series_bin::SERIES_BIN_MIME)
				|| ct.starts_with("text/")
		})
}

async fn compress_response(request: Request, next: Next) -> Response {
	let wants_gzip = accepts_gzip(request.headers());
	let response = next.run(request).await;
	if !wants_gzip || !is_compressible(response.headers()) {
		return response;
	}
	let (mut parts, body) = response.into_parts();
	let Ok(bytes) = axum::body::to_bytes(body, authn::MAX_BODY * 2).await else {
		return Response::from_parts(parts, Body::empty());
	};
	if bytes.len() < GZIP_MIN_BYTES {
		return Response::from_parts(parts, Body::from(bytes));
	}
	let mut encoder = GzEncoder::new(Vec::with_capacity(bytes.len() / 2), Compression::fast());
	if encoder.write_all(&bytes).is_ok()
		&& let Ok(compressed) = encoder.finish()
		&& compressed.len() < bytes.len()
	{
		parts
			.headers
			.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
		parts
			.headers
			.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
		parts.headers.remove(header::CONTENT_LENGTH);
		return Response::from_parts(parts, Body::from(compressed));
	}
	Response::from_parts(parts, Body::from(bytes))
}

/// The API router over shared state.
pub fn router(state: Arc<State>) -> Router {
	Router::new()
		.route(routes::HELLO, get(owner::hello))
		.route(routes::PAIR, post(owner::pair))
		.route(routes::ME, get(query::me))
		.route(routes::STREAMS, get(query::streams))
		.route(routes::OVERVIEW, post(query::overview))
		.route(routes::RECORDS, post(query::records))
		.route(routes::SEARCH, post(query::search))
		.route(routes::SERIES, post(query::series))
		.route(routes::DURATIONS, post(query::durations))
		.route(&format!("{}/{{hash}}", routes::MEDIA), get(query::media))
		.route(routes::INGEST_RECORDS, post(ingest::records))
		.route(routes::INGEST_SERIES, post(ingest::series))
		.route(routes::INGEST_MEDIA, post(ingest::media))
		.route(routes::AUDIT, post(owner::client_audit))
		.route(routes::AUDIO_SAVE, post(audio_save::save))
		.route(routes::OWNER_AUDIO_SAVE, post(audio_save::owner_save))
		.route(routes::AUDIO_RENAME, post(audio_save::rename))
		.route(routes::CAPTURE_STATUS, get(query::capture_status))
		.route(routes::OWNER_UNLOCK, post(owner::unlock))
		.route(routes::OWNER_CHALLENGE, get(owner_devices::challenge))
		.route(
			routes::OWNER_UNLOCK_DEVICE,
			post(owner_devices::unlock_device),
		)
		.route(
			routes::OWNER_DEVICES,
			get(owner_devices::devices).post(owner_devices::enrol),
		)
		.route(routes::OWNER_DEVICE_REVOKE, post(owner_devices::revoke))
		.route(routes::OWNER_LOCK, post(owner::lock))
		.route(routes::OWNER_CLIENTS, get(owner::clients))
		.route(routes::OWNER_GRANTS, get(owner::grants))
		.route(routes::OWNER_APPROVE, post(owner::approve))
		.route(routes::OWNER_DENY, post(owner::deny))
		.route(routes::OWNER_REVOKE, post(owner::revoke))
		.route(routes::OWNER_PURGE, post(owner::purge))
		.route(routes::OWNER_HISTORY, post(history::history))
		.route(routes::OWNER_CALL, post(calls::detail))
		.route(routes::OWNER_FORGET, post(history::forget))
		.route(routes::OWNER_AUDIT, post(owner::audit))
		.route(routes::OWNER_STATUS, get(owner::status))
		.route(routes::OWNER_STREAMS, post(owner::register_stream))
		.route(
			routes::OWNER_DERIVE,
			get(owner::derive_config).post(owner::set_derive_config),
		)
		.route(
			routes::OWNER_CAPTURE,
			get(owner::capture_config).post(owner::set_capture_config),
		)
		.route(routes::OWNER_CAPTURE_PAUSE, post(owner::pause_capture))
		.route(
			routes::OWNER_LEARN,
			get(learning::learn_config).post(learning::set_learn_config),
		)
		.route(
			&format!("{}/off", routes::OWNER_LEARN),
			post(learning::learn_off),
		)
		.route(routes::MEMORY_PROFILE, get(memory::profile))
		.route(routes::MEMORY_PROPOSALS, post(memory::propose))
		.route(routes::CONTEXT, post(memory::context))
		.route(routes::QUESTIONS, post(questions::open))
		.route(routes::QUESTIONS_MINE, get(questions::mine))
		.route(routes::QUESTION_ANSWER, post(questions::answer))
		.route(routes::COMPANION_AGENTS, get(companion::agents))
		.route(
			routes::COMPANION_MESSAGES,
			get(companion::sent).post(companion::send),
		)
		.route(routes::COMPANION_MESSAGE, get(companion::message))
		.route(routes::INBOX, get(companion::inbox))
		.route(routes::INBOX_ANSWER, post(companion::answer))
		.route(routes::OWNER_QUESTIONS, post(questions::owner_list))
		.route(routes::OWNER_QUESTION_TRAIL, post(questions::owner_trail))
		.route(routes::OWNER_CLAIMS, post(claims::tell))
		.route(routes::OWNER_CLAIMS_LIST, post(claims::list))
		.route(routes::OWNER_CLAIM_APPROVE, post(claims::approve))
		.route(routes::OWNER_CLAIM_REJECT, post(claims::reject))
		.route(routes::OWNER_CLAIM_RETRACT, post(claims::retract))
		.route(routes::OWNER_CLAIM_CORRECT, post(claims::correct))
		.route(
			routes::OWNER_RELAY,
			get(relay::owner_state).post(relay::owner_set),
		)
		.layer(middleware::from_fn(compress_response))
		.layer(DefaultBodyLimit::max(authn::MAX_BODY))
		.with_state(state)
}

/// Sweep expired media every so often.
pub fn spawn_maintenance(state: Arc<State>) -> tokio::task::JoinHandle<()> {
	tokio::spawn(async move {
		let mut tick = tokio::time::interval(Duration::from_mins(15));
		loop {
			tick.tick().await;
			let sweeper = Arc::clone(&state);
			match tokio::task::spawn_blocking(move || sweeper.vault.sweep_media(Timestamp::now()))
				.await
			{
				Ok(Ok(0)) => {}
				Ok(Ok(n)) => tracing::info!(files = n, "swept expired media"),
				Ok(Err(error)) => tracing::warn!(%error, "media sweep failed"),
				Err(error) => tracing::warn!(%error, "media sweep panicked"),
			}
		}
	})
}

/// Keep derived memory (posture spans, daily summaries) up to date, every
/// ten minutes, then run the learning jobs — the embedding backfill and,
/// once a day after the day's summary exists, claim extraction. The
/// derivation configuration lives in the vault under `derive.config`, the
/// learning settings under `learn.config`.
pub fn spawn_derivation(state: Arc<State>) -> tokio::task::JoinHandle<()> {
	tokio::spawn(async move {
		let mut tick = tokio::time::interval(Duration::from_mins(10));
		loop {
			tick.tick().await;
			let deriving = Arc::clone(&state);
			let outcome = tokio::task::spawn_blocking(move || {
				let store = &deriving.vault.store;
				let config = store
					.meta("derive.config")?
					.and_then(|json| serde_json::from_str(&json).ok())
					.unwrap_or_default();
				quant_derive::run(
					store,
					&config,
					Timestamp::now(),
					&jiff::tz::TimeZone::system(),
				)
			})
			.await;
			match outcome {
				Ok(Ok(report)) => tracing::debug!(?report, "derived"),
				Ok(Err(error)) => tracing::warn!(%error, "derivation failed"),
				Err(error) => tracing::warn!(%error, "derivation panicked"),
			}
			let learning = Arc::clone(&state);
			if let Err(error) = crate::learning::tick(&learning).await {
				tracing::warn!(%error, "learning failed");
			}
		}
	})
}

/// Serve on a Unix socket at `path`, readable and writable by the owner
/// only. Returns when `shutdown` resolves.
#[cfg(unix)]
pub async fn serve_socket(
	state: Arc<State>,
	path: &Path,
	shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
	use std::os::unix::fs::PermissionsExt;

	if path.exists() {
		// A live daemon answers; a stale socket from a crash does not.
		if tokio::net::UnixStream::connect(path).await.is_ok() {
			return Err(std::io::Error::new(
				std::io::ErrorKind::AddrInUse,
				format!("another quantd is already serving {}", path.display()),
			));
		}
		std::fs::remove_file(path)?;
	}
	let listener = tokio::net::UnixListener::bind(path)?;
	std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
	tracing::info!(socket = %path.display(), "serving");
	let result = axum::serve(listener, router(state))
		.with_graceful_shutdown(shutdown)
		.await;
	let _ = std::fs::remove_file(path);
	result
}

/// Serve on Windows, which has no Unix sockets: over TLS on a loopback
/// port, named with the certificate's fingerprint in the file at `path`
/// (see [`quant_core::paths::write_loopback_endpoint`]). Local clients read
/// the file and pin the certificate. Returns when `shutdown` resolves.
#[cfg(not(unix))]
pub async fn serve_socket(
	state: Arc<State>,
	path: &Path,
	shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
	serve_loopback(state, path, shutdown).await
}

/// Claim the vault for this daemon: a lock on a file beside its socket,
/// held for as long as the returned file is open, and released by the
/// system if the daemon crashes. The holder's process id goes in a `.pid`
/// file beside it. Take it before capturing, so a second
/// daemon for the same vault stops before it records anything twice.
///
/// # Errors
/// `AddrInUse` when another daemon holds it, or the error opening the file.
pub fn claim(socket: &Path) -> std::io::Result<std::fs::File> {
	let lock = std::fs::OpenOptions::new()
		.create(true)
		.truncate(false)
		.write(true)
		.open(socket.with_extension("lock"))?;
	match lock.try_lock() {
		Ok(()) => {
			// Which process holds it, for `quant service` to stop on Windows.
			let _ = std::fs::write(socket.with_extension("pid"), std::process::id().to_string());
			Ok(lock)
		}
		Err(std::fs::TryLockError::WouldBlock) => {
			Err(std::io::Error::new(
				std::io::ErrorKind::AddrInUse,
				format!("another quantd is already serving {}", socket.display()),
			))
		}
		Err(std::fs::TryLockError::Error(error)) => Err(error),
	}
}

/// Serve over TLS on a loopback port, and name it in the file at `path`
/// for local clients: how the daemon serves where there are no Unix
/// sockets. Returns when `shutdown` resolves, removing the file. Call
/// [`claim`] first so only one daemon names itself there.
pub async fn serve_loopback(
	state: Arc<State>,
	path: &Path,
	shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
	let identity =
		tls::TlsIdentity::load_or_create(&state.vault.store).map_err(std::io::Error::other)?;
	let listener = tls::TlsListener::bind(
		std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0)),
		&identity,
	)
	.await?;
	let endpoint = quant_core::paths::LoopbackEndpoint {
		address: listener.local_addr()?,
		fingerprint: identity.fingerprint(),
	};
	quant_core::paths::write_loopback_endpoint(path, &endpoint)?;
	tracing::info!(endpoint = %path.display(), address = %endpoint.address, "serving");
	let result = axum::serve(listener, router(state))
		.with_graceful_shutdown(shutdown)
		.await;
	let _ = std::fs::remove_file(path);
	result
}

/// Serve over TLS on TCP, for phones and other devices on the local
/// network. Devices pin the certificate fingerprint from the pairing link.
pub async fn serve_tls(
	state: Arc<State>,
	address: std::net::SocketAddr,
	identity: &tls::TlsIdentity,
	shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
	let listener = tls::TlsListener::bind(address, identity).await?;
	let bound = listener.local_addr()?;
	*state
		.tls_address
		.write()
		.unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bound);
	*state
		.tls_fingerprint
		.write()
		.unwrap_or_else(std::sync::PoisonError::into_inner) = Some(identity.fingerprint());
	tracing::info!(address = %bound, fingerprint = identity.fingerprint(), "serving tls");
	axum::serve(listener, router(state))
		.with_graceful_shutdown(shutdown)
		.await
}
