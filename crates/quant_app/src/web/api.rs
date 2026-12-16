//! The browser-facing API keeps credentials in request bodies and headers.
//!
//! Uses `web_sys` `fetch` and `js_sys::JSON` / `js_sys::Date` directly so the
//! owner console Wasm bundle carries no HTTP client, serde, or timezone crates.

use js_sys::Array;
use js_sys::Date;
use js_sys::JSON;
use js_sys::Reflect;
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::Headers;
use web_sys::Request;
use web_sys::RequestCache;
use web_sys::RequestCredentials;
use web_sys::RequestInit;
use web_sys::RequestMode;
use web_sys::RequestRedirect;
use web_sys::Response;
use zeroize::Zeroizing;

pub(super) struct Snapshot {
	pub expires_at_iso: String,
	pub expires_at_ms: f64,
	pub status: Status,
}

// Project the owner status response onto fields used by this screen.
pub(super) struct Status {
	pub version: String,
	pub vault_id: String,
	pub capture: Vec<CaptureSource>,
	pub paused: Option<Paused>,
	pub pending_clients: u64,
	pub active_grants: u64,
}

pub(super) struct CaptureSource {
	pub source: String,
	pub running: bool,
	pub detail: Option<String>,
	pub captured: u64,
}

pub(super) enum Paused {
	UntilResumed,
	Until(f64),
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
			Self::Throttled => "whelmo is limiting attempts. Wait a moment, then try again.",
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
	let encoded = JSON::stringify(&JsValue::from_str(&passphrase))
		.ok()
		.and_then(|value| value.as_string())
		.map(Zeroizing::new)
		.ok_or(Problem::Unexpected)?;
	drop(passphrase);
	let mut body = String::with_capacity(encoded.len() + 16);
	body.push_str("{\"passphrase\":");
	body.push_str(encoded.as_str());
	body.push('}');
	let body = Zeroizing::new(body);
	drop(encoded);

	let response = send("POST", "/api/owner/login", None, Some(body.as_str())).await?;
	drop(body);

	let value = checked_json(&response, 200).await?;
	let handle = Zeroizing::new(get_string(&value, "session")?);
	if handle.is_empty() || !handle.bytes().all(|byte| byte.is_ascii_graphic()) {
		return Err(Problem::Unexpected);
	}

	Ok(handle)
}

pub(super) async fn status(handle: &str) -> Result<Snapshot, Problem> {
	let response = send("GET", "/api/owner/status", Some(handle), None).await?;
	let value = checked_json(&response, 200).await?;
	parse_snapshot(&value)
}

pub(super) async fn logout(handle: &str) -> Result<(), Problem> {
	let response = send("POST", "/api/owner/logout", Some(handle), None).await?;
	check(&response, 204)
}

async fn send(
	method: &str,
	url: &str,
	handle: Option<&str>,
	json_body: Option<&str>,
) -> Result<Response, Problem> {
	let window = web_sys::window().ok_or(Problem::Unexpected)?;
	let headers = Headers::new().map_err(|_| Problem::Unexpected)?;
	headers
		.set("X-Quant-Web", "1")
		.map_err(|_| Problem::Unexpected)?;
	if let Some(handle) = handle {
		let mut auth = String::with_capacity(7 + handle.len());
		auth.push_str("Bearer ");
		auth.push_str(handle);
		let authorization = Zeroizing::new(auth);
		headers
			.set("Authorization", &authorization)
			.map_err(|_| Problem::Unexpected)?;
	}

	let init = RequestInit::new();
	init.set_method(method);
	init.set_credentials(RequestCredentials::Omit);
	init.set_mode(RequestMode::SameOrigin);
	init.set_redirect(RequestRedirect::Error);
	init.set_cache(RequestCache::NoStore);
	if let Some(body) = json_body {
		headers
			.set("Content-Type", "application/json")
			.map_err(|_| Problem::Unexpected)?;
		init.set_body(&JsValue::from_str(body));
	}
	init.set_headers(&headers);

	let request = Request::new_with_str_and_init(url, &init).map_err(|_| Problem::Unexpected)?;
	let value = JsFuture::from(window.fetch_with_request(&request))
		.await
		.map_err(|_| Problem::Offline)?;
	value
		.dyn_into::<Response>()
		.map_err(|_| Problem::Unexpected)
}

