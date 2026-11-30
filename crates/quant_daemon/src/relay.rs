//! The relay listener: one outbound WebSocket that brings the daemon to its
//! clients wherever they are, without opening a port.
//!
//! The daemon derives an Ed25519 key from the vault key and proves ownership
//! of the rendezvous id by signing the relay's challenge, so nobody else can
//! take its place. When a client connects, the relay says so on the control
//! socket; the daemon opens a second WebSocket, authenticates it the same
//! way, and then runs the same TLS acceptor and the same router as
//! [`serve_tls`](crate::serve_tls) over it. Relay traffic is therefore never
//! a byte more trusted than LAN traffic: the same pinned certificate, the
//! same signed requests, the same grants.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State as AxumState;
use hyper_util::rt::TokioExecutor;
use hyper_util::rt::TokioIo;
use hyper_util::server::conn::auto::Builder;
use hyper_util::service::TowerToHyperService;
use quant_api::RelaySetRequest;
use quant_api::RelayState;
use quant_relay::RelayKey;
use quant_relay::RelayUrl;
use quant_relay::dial;
use quant_relay::dial::ControlFrame;
use quant_relay::dial::WsStream;
use quant_relay::proto;
use quant_relay::proto::OpenNotice;
use quant_store::Store;
use quant_store::StoreError;
use serde_json::json;
use tokio::sync::Notify;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::State;
use crate::authn::Owner;
use crate::error::ApiResult;
use crate::error::Error;
use crate::owner::owner_audit;
use crate::router;
use crate::tls::TlsIdentity;

type Shared = AxumState<Arc<State>>;

/// How long to wait for an accepted relay stream to finish its TLS
/// handshake, like the TCP listener does.
const TLS_HANDSHAKE: Duration = Duration::from_secs(10);

/// The most relay connections served at once. The relay already limits
/// each rendezvous id, but a relay that misbehaves must not be able to make
/// this machine open sockets without end.
const MAX_CONNECTIONS: usize = 32;

/// Number of pre-warmed standby sockets kept authenticated on the relay so
/// cold client connections start TLS in 0 daemon-dial RTTs.
const STANDBY_TARGET: usize = 2;

/// Control socket keepalive interval and maximum wait for a Pong reply.
const CONTROL_PING_INTERVAL: Duration = Duration::from_secs(30);
const CONTROL_PONG_TIMEOUT: Duration = Duration::from_secs(15);

/// The relay the daemon listens on, from the vault's meta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayConfig {
	/// Where the relay lives.
	pub url: RelayUrl,
	/// An invite, for relays that gate first registration.
	pub invite: Option<String>,
}

/// Read the relay settings. `None` until the owner sets one.
pub fn config(store: &Store) -> Result<Option<RelayConfig>, StoreError> {
	let Some(url) = store.meta("relay.url")?.filter(|url| !url.is_empty()) else {
		return Ok(None);
	};
	let url = RelayUrl::parse(&url).map_err(|_| StoreError::Invalid("relay.url".into()))?;
	let invite = store
		.meta("relay.invite")?
		.filter(|invite| !invite.is_empty());
	Ok(Some(RelayConfig { url, invite }))
}

/// Store (or, with `None`, clear) the relay settings.
fn set_config(store: &Store, config: Option<&RelayConfig>) -> Result<(), StoreError> {
	if let Some(config) = config {
		store.set_meta("relay.url", &config.url.to_string())?;
		let invite = config.invite.as_deref().unwrap_or_default();
		store.set_meta("relay.invite", invite)?;
	} else {
		store.set_meta("relay.url", "")?;
		store.set_meta("relay.invite", "")?;
	}
	Ok(())
}

/// `GET /v1/owner/relay`
pub async fn owner_state(
	AxumState(state): Shared,
	_owner: Owner,
) -> ApiResult<axum::Json<RelayState>> {
	let config = config(&state.vault.store)?;
	Ok(axum::Json(RelayState {
		rid: state.relay_key.rid(),
		url: config.as_ref().map(|config| config.url.to_string()),
		invite: config.is_some_and(|config| config.invite.is_some()),
	}))
}

