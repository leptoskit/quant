//! The browser-facing API keeps credentials in request bodies and headers.

use gloo_net::http::RequestBuilder;
use gloo_net::http::Response;
use jiff::Timestamp;
use serde::Deserialize;
use serde::Serialize;
use web_sys::RequestCache;
use web_sys::RequestCredentials;
use web_sys::RequestMode;
use web_sys::RequestRedirect;
use zeroize::Zeroizing;

#[derive(Serialize)]
struct Login<'a> {
	passphrase: &'a str,
}

#[derive(Deserialize)]
struct Session {
	session: String,
}

#[derive(Deserialize)]
pub(super) struct Snapshot {
	pub expires_at: Timestamp,
	pub status: Status,
}

// Project the owner status response onto fields used by this screen.
#[derive(Deserialize)]
pub(super) struct Status {
	pub version: String,
	pub vault_id: String,
	pub capture: Vec<CaptureSource>,
	pub paused: Option<Paused>,
	pub pending_clients: usize,
	pub active_grants: usize,
}

#[derive(Deserialize)]
pub(super) struct CaptureSource {
	pub source: String,
	pub running: bool,
	pub detail: Option<String>,
	pub captured: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Paused {
	UntilResumed,
	Until(Timestamp),
}

pub(super) enum Problem {
	Unauthorized,
	Throttled,
	Offline,
	Unavailable,
	Unexpected,
}

impl Problem {
	pub(super) fn login_notice(&self) -> &'static str {
		match self {
			Self::Unauthorized => "The vault passphrase was refused. Check it and try again.",
			_ => self.recovery_notice(),
		}
	}

	pub(super) fn recovery_notice(&self) -> &'static str {
		match self {
			Self::Throttled => "Quant is limiting attempts. Wait a moment, then try again.",
			Self::Offline => {
				"The local gateway is unreachable. Check your connection and try again."
			}
			Self::Unavailable => {
				"The vault daemon is unavailable. Start it on this machine, then try again."
			}
			Self::Unauthorized | Self::Unexpected => {
				"The gateway returned an unexpected response. Try again."
			}
		}
	}
}

pub(super) async fn login(passphrase: Zeroizing<String>) -> Result<Zeroizing<String>, Problem> {
	let body = serde_json::to_string(&Login {
		passphrase: &passphrase,
	})
	.map(Zeroizing::new)
	.map_err(|_| Problem::Unexpected)?;
	drop(passphrase);
	let request = request(gloo_net::http::Request::post("/api/owner/login"))
		.header("Content-Type", "application/json")
		.body(body.as_str())
		.map_err(|_| Problem::Unexpected)?;
	drop(body);

	let response = request.send().await.map_err(|_| Problem::Offline)?;
	let session: Session = checked(response, 200).await?;
	let handle = Zeroizing::new(session.session);
	if handle.is_empty() || !handle.bytes().all(|byte| byte.is_ascii_graphic()) {
		return Err(Problem::Unexpected);
	}

	Ok(handle)
}

pub(super) async fn status(handle: &str) -> Result<Snapshot, Problem> {
	let response = authorized(gloo_net::http::Request::get("/api/owner/status"), handle)
		.send()
		.await
		.map_err(|_| Problem::Offline)?;
	checked(response, 200).await
}

pub(super) async fn logout(handle: &str) -> Result<(), Problem> {
	let response = authorized(gloo_net::http::Request::post("/api/owner/logout"), handle)
		.send()
		.await
		.map_err(|_| Problem::Offline)?;
	check(&response, 204)
}

fn request(builder: RequestBuilder) -> RequestBuilder {
	builder
		.credentials(RequestCredentials::Omit)
		.mode(RequestMode::SameOrigin)
		.redirect(RequestRedirect::Error)
		.cache(RequestCache::NoStore)
		.header("X-Quant-Web", "1")
}

fn authorized(builder: RequestBuilder, handle: &str) -> RequestBuilder {
	let authorization = Zeroizing::new(format!("Bearer {handle}"));
	request(builder).header("Authorization", &authorization)
}

async fn checked<T: serde::de::DeserializeOwned>(
	response: Response,
	expected: u16,
) -> Result<T, Problem> {
	check(&response, expected)?;
	response.json().await.map_err(|_| Problem::Unexpected)
}

fn check(response: &Response, expected: u16) -> Result<(), Problem> {
	match response.status() {
		status if status == expected => Ok(()),
		401 => Err(Problem::Unauthorized),
		429 => Err(Problem::Throttled),
		503 => Err(Problem::Unavailable),
		_ => Err(Problem::Unexpected),
	}
}
