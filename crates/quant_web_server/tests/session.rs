//! Exercise the shipping HTTP entry point against a synthetic local vault.

#![cfg(unix)]

use std::net::SocketAddr;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use http_body_util::Full;
use hyper::HeaderMap;
use hyper::Method;
use hyper::Request;
use hyper::StatusCode;
use hyper::client::conn::http1;
use hyper::header;
use hyper_util::rt::TokioIo;
use jiff::SignedDuration;
use jiff::Timestamp;
use quant_client::Endpoint;
use quant_client::OwnerSession;
use quant_crypto::KdfParams;
use quant_daemon::State;
use quant_store::Vault;
use quant_store::VaultPaths;
use tokio::io::AsyncBufReadExt;
use tokio::io::BufReader;
use tokio::net::TcpStream;
use tokio::net::UnixStream;
use tokio::process::Child;
use tokio::process::Command;
use tokio::sync::oneshot;
use tokio::time::sleep;
use tokio::time::timeout;

const PASS: &str = "synthetic owner passphrase";
const LOGIN: &str = "/api/owner/login";
const STATUS: &str = "/api/owner/status";
const LOGOUT: &str = "/api/owner/logout";
const BROWSER_HEADER: (&str, &str) = ("x-quant-web", "1");
const WAIT: Duration = Duration::from_secs(10);

struct Web {
	address: SocketAddr,
	origin: String,
	state: Arc<State>,
	_stop: oneshot::Sender<()>,
	_gateway: Child,
	_dir: tempfile::TempDir,
}

impl Web {
	async fn start() -> Self {
		let dir = tempfile::tempdir().unwrap();
		let paths = VaultPaths::new(dir.path().join("vault"));
		let vault = Vault::create(paths.clone(), PASS, KdfParams::INSECURE_FAST).unwrap();
		let state = Arc::new(State::new(vault).unwrap());
		let socket = paths.socket();
		paths.secure_socket_dir().unwrap();
		let (stop, stopped) = oneshot::channel();
		let serving = Arc::clone(&state);
		let daemon_socket = socket.clone();
		tokio::spawn(async move {
			quant_daemon::serve_socket(serving, &daemon_socket, async {
				let _ = stopped.await;
			})
			.await
			.unwrap();
		});
		timeout(WAIT, async {
			while UnixStream::connect(&socket).await.is_err() {
				sleep(Duration::from_millis(10)).await;
			}
		})
		.await
		.unwrap();

		let mut gateway = Command::new(env!("CARGO_BIN_EXE_quant-web"))
			.arg("--vault")
			.arg(&paths.root)
			.args(["--port", "0"])
			.stdout(Stdio::piped())
			.kill_on_drop(true)
			.spawn()
			.unwrap();
		let mut lines = BufReader::new(gateway.stdout.take().unwrap()).lines();
		let line = timeout(WAIT, lines.next_line())
			.await
			.unwrap()
			.unwrap()
			.unwrap();
		let address: SocketAddr = line
			.strip_prefix("Quant owner web listening on http://")
			.unwrap()
			.parse()
			.unwrap();
		assert_eq!(address.ip(), std::net::Ipv4Addr::LOCALHOST);

		Self {
			address,
			origin: format!("http://{address}"),
			state,
			_stop: stop,
			_gateway: gateway,
			_dir: dir,
		}
	}

	async fn request(
		&self,
		method: Method,
		path: &str,
		headers: &[(&str, &str)],
		body: Option<&str>,
	) -> (StatusCode, HeaderMap, Bytes) {
		let mut request = Request::builder().method(method).uri(path);

		if !headers.iter().any(|(name, _)| *name == "host") {
			request = request.header(header::HOST, self.address.to_string());
		}

		for (name, value) in headers {
			request = request.header(*name, *value);
		}

		let body = match body {
			Some(passphrase) => {
				request = request.header(header::CONTENT_TYPE, "application/json");
				serde_json::to_vec(&serde_json::json!({ "passphrase": passphrase })).unwrap()
			}
			None => Vec::new(),
		};
		let request = request.body(Full::new(Bytes::from(body))).unwrap();

		timeout(WAIT, async {
			let stream = TcpStream::connect(self.address).await.unwrap();
			let (mut client, connection) = http1::handshake(TokioIo::new(stream)).await.unwrap();
			tokio::spawn(connection);
			let response = client.send_request(request).await.unwrap();
			let (parts, body) = response.into_parts();
			let bytes = body.collect().await.unwrap().to_bytes();
			(parts.status, parts.headers, bytes)
		})
		.await
		.unwrap()
	}

	async fn login(&self, passphrase: &str) -> (StatusCode, HeaderMap, Bytes) {
		self.request(
			Method::POST,
			LOGIN,
			&[BROWSER_HEADER, ("origin", &self.origin)],
			Some(passphrase),
		)
		.await
	}

	async fn status(&self, cookie: &str) -> (StatusCode, HeaderMap, Bytes) {
		self.request(
			Method::GET,
			STATUS,
			&[BROWSER_HEADER, ("cookie", cookie)],
			None,
		)
		.await
	}

	async fn cookie(&self) -> String {
		let (status, headers, body) = self.login(PASS).await;
		assert_eq!(status, StatusCode::NO_CONTENT);
		assert!(body.is_empty());
		assert_eq!(headers[header::CACHE_CONTROL], "no-store");
		let cookie = headers[header::SET_COOKIE].to_str().unwrap();
		let (pair, attributes) = cookie.split_once("; ").unwrap();
		assert!(pair.starts_with("quant_web_session="));
		assert_eq!(attributes, "Path=/api/owner; HttpOnly; SameSite=Strict");
		pair.to_owned()
	}
}