/// `POST /v1/owner/relay`
pub async fn owner_set(
	AxumState(state): Shared,
	owner: Owner,
	axum::Json(body): axum::Json<RelaySetRequest>,
) -> ApiResult<axum::Json<RelayState>> {
	let config = match body.url {
		None => None,
		Some(text) => {
			let url = RelayUrl::parse(&text)
				.map_err(|error| Error::Invalid(format!("{error}; try wss://relay.example.com")))?;
			Some(RelayConfig {
				url,
				invite: body.invite.filter(|invite| !invite.is_empty()),
			})
		}
	};
	set_config(&state.vault.store, config.as_ref())?;
	let action = if config.is_some() {
		"relay.set"
	} else {
		"relay.off"
	};
	let detail = match &config {
		Some(config) => json!({ "url": config.url.to_string(), "invite": config.invite.is_some() }),
		None => json!({}),
	};
	owner_audit(&state, action, "relay", detail)?;
	owner_state(AxumState(state), owner).await
}

/// Keep a listener on the relay named in the vault's meta until `shutdown`.
/// The settings are re-read whenever the connection drops, so `quant relay
/// set` and `quant relay off` take effect without restarting the daemon.
pub async fn listen(state: Arc<State>, shutdown: impl Future<Output = ()> + Send + 'static) {
	let mut shutdown = Box::pin(shutdown);
	let mut backoff = Duration::from_secs(1);
	let mut cached_acceptor: Option<TlsAcceptor> = None;
	let app_router = router(Arc::clone(&state));
	loop {
		// The acceptor and router are the ones every connection shares.
		let config = match config(&state.vault.store) {
			Ok(Some(config)) => config,
			Ok(None) => return,
			Err(error) => {
				tracing::warn!(%error, "could not read the relay settings");
				return;
			}
		};
		let acceptor = if let Some(existing) = &cached_acceptor {
			Ok(existing.clone())
		} else {
			let built = TlsIdentity::load_or_create(&state.vault.store)
				.map_err(std::io::Error::other)
				.and_then(|identity| identity.acceptor().map_err(std::io::Error::other));
			if let Ok(ref acc) = built {
				cached_acceptor = Some(acc.clone());
			}
			built
		};
		let mut established = false;
		let outcome = match acceptor {
			Ok(acceptor) => {
				tokio::select! {
					outcome = one_connection(
						Arc::clone(&state),
						&config,
						acceptor,
						app_router.clone(),
						&mut established,
					) => outcome,
					() = &mut shutdown => return,
				}
			}
			Err(error) => Err(std::io::Error::other(error)),
		};
		if established {
			backoff = Duration::from_secs(1);
		}
		if outcome.is_err() {
			tracing::debug!(url = %config.url, ?outcome, "relay connection ended");
		}
		// Reconnect with exponential backoff and jitter, unless we are
		// stopping or the owner turned the relay off.
		let wait = backoff + jitter(backoff);
		backoff = (backoff * 2).min(Duration::from_secs(60));
		tokio::select! {
			() = &mut shutdown => return,
			() = tokio::time::sleep(wait) => {}
		}
	}
}

/// A random wait of up to half the backoff, so daemons reconnecting after a
/// relay restart do not line up.
fn jitter(backoff: Duration) -> Duration {
	let mut bytes = [0u8; 8];
	if getrandom::fill(&mut bytes).is_err() {
		return Duration::ZERO;
	}
	let half = u64::try_from(backoff.as_millis() / 2)
		.unwrap_or(u64::MAX)
		.max(1);
	Duration::from_millis(u64::from_le_bytes(bytes) % half)
}

