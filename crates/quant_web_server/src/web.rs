//! Browser session boundary for the three owner web routes.

use std::io;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::extract::Request;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::Method;
use axum::http::StatusCode;
use axum::http::header;
use axum::middleware;
use axum::middleware::Next;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;
use jiff::Timestamp;
use quant_api::Status;
use quant_api::UnlockRequest;
use quant_client::ClientError;
use quant_client::Endpoint;
use quant_client::OwnerSession;
use quant_core::paths;
use serde::Serialize;
use tokio::sync::Mutex;
use tokio::time::timeout;
use zeroize::Zeroizing;

const COOKIE_NAME: &str = "quant_web_session";
const COOKIE_SCOPE: &str = "Path=/api/owner; HttpOnly; SameSite=Strict";
const DAEMON_TIMEOUT: Duration = Duration::from_secs(10);

struct Gateway {
	endpoint: Endpoint,
	host: String,
	origin: String,
	// Serialize operations so browser unlock attempts share the daemon's
	// backoff and logout cannot race a read of the same session.
	session: Mutex<Option<BrowserSession>>,
}

struct BrowserSession {
	handle: blake3::Hash,
	owner: OwnerSession,
}

#[derive(Serialize)]
struct BrowserStatus {
	expires_at: Timestamp,
	status: Status,
}

/// Mount the allowlisted browser API for this listener and local vault.
pub(super) fn router(vault: &Path, address: SocketAddr) -> io::Result<Router> {
	if address.ip() != Ipv4Addr::LOCALHOST {
		return Err(io::Error::new(
			io::ErrorKind::InvalidInput,
			"the owner web API requires IPv4 loopback",
		));
	}

	paths::secure_socket_dir(vault)?;
	let socket = paths::socket_path(vault);
	let directory = socket.parent().expect("the vault socket has a parent");
	let metadata = std::fs::metadata(directory)?;

	// The shared helper checks the long-path fallback. Also require a
	// private vault directory when the socket is beside the vault.
	if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
		return Err(io::Error::new(
			io::ErrorKind::PermissionDenied,
			"the daemon socket directory must be private to the owner",
		));
	}

	let host = if address.port() == 80 {
		address.ip().to_string()
	} else {
		address.to_string()
	};
	let state = Arc::new(Gateway {
		endpoint: Endpoint::Unix(socket),
		origin: format!("http://{host}"),
		host,
		session: Mutex::new(None),
	});

	Ok(Router::new()
		.route("/api/owner/login", post(login))
		.route("/api/owner/status", get(status))
		.route("/api/owner/logout", post(logout))
		.layer(DefaultBodyLimit::max(8 * 1024))
		.layer(middleware::from_fn_with_state(Arc::clone(&state), boundary))
		.with_state(state))
}

/// Require the configured authority for DNS rebinding protection and an
/// exact Origin for writes. The required header also guards reads against
/// cross-origin browser requests that can be sent without a preflight.
async fn boundary(State(state): State<Arc<Gateway>>, request: Request, next: Next) -> Response {
	let headers = request.headers();
	let origins = headers.get_all(header::ORIGIN);
	let origin = request.method() != Method::POST && origins.iter().next().is_none()
		|| has_header(headers, header::ORIGIN, &state.origin);
	let authority = request
		.uri()
		.authority()
		.is_none_or(|authority| authority.as_str() == state.host);

	let mut response = if origin
		&& authority
		&& request.uri().query().is_none()
		&& has_header(headers, header::HOST, &state.host)
		&& has_header(headers, "x-quant-web", "1")
	{
		next.run(request).await
	} else {
		StatusCode::FORBIDDEN.into_response()
	};

	let headers = response.headers_mut();
	headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
	headers.insert(
		header::REFERRER_POLICY,
		HeaderValue::from_static("no-referrer"),
	);
	headers.insert(
		header::X_CONTENT_TYPE_OPTIONS,
		HeaderValue::from_static("nosniff"),
	);
	response
}

