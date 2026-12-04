//! The Quant relay server: a leptoskit backend that joins clients to
//! `quant daemon` while seeing only TLS bytes.
//!
//! The WebSocket routes and the limits around them come from
//! `quant_relay::server`, shared with the daemon's tests; this crate adds
//! the deployment parts: serving with `leptoskit_axum`, storage in
//! `leptoskit_db` through [`relay_db`], and the limits read from the
//! environment.

use std::net::SocketAddr;

use leptoskit_axum::GracefulShutdown;
use leptoskit_axum::Readiness;
use leptoskit_axum::axum::Router;
use leptoskit_axum::serve_listener_with;
use quant_relay::Limits;
use quant_relay::RegistrationMode;
use quant_relay::server::RelayOptions;
use quant_relay::store::UnknownRegistrationMode;
use relay_db::RelayDb;

/// Read a number from `name`, falling back to `fallback`.
fn env_parse<T: std::str::FromStr>(name: &str, fallback: T) -> T {
	std::env::var(name)
		.ok()
		.and_then(|value| value.parse().ok())
		.unwrap_or(fallback)
}

/// The registration policy from `RELAY_REGISTRATION`: `invite-only` (the
/// default) or `open`.
///
/// The default is [`RegistrationMode::InviteOnly`] so a relay whose
/// configuration is missing, or whose database is fresh or has been reset,
/// accepts no new rendezvous id until its operator issues an invite. `open` is
/// an explicit choice for a self-hosted relay that wants any daemon proving
/// its key to register; an unknown value fails startup rather than falling
/// back to open.
pub fn registration_from_env() -> std::io::Result<RegistrationMode> {
	match std::env::var("RELAY_REGISTRATION") {
		Ok(value) => {
			value.parse().map_err(|error: UnknownRegistrationMode| {
				std::io::Error::new(std::io::ErrorKind::InvalidInput, error)
			})
		}
		Err(std::env::VarError::NotPresent) => Ok(RegistrationMode::default()),
		Err(error) => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, error)),
	}
}

/// Make sure every invite in `codes` exists, and return the ones added.
///
/// `codes` is `RELAY_INVITES`: codes separated by commas or white space. A
/// host with no way to run `relay invite add` in its container, such as
/// the managed Leptoskit cloud, sets it as a secret instead. A code that is
/// already there, spent or not, is left alone, so restarts never reopen one.
///
/// # Errors
///
/// When the database cannot be read or written.
pub async fn seed_invites(
	db: &leptoskit_db::Db,
	codes: &str,
) -> Result<Vec<String>, leptoskit_db::DbError> {
	let mut added = Vec::new();
	for code in codes
		.split(|c: char| c == ',' || c.is_whitespace())
		.filter(|code| !code.is_empty())
	{
		let known = relay_db::Invite::query()
			.filter(|row| row.code.eq(code))
			.first(db)
			.await?
			.is_some();
		if known || added.iter().any(|seen| seen == code) {
			continue;
		}
		relay_db::NewInvite {
			code: code.to_owned(),
			used_by: None,
			used_at: None,
		}
		.insert(db)
		.await?;
		added.push(code.to_owned());
	}
	Ok(added)
}

/// The limits this relay enforces, from `RELAY_*` environment variables:
/// `RELAY_MAX_CONNECTIONS`, `RELAY_BYTES_PER_DAY`, `RELAY_MAX_FRAME`,
/// `RELAY_IDLE_SECS`, `RELAY_ACCEPT_SECS`, `RELAY_PENDING_CONNECTS`.
pub fn limits_from_env() -> Limits {
	Limits {
		connections: env_parse("RELAY_MAX_CONNECTIONS", Limits::default().connections),
		bytes_per_day: env_parse("RELAY_BYTES_PER_DAY", Limits::default().bytes_per_day),
		max_frame: env_parse("RELAY_MAX_FRAME", Limits::default().max_frame),
		idle_timeout: std::time::Duration::from_secs(env_parse("RELAY_IDLE_SECS", 300)),
		accept_timeout: std::time::Duration::from_secs(env_parse("RELAY_ACCEPT_SECS", 10)),
		pending_connects: env_parse("RELAY_PENDING_CONNECTS", Limits::default().pending_connects),
	}
}

/// The relay's routes over `store`, with the health checks a deploy needs.
pub fn router(store: RelayDb, limits: Limits, readiness: &Readiness) -> Router {
	quant_relay::server::router(RelayOptions {
		store,
		limits,
		frame_hook: None,
	})
	.merge(readiness.routes())
}

/// Where to listen: `LEPTOS_SITE_ADDR`, which `leptoskit serve` and the
/// generated containers set, and 127.0.0.1:3000 otherwise.
pub fn address() -> SocketAddr {
	std::env::var("LEPTOS_SITE_ADDR")
		.ok()
		.and_then(|value| value.parse().ok())
		.unwrap_or_else(|| "127.0.0.1:3000".parse().expect("a valid address"))
}

/// Serve on `listener` until `SIGTERM` or Ctrl-C, draining connections
/// first. Migrations are the caller's: they gate readiness.
pub async fn serve(
	listener: tokio::net::TcpListener,
	store: RelayDb,
	limits: Limits,
	readiness: Readiness,
) -> Result<(), leptoskit_axum::ServeError> {
	let app = router(store, limits, &readiness);
	let shutdown = GracefulShutdown::new().readiness(&readiness);
	serve_listener_with(listener, app, shutdown).await
}