/// Whether `conn` looks like a connection id the relay makes (a UUID), so
/// nothing else is put into the accept URL.
fn valid_conn(conn: &str) -> bool {
	conn.len() == 36 && conn.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

struct StandbyGuard(Arc<Notify>);

impl Drop for StandbyGuard {
	fn drop(&mut self) {
		self.0.notify_waiters();
	}
}

async fn one_connection(
	state: Arc<State>,
	config: &RelayConfig,
	acceptor: TlsAcceptor,
	app_router: Router,
	established: &mut bool,
) -> std::io::Result<()> {
	let mut socket = dial::dial_control(&config.url.listen()).await?;
	dial::listen_handshake(
		&mut socket,
		&config.url.authority,
		&state.relay_key,
		config.invite.as_deref(),
	)
	.await?;
	*established = true;
	let rid = state.relay_key.rid();
	tracing::info!(url = %config.url, %rid, "relay listener up");

	let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
	let standby_slots = Arc::new(tokio::sync::Semaphore::new(STANDBY_TARGET));
	let standby_cancel = Arc::new(Notify::new());
	let (replenish_tx, mut replenish_rx) = tokio::sync::mpsc::channel::<()>(STANDBY_TARGET * 2);
	// Dropping this guard on exit or shutdown tears down idle standby tasks.
	let _standby_guard = StandbyGuard(Arc::clone(&standby_cancel));

	// Pre-warm standby data sockets so cold clients skip the daemon dial RTT.
	for _ in 0..STANDBY_TARGET {
		spawn_standby(
			config.url.clone(),
			rid.clone(),
			RelayKey::clone(&state.relay_key),
			acceptor.clone(),
			app_router.clone(),
			Arc::clone(&slots),
			Arc::clone(&standby_slots),
			Arc::clone(&standby_cancel),
			replenish_tx.clone(),
		);
	}

	let mut awaiting_pong = false;
	let timer = tokio::time::sleep(CONTROL_PING_INTERVAL);
	tokio::pin!(timer);
	loop {
		tokio::select! {
			Some(()) = replenish_rx.recv() => {
				spawn_standby(
					config.url.clone(),
					rid.clone(),
					RelayKey::clone(&state.relay_key),
					acceptor.clone(),
					app_router.clone(),
					Arc::clone(&slots),
					Arc::clone(&standby_slots),
					Arc::clone(&standby_cancel),
					replenish_tx.clone(),
				);
			}
			() = &mut timer => {
				if awaiting_pong {
					return Err(std::io::Error::new(
						std::io::ErrorKind::TimedOut,
						"relay control socket missed pong",
					));
				}
				dial::ping(&mut socket).await?;
				awaiting_pong = true;
				timer.as_mut().reset(tokio::time::Instant::now() + CONTROL_PONG_TIMEOUT);
			}
			frame = dial::recv_control::<OpenNotice>(&mut socket) => match frame {
				Ok(ControlFrame::Alive) => {
					awaiting_pong = false;
					timer.as_mut().reset(tokio::time::Instant::now() + CONTROL_PING_INTERVAL);
				}
				Ok(ControlFrame::Text(notice)) => {
					awaiting_pong = false;
					timer.as_mut().reset(tokio::time::Instant::now() + CONTROL_PING_INTERVAL);
					if notice.open == proto::STANDBY_OPEN {
						spawn_standby(
							config.url.clone(),
							rid.clone(),
							RelayKey::clone(&state.relay_key),
							acceptor.clone(),
							app_router.clone(),
							Arc::clone(&slots),
							Arc::clone(&standby_slots),
							Arc::clone(&standby_cancel),
							replenish_tx.clone(),
						);
						continue;
					}
					let conn = notice.open;
					let challenge = notice.challenge;
					// Over the cap, or not an id the relay would make: let the
					// client's connect time out on the relay instead.
					let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
						tracing::debug!(%conn, "too many relay connections; ignoring one");
						continue;
					};
					if !valid_conn(&conn) {
						continue;
					}
					let url = config.url.clone();
					let router = app_router.clone();
					let acceptor = acceptor.clone();
					let key = RelayKey::clone(&state.relay_key);
					tokio::spawn(async move {
						accept_connection(url, conn, challenge, key, acceptor, router).await;
						drop(slot);
					});
				}
				_ => return Err(std::io::Error::new(
					std::io::ErrorKind::UnexpectedEof,
					"the relay closed the control socket",
				)),
			},
		}
	}
}