/// Reject duplicate values as well as mismatched values.
fn has_header(
	headers: &HeaderMap,
	name: impl axum::http::header::AsHeaderName,
	value: &str,
) -> bool {
	let values = headers.get_all(name);
	let mut values = values.iter();
	values.next().is_some_and(|header| header == value) && values.next().is_none()
}

async fn login(
	State(state): State<Arc<Gateway>>,
	body: Result<Json<UnlockRequest>, JsonRejection>,
) -> Result<Response, StatusCode> {
	let Json(body) = body.map_err(|error| error.status())?;
	let passphrase = Zeroizing::new(body.passphrase);
	let mut random = [0; 32];
	getrandom::fill(&mut random).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
	let handle = hex::encode(random);
	let cookie = session_cookie(&handle)?;
	let mut session = state.session.lock().await;
	let owner = daemon(OwnerSession::open(state.endpoint.clone(), &passphrase)).await?;
	drop(passphrase);

	let previous = session.replace(BrowserSession {
		handle: blake3::hash(handle.as_bytes()),
		owner,
	});
	revoke(previous).await;

	Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response())
}

async fn status(
	State(state): State<Arc<Gateway>>,
	headers: HeaderMap,
) -> Result<Json<BrowserStatus>, StatusCode> {
	let mut session = state.session.lock().await;
	let owner = session_for(&mut session, &headers).ok_or(StatusCode::UNAUTHORIZED)?;
	let expires_at = owner.expires_at;
	let result = daemon(owner.status()).await;

	if matches!(result, Err(StatusCode::UNAUTHORIZED)) {
		*session = None;
	}

	Ok(Json(BrowserStatus {
		expires_at,
		status: result?,
	}))
}

async fn logout(
	State(state): State<Arc<Gateway>>,
	headers: HeaderMap,
) -> Result<Response, StatusCode> {
	let cookie = session_cookie("")?;
	let mut session = state.session.lock().await;

	if session_for(&mut session, &headers).is_some() {
		revoke(session.take()).await;
	}

	Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response())
}

/// Find the current live session using the browser's opaque cookie.
fn session_for<'a>(
	session: &'a mut Option<BrowserSession>,
	headers: &HeaderMap,
) -> Option<&'a OwnerSession> {
	if session.as_ref()?.owner.expires_at <= Timestamp::now() {
		*session = None;
		return None;
	}

	let session = session.as_ref()?;
	let mut handles = headers
		.get_all(header::COOKIE)
		.iter()
		.filter_map(|value| value.to_str().ok())
		.flat_map(|value| value.split(';'))
		.filter_map(|pair| pair.trim().split_once('='))
		.filter_map(|(name, value)| (name == COOKIE_NAME).then_some(value));
	let handle = handles.next()?;
	(handles.next().is_none() && blake3::hash(handle.as_bytes()) == session.handle)
		.then_some(&session.owner)
}

fn session_cookie(handle: &str) -> Result<HeaderValue, StatusCode> {
	// This local HTTP listener uses a host-only, non-persistent cookie.
	let max_age = if handle.is_empty() { "; Max-Age=0" } else { "" };
	let mut cookie =
		HeaderValue::from_str(&format!("{COOKIE_NAME}={handle}; {COOKIE_SCOPE}{max_age}"))
			.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
	cookie.set_sensitive(true);
	Ok(cookie)
}

/// Drop access immediately even if the daemon cannot acknowledge the lock.
/// A daemon session whose lock fails still expires at its original deadline.
async fn revoke(session: Option<BrowserSession>) {
	if let Some(session) = session {
		let _ = daemon(session.owner.lock()).await;
	}
}

/// Keep upstream errors and request details off the browser wire and bound
/// how long an unavailable daemon can hold the session mutex.
async fn daemon<T>(call: impl Future<Output = Result<T, ClientError>>) -> Result<T, StatusCode> {
	let result = timeout(DAEMON_TIMEOUT, call)
		.await
		.map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;

	result.map_err(|error| {
		match error.code() {
			Some("unauthenticated") => StatusCode::UNAUTHORIZED,
			Some("locked" | "rate_limited") => StatusCode::TOO_MANY_REQUESTS,
			_ => StatusCode::SERVICE_UNAVAILABLE,
		}
	})
}