async fn checked_json(response: &Response, expected: u16) -> Result<JsValue, Problem> {
	check(response, expected)?;
	let promise = response.json().map_err(|_| Problem::Unexpected)?;
	JsFuture::from(promise)
		.await
		.map_err(|_| Problem::Unexpected)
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

fn parse_snapshot(root: &JsValue) -> Result<Snapshot, Problem> {
	let expires_at_iso = get_string(root, "expires_at")?;
	let expires_at_ms = parse_timestamp_ms(&expires_at_iso)?;
	let status_val = get_field(root, "status")?;
	if !status_val.is_object() {
		return Err(Problem::Unexpected);
	}

	let version = get_string(&status_val, "version")?;
	let vault_id = get_string(&status_val, "vault_id")?;
	let pending_clients = get_u64(&status_val, "pending_clients")?;
	let active_grants = get_u64(&status_val, "active_grants")?;

	let paused_val = get_field(&status_val, "paused")?;
	let paused = if paused_val.is_null() || paused_val.is_undefined() {
		None
	} else if let Some(tag) = paused_val.as_string() {
		if tag == "until_resumed" {
			Some(Paused::UntilResumed)
		} else {
			return Err(Problem::Unexpected);
		}
	} else if paused_val.is_object() {
		let until_iso = get_string(&paused_val, "until")?;
		Some(Paused::Until(parse_timestamp_ms(&until_iso)?))
	} else {
		return Err(Problem::Unexpected);
	};

	let capture_val = get_field(&status_val, "capture")?;
	if !Array::is_array(&capture_val) {
		return Err(Problem::Unexpected);
	}
	let array = Array::from(&capture_val);
	let mut capture = Vec::with_capacity(array.length() as usize);
	for index in 0..array.length() {
		let item = array.get(index);
		if !item.is_object() {
			return Err(Problem::Unexpected);
		}
		let source = get_string(&item, "source")?;
		let running = get_field(&item, "running")?
			.as_bool()
			.ok_or(Problem::Unexpected)?;
		let detail_val = get_field(&item, "detail")?;
		let detail = if detail_val.is_null() || detail_val.is_undefined() {
			None
		} else {
			Some(detail_val.as_string().ok_or(Problem::Unexpected)?)
		};
		let captured = get_u64(&item, "captured")?;
		capture.push(CaptureSource {
			source,
			running,
			detail,
			captured,
		});
	}

	Ok(Snapshot {
		expires_at_iso,
		expires_at_ms,
		status: Status {
			version,
			vault_id,
			capture,
			paused,
			pending_clients,
			active_grants,
		},
	})
}

fn parse_timestamp_ms(iso: &str) -> Result<f64, Problem> {
	let ms = Date::parse(iso);
	if ms.is_finite() {
		Ok(ms)
	} else {
		Err(Problem::Unexpected)
	}
}

fn get_field(object: &JsValue, key: &str) -> Result<JsValue, Problem> {
	Reflect::get(object, &JsValue::from_str(key)).map_err(|_| Problem::Unexpected)
}

fn get_string(object: &JsValue, key: &str) -> Result<String, Problem> {
	get_field(object, key)?
		.as_string()
		.ok_or(Problem::Unexpected)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn get_u64(object: &JsValue, key: &str) -> Result<u64, Problem> {
	let number = get_field(object, key)?
		.as_f64()
		.ok_or(Problem::Unexpected)?;
	if !number.is_finite()
		|| number < 0.0
		|| number.fract() != 0.0
		|| number > 9_007_199_254_740_991.0
	{
		return Err(Problem::Unexpected);
	}
	Ok(number as u64)
}