#[tokio::test]
async fn login_reads_real_vault_status_and_logout_revokes_browser_access() {
	let web = Web::start().await;
	let native = OwnerSession::open(Endpoint::Unix(web.state.vault.paths.socket()), PASS)
		.await
		.unwrap();

	let (status, headers, _) = web.status("").await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert_eq!(headers[header::CACHE_CONTROL], "no-store");
	assert!(!headers.contains_key(header::SET_COOKIE));

	let original = web.cookie().await;
	let cookie = web.cookie().await;
	let browser_handle = cookie.split_once('=').unwrap().1;
	assert_ne!(original, cookie);
	assert!(
		web.state
			.owner()
			.check(browser_handle, Timestamp::now())
			.is_none()
	);
	assert_eq!(web.status(&original).await.0, StatusCode::UNAUTHORIZED);

	let (status, headers, body) = web.status(&cookie).await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(headers[header::CACHE_CONTROL], "no-store");
	let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
	let status: quant_api::Status = serde_json::from_value(body["status"].clone()).unwrap();
	let expires: Timestamp = serde_json::from_value(body["expires_at"].clone()).unwrap();
	assert_eq!(status.vault_id, web.state.vault.manifest.vault_id);
	assert_eq!(status, native.status().await.unwrap());
	assert!(expires > Timestamp::now());
	assert!(expires <= Timestamp::now() + SignedDuration::from_mins(15));
	assert_eq!(body.as_object().unwrap().len(), 2);

	let (status, headers, _) = web
		.request(
			Method::GET,
			quant_api::routes::OWNER_STATUS,
			&[BROWSER_HEADER, ("cookie", &cookie)],
			None,
		)
		.await;
	assert_eq!(status, StatusCode::NOT_FOUND);
	assert_eq!(headers[header::CACHE_CONTROL], "no-store");

	let (status, headers, _) = web
		.request(
			Method::POST,
			LOGOUT,
			&[BROWSER_HEADER, ("origin", &web.origin), ("cookie", &cookie)],
			None,
		)
		.await;
	assert_eq!(status, StatusCode::NO_CONTENT);
	assert_eq!(
		headers[header::SET_COOKIE],
		"quant_web_session=; Path=/api/owner; HttpOnly; SameSite=Strict; Max-Age=0"
	);
	assert_eq!(web.status(&cookie).await.0, StatusCode::UNAUTHORIZED);
	assert!(native.status().await.is_ok());
}

#[tokio::test]
async fn rejects_cross_origin_credentials_and_unrecognised_authority() {
	let web = Web::start().await;
	let other_port = "http://127.0.0.1:1";
	let fake_site = "http://example.invalid";

	for headers in [
		vec![BROWSER_HEADER, ("origin", fake_site)],
		vec![BROWSER_HEADER, ("origin", other_port)],
		vec![BROWSER_HEADER],
		vec![("origin", &web.origin)],
		vec![
			BROWSER_HEADER,
			("origin", &web.origin),
			("host", "example.invalid"),
		],
		vec![
			BROWSER_HEADER,
			("origin", &web.origin),
			("origin", fake_site),
		],
	] {
		let (status, headers, _) = web
			.request(Method::POST, LOGIN, &headers, Some("wrong"))
			.await;
		assert_eq!(status, StatusCode::FORBIDDEN);
		assert_eq!(headers[header::CACHE_CONTROL], "no-store");
		assert!(!headers.contains_key(header::SET_COOKIE));
		assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
	}

	let (status, headers, _) = web
		.request(
			Method::OPTIONS,
			LOGIN,
			&[
				("origin", fake_site),
				("access-control-request-method", "POST"),
			],
			None,
		)
		.await;
	assert_eq!(status, StatusCode::FORBIDDEN);
	assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));

	let cookie = web.cookie().await;
	assert_eq!(
		web.request(Method::GET, STATUS, &[("cookie", &cookie)], None)
			.await
			.0,
		StatusCode::FORBIDDEN
	);

	for (method, path) in [(Method::GET, STATUS), (Method::POST, LOGOUT)] {
		let (status, headers, _) = web
			.request(
				method,
				path,
				&[BROWSER_HEADER, ("origin", other_port), ("cookie", &cookie)],
				None,
			)
			.await;
		assert_eq!(status, StatusCode::FORBIDDEN);
		assert!(!headers.contains_key(header::SET_COOKIE));
	}
	assert_eq!(web.status(&cookie).await.0, StatusCode::OK);
}

#[tokio::test]
async fn enforces_daemon_backoff_and_rejects_a_cookie_after_daemon_expiry() {
	let web = Web::start().await;
	let cookie = web.cookie().await;
	let (status, headers, _) = web.login("wrong").await;
	assert_eq!(status, StatusCode::UNAUTHORIZED);
	assert!(!headers.contains_key(header::SET_COOKIE));
	assert_eq!(web.login(PASS).await.0, StatusCode::TOO_MANY_REQUESTS);
	assert_eq!(web.status(&cookie).await.0, StatusCode::OK);

	// Advance the daemon session check beyond its TTL without making the
	// integration test wait 15 minutes.
	web.state
		.owner()
		.check("", Timestamp::now() + SignedDuration::from_mins(15));
	assert_eq!(web.status(&cookie).await.0, StatusCode::UNAUTHORIZED);
}