#[expect(
	clippy::too_many_arguments,
	reason = "standby task carries owned handles into tokio::spawn"
)]
fn spawn_standby(
	url: RelayUrl,
	rid: String,
	key: RelayKey,
	acceptor: TlsAcceptor,
	router: Router,
	slots: Arc<tokio::sync::Semaphore>,
	standby_slots: Arc<tokio::sync::Semaphore>,
	cancel: Arc<Notify>,
	replenish: tokio::sync::mpsc::Sender<()>,
) {
	let Ok(standby_permit) = standby_slots.try_acquire_owned() else {
		return;
	};
	tokio::spawn(async move {
		let mut socket = match dial::dial(&url.standby(&rid)).await {
			Ok(socket) => socket,
			Err(error) => {
				tracing::debug!(%error, "could not open standby relay socket");
				return;
			}
		};
		if let Err(error) = dial::standby_handshake(&mut socket, &url.authority, &rid, &key).await {
			tracing::debug!(%error, "relay standby handshake failed");
			return;
		}
		let first = tokio::select! {
			biased;
			() = cancel.notified() => {
				dial::close(&mut socket).await;
				return;
			}
			first = dial::wait_for_first_binary(&mut socket) => match first {
				Ok(Some(bytes)) => bytes,
				Ok(None) => {
					drop(standby_permit);
					let _ = replenish.try_send(());
					return;
				}
				Err(error) => {
					tracing::debug!(%error, "relay standby socket ended before activation");
					return;
				}
			}
		};
		// The standby socket is now active: release the standby slot and ask
		// the control loop to replenish immediately, then claim an active slot.
		drop(standby_permit);
		let _ = replenish.try_send(());
		let Ok(slot) = slots.try_acquire_owned() else {
			dial::close(&mut socket).await;
			return;
		};
		let stream = WsStream::with_initial(socket, first);
		serve_accepted(stream, "standby", acceptor, router).await;
		drop(slot);
	});
}

/// Open `/v1/accept/<conn>` for a waiting client and serve it exactly as the
/// TLS listener would. Uses 0-RTT header authentication when the relay
/// pre-issued a challenge inside `OpenNotice`.
async fn accept_connection(
	url: RelayUrl,
	conn: String,
	challenge: Option<String>,
	key: RelayKey,
	acceptor: TlsAcceptor,
	router: Router,
) {
	let socket = if let Some(challenge_bytes) =
		challenge.as_deref().and_then(proto::challenge_bytes)
	{
		let signature = key.sign_accept_header(&url.authority, &conn, &challenge_bytes);
		match dial::dial_with_header(
			&url.accept(&conn),
			proto::ACCEPT_SIGNATURE_HEADER,
			&signature,
		)
		.await
		{
			Ok(socket) => socket,
			Err(error) => {
				tracing::debug!(%error, %conn, "could not 0-RTT accept a relay connection");
				return;
			}
		}
	} else {
		let mut socket = match dial::dial(&url.accept(&conn)).await {
			Ok(socket) => socket,
			Err(error) => {
				tracing::debug!(%error, %conn, "could not accept a relay connection");
				return;
			}
		};
		if let Err(error) = dial::accept_handshake(&mut socket, &url.authority, &conn, &key).await {
			tracing::debug!(%error, %conn, "relay accept handshake failed");
			return;
		}
		socket
	};
	serve_accepted(WsStream::new(socket), &conn, acceptor, router).await;
}

async fn serve_accepted(stream: WsStream, conn: &str, acceptor: TlsAcceptor, router: Router) {
	let tls = match tokio::time::timeout(TLS_HANDSHAKE, acceptor.accept(stream)).await {
		Ok(Ok(tls)) => tls,
		Ok(Err(error)) => {
			tracing::debug!(%error, %conn, "relay tls handshake failed");
			return;
		}
		Err(_) => {
			tracing::debug!(%conn, "relay tls handshake timed out");
			return;
		}
	};
	if let Err(error) = serve(tls, router).await {
		tracing::debug!(%error, %conn, "relay connection ended");
	}
}

/// HTTP over one already-authenticated stream, the same router as
/// [`serve_tls`](crate::serve_tls).
async fn serve<S>(stream: TlsStream<S>, router: Router) -> std::io::Result<()>
where
	S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
	let service = TowerToHyperService::new(router);
	let mut builder = Builder::new(TokioExecutor::new());
	builder
		.http2()
		.initial_stream_window_size(Some(2 * 1024 * 1024))
		.initial_connection_window_size(Some(4 * 1024 * 1024))
		.max_frame_size(Some(65_536));
	builder
		.serve_connection_with_upgrades(TokioIo::new(stream), service)
		.await
		.map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn jitter_stays_under_half_the_backoff() {
		for _ in 0..100 {
			assert!(jitter(Duration::from_secs(8)) < Duration::from_secs(4));
		}
		assert_eq!(jitter(Duration::ZERO), Duration::ZERO);
	}

	#[test]
	fn only_relay_connection_ids_are_accepted() {
		assert!(valid_conn("0190f5d2-7c1a-7b3e-9a4f-2d6c8e1b5a70"));
		assert!(!valid_conn("../listen"));
		assert!(!valid_conn("0190f5d2-7c1a-7b3e-9a4f-2d6c8e1b5a70?x"));
	}
}
